//! What the devices of somebody share. A [`Thing`] is one of them: a linked
//! account, a setting. [`sync`] makes it the same here and in the account, and
//! remembers what it was, to know the next time who changed it.
//!
//! The account also remembers the apps somebody has, longer than the devices
//! they were on: after a new install they can all come back. See [`remember`].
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

/// The apps of somebody, wherever they are or were.
const LIBRARY: &str = "library";

/// An app: its id and its name.
pub type App = (String, String);

fn list(v: Option<&Value>) -> Vec<App> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(|a| Some((a["id"].as_str()?.into(), a["name"].as_str()?.into()))).collect()
}

pub fn as_value(apps: &[App]) -> Value {
    apps.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>().into()
}

fn value<'a>(items: &'a [Item], name: &str) -> Option<&'a Value> {
    items.iter().filter_map(|i| i.is.as_ref()).find(|(n, _)| n == name).map(|(_, v)| v)
}

/// The library after a device went from `before` to `now`. Only what changed
/// there: a device that is new takes nothing away, and what somebody took out
/// of the library does not come back because it is still on a device.
fn shelve(library: &[App], before: &[String], now: &[App], elsewhere: &[App]) -> Vec<App> {
    let has = |all: &[App], id: &str| all.iter().any(|a| a.0 == id);
    let mut new: Vec<App> = library.iter().filter(|a| has(now, &a.0) || !before.contains(&a.0) || has(elsewhere, &a.0)).cloned().collect();
    for a in now {
        if !before.contains(&a.0) && !has(&new, &a.0) {
            new.push(a.clone());
        }
    }
    new.sort_by_key(|a| (a.1.to_lowercase(), a.0.clone()));
    new
}

/// Keeps the library: what was installed on this device since the last time
/// goes in, what was removed goes out, unless another device has it. `before`
/// are the ids of the last time, to be kept like [`Memory`]; `items` is what
/// [`sync`] gave.
pub async fn remember(s: &Session, items: &[Item], device: i64, now: &[App], before: &mut Vec<String>) -> Result<(), Wrong> {
    let mut elsewhere = Vec::new();
    if before.iter().any(|id| !now.iter().any(|a| a.0 == *id)) {
        // devices that are signed out no longer count
        for d in s.devices().await?.iter().filter(|d| d.id != device) {
            elsewhere.extend(list(value(items, &apps_of(d.id))));
        }
    }
    let old = list(value(items, LIBRARY));
    let new = shelve(&old, before, now, &elsewhere);
    if new != old {
        match s.put(LIBRARY, version(s, items, LIBRARY), Some(&as_value(&new))).await {
            Ok(_) => {}
            // another device was first: the next time, with the same `before`
            Err(Wrong::Changed) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
    *before = now.iter().map(|a| a.0.clone()).collect();
    Ok(())
}

fn version(s: &Session, items: &[Item], name: &str) -> i64 {
    let id = s.id(name);
    items.iter().find(|i| i.id == id).map_or(0, |i| i.version)
}

/// The apps of somebody that a device does not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub device: i64,
    pub apps: Vec<App>,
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
    pub apps: Vec<App>,
}

impl Session {
    /// The devices that say which apps they have.
    pub async fn shelves(&self) -> Result<Vec<Shelf>, Wrong> {
        let devices = self.devices().await?;
        let (_, items) = self.items(0).await?;
        Ok(devices.into_iter().filter_map(|device| {
            let apps = list(Some(value(&items, &apps_of(device.id))?));
            Some(Shelf { device, apps })
        }).collect())
    }

    /// What this device could get back. None: it does not share its apps, or
    /// did not say yet which it has.
    pub async fn missing(&self) -> Result<Option<Missing>, Wrong> {
        let Some(device) = self.devices().await?.iter().find(|d| d.this).map(|d| d.id) else { return Ok(None) };
        let (_, items) = self.items(0).await?;
        let Some(here) = value(&items, &apps_of(device)) else { return Ok(None) };
        let (here, waiting) = (list(Some(here)), for_device(&items, device));
        let apps = list(value(&items, LIBRARY)).into_iter().filter(|a| !here.iter().any(|h| h.0 == a.0) && !waiting.iter().any(|w| w.app == a.0)).collect();
        Ok(Some(Missing { device, apps }))
    }

    /// Out of the library; it stays where it is installed.
    pub async fn forget_app(&self, app: &str) -> Result<(), Wrong> {
        let (_, items) = self.items(0).await?;
        let left: Vec<App> = list(value(&items, LIBRARY)).into_iter().filter(|a| a.0 != app).collect();
        self.put(LIBRARY, version(self, &items, LIBRARY), Some(&as_value(&left))).await.map(drop)
    }

    pub async fn send_app(&self, app: &str, to: i64, from: &str) -> Result<(), Wrong> {
        self.send_apps(&[app], to, from).await
    }

    /// `from` is empty for a device that asks for itself.
    pub async fn send_apps(&self, apps: &[&str], to: i64, from: &str) -> Result<(), Wrong> {
        let (_, items) = self.items(0).await?;
        for app in apps {
            let name = format!("{}{app}", sent_to(to));
            if value(&items, &name).is_some() {
                continue;
            }
            // it may have been sent before
            match self.put(&name, version(self, &items, &name), Some(&json!({ "from": from }))).await {
                // by somebody else at the same time
                Ok(_) | Err(Wrong::Changed) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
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
    fn the_library() {
        let apps = |ids: &str| ids.split_whitespace().map(|i| (i.to_string(), i.to_string())).collect::<Vec<App>>();
        let ids = |ids: &str| ids.split_whitespace().map(String::from).collect::<Vec<_>>();
        for (library, before, now, elsewhere, after) in [
            ("", "", "b a", "", "a b"),
            // a new install takes nothing away
            ("a b", "", "c", "", "a b c"),
            ("a b", "", "", "", "a b"),
            // installed, removed, removed but on another device
            ("a", "a", "a b", "", "a b"),
            ("a b", "a b", "a", "", "a"),
            ("a b", "a b", "a", "b", "a b"),
            // forgotten, and still there; removed and installed again
            ("a", "a b", "a b", "", "a"),
            ("a", "a", "a b", "", "a b"),
        ] {
            assert_eq!(shelve(&apps(library), &ids(before), &apps(now), &apps(elsewhere)), apps(after), "{library} / {before} / {now} / {elsewhere}");
        }
    }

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
