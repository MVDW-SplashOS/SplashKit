//! What the devices of somebody share. A [`Thing`] is one of them: a linked
//! account, a setting. [`sync`] makes it the same here and in the account, and
//! remembers what it was, to know the next time who changed it.
//!
//! An app is sent to a device by leaving an item for it; the device installs
//! the app and takes the item away.

use crate::session::{Device, Item, Session, Wrong};
use gtk::glib;
use serde_json::{json, Map, Value};

/// Something that is the same on every device. None: it is not there, or not
/// changed from what it is by itself.
pub struct Thing {
    pub name: String,
    pub get: Box<dyn Fn() -> Option<Value>>,
    /// It may refuse what it cannot use; the account keeps that for others.
    pub set: Box<dyn Fn(Option<&Value>)>,
}

/// By name, how it was the last time: to be kept, and forgotten when somebody
/// signs out.
pub type Memory = Map<String, Value>;

#[derive(Debug, PartialEq)]
enum Do {
    /// it is the same as the last time
    Nothing,
    /// it became the same without us
    Remember,
    Take,
    Give,
}

fn sum(v: Option<&Value>) -> String {
    v.map_or(String::new(), |v| glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &v.to_string()).unwrap_or_default().to_string())
}

/// `last`: the version and the sum it had here. `there`: what the server has.
fn decide(last: Option<(i64, &str)>, here: Option<&Value>, there: Option<(i64, Option<&Value>)>) -> Do {
    let (version, value) = there.unwrap_or((0, None));
    // a server that had to go back to a backup: as if we are new here, so
    // nothing disappears because the backup did not have it yet
    let last = last.filter(|l| version >= l.0);
    match last {
        Some((v, s)) if v == version && s == sum(here) => Do::Nothing,
        _ if value == here => Do::Remember,
        // new here: what is in the account is what somebody wants
        None if value.is_some() => Do::Take,
        None => Do::Give,
        Some((v, s)) => match (s != sum(here), v != version) {
            (true, false) => Do::Give,
            (false, _) => Do::Take,
            // both: who took it away or made it anew here did so on purpose
            (true, true) if here.is_none() || value.is_none() => Do::Give,
            (true, true) => Do::Take,
        },
    }
}

/// Gives what the account had before, for [`for_device`].
pub async fn sync(s: &Session, things: &[Thing], memory: &mut Memory) -> Result<Vec<Item>, Wrong> {
    let (_, items) = s.items(0).await?;
    for t in things {
        let id = s.id(&t.name);
        let there = items.iter().find(|i| i.id == id).map(|i| (i.version, i.is.as_ref().map(|(_, v)| v)));
        let here = (t.get)();
        let last = memory.get(&t.name).and_then(|m| Some((m["version"].as_i64()?, m["sum"].as_str()?)));
        let mut version = there.map_or(0, |t| t.0);
        match decide(last, here.as_ref(), there) {
            Do::Nothing => continue,
            Do::Remember => {}
            Do::Take => (t.set)(there.and_then(|t| t.1)),
            Do::Give => match s.put(&t.name, version, here.as_ref()).await {
                Ok(v) => version = v,
                // another device was first: the next time
                Err(Wrong::Changed) => continue,
                Err(e) => return Err(e),
            },
        }
        // what it is now, also when that is not what was asked
        memory.insert(t.name.clone(), json!({ "version": version, "sum": sum((t.get)().as_ref()) }));
    }
    Ok(items)
}

/// The item with the apps on a device; only the device itself writes it.
pub fn apps_of(device: i64) -> String {
    format!("apps/{device}")
}

fn sent_to(device: i64) -> String {
    format!("install/{device}/")
}

/// An app that waits to be installed here.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub app: String,
    /// the device it was sent from
    pub from: String,
    item: String,
    version: i64,
}

/// The apps that were sent to a device.
pub fn for_device(items: &[Item], device: i64) -> Vec<Sent> {
    let here = sent_to(device);
    items.iter().filter_map(|i| {
        let (name, v) = i.is.as_ref()?;
        let app = name.strip_prefix(&here)?;
        gtk::gio::Application::id_is_valid(app).then(|| Sent { app: app.into(), from: v["from"].as_str().unwrap_or("").into(), item: name.clone(), version: i.version })
    }).collect()
}

/// A device that apps can be sent to, and what it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    pub device: Device,
    /// id and name
    pub apps: Vec<(String, String)>,
}

impl Session {
    /// The devices that say which apps they have.
    pub async fn shelves(&self) -> Result<Vec<Shelf>, Wrong> {
        let devices = self.devices().await?;
        let (_, items) = self.items(0).await?;
        Ok(devices.into_iter().filter_map(|device| {
            let name = apps_of(device.id);
            let v = items.iter().filter_map(|i| i.is.as_ref()).find(|(n, _)| *n == name).map(|(_, v)| v)?;
            let apps = v.as_array().into_iter().flatten().filter_map(|a| Some((a["id"].as_str()?.into(), a["name"].as_str()?.into()))).collect();
            Some(Shelf { device, apps })
        }).collect())
    }

    pub async fn send_app(&self, app: &str, to: i64, from: &str) -> Result<(), Wrong> {
        let name = format!("{}{app}", sent_to(to));
        let id = self.id(&name);
        // it may have been sent before
        let before = self.items(0).await?.1.into_iter().find(|i| i.id == id);
        if before.as_ref().is_some_and(|i| i.is.is_some()) {
            return Ok(());
        }
        self.put(&name, before.map_or(0, |i| i.version), Some(&json!({ "from": from }))).await.map(drop)
    }

    /// It is installed, or will never be.
    pub async fn received(&self, s: &Sent) -> Result<(), Wrong> {
        match self.put(&s.item, s.version, None).await {
            Err(Wrong::Changed) => Ok(()),
            r => r.map(drop),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_right() {
        let (a, b) = (json!("a"), json!("b"));
        let (a, b) = (Some(&a), Some(&b));
        let was = sum(a);
        let last = Some((3, was.as_str()));
        for (last, here, there, what) in [
            // new here
            (None, None, None, Do::Remember),
            (None, a, None, Do::Give),
            (None, a, Some((3, a)), Do::Remember),
            (None, a, Some((3, b)), Do::Take),
            (None, None, Some((3, b)), Do::Take),
            (None, a, Some((3, None)), Do::Give),
            // since the last time
            (last, a, Some((3, a)), Do::Nothing),
            (last, b, Some((3, a)), Do::Give),
            (last, None, Some((3, a)), Do::Give),
            (last, a, Some((4, b)), Do::Take),
            (last, a, Some((4, None)), Do::Take),
            (last, b, Some((4, b)), Do::Remember),
            // both changed
            (last, b, Some((4, a)), Do::Take),
            (last, None, Some((4, b)), Do::Give),
            (last, b, Some((4, None)), Do::Give),
            // what could not be used here is left alone
            (last, a, Some((3, b)), Do::Nothing),
            // the server lost it
            (last, a, None, Do::Give),
            (last, a, Some((2, b)), Do::Take),
        ] {
            assert_eq!(decide(last, here, there), what, "{last:?} {here:?} {there:?}");
        }
    }
}
