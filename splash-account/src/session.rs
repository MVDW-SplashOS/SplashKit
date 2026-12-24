//! Somebody who is signed in here, and what can be asked of the server.

use crate::keys::{self, Key, Pair};
use serde_json::{json, Value};
use splash_net::Ask;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// no answer
    Offline,
    Password,
    /// the recovery code, or what it opens
    Code,
    Email,
    Taken,
    /// no new accounts
    Closed,
    /// too many tries
    Wait,
    /// signed out from somewhere else
    SignedOut,
    /// another device changed the same thing first
    Changed,
    /// more than the server keeps
    Full,
    Server,
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Wrong::Offline => "The server could not be reached. Are you connected to the internet?",
            Wrong::Password => "The email address or the password is not right.",
            Wrong::Code => "The email address or the recovery code is not right.",
            Wrong::Email => "This is not an email address.",
            Wrong::Taken => "There is already an account with this email address.",
            Wrong::Closed => "New accounts cannot be made yet.",
            Wrong::Wait => "Too many tries. Wait a quarter of an hour.",
            Wrong::SignedOut => "This device was signed out. Sign in again.",
            Wrong::Changed => "Another device changed this at the same time. Try again.",
            Wrong::Full => "There is no room for this in your account.",
            Wrong::Server => "Something went wrong on the server. Try again later.",
        })
    }
}

/// What a device calls itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Me {
    pub name: String,
    /// a browser forgets sooner
    pub browser: bool,
}

/// To be kept where only the user can read it.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    pub server: String,
    pub email: String,
    pub name: String,
    token: String,
    key: Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub browser: bool,
    /// when it was last there
    pub seen: i64,
    /// it is this one
    pub this: bool,
}

/// Something the devices share.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// what the server calls it: [`Session::id`]
    pub id: String,
    pub version: i64,
    /// its name and what it is; None when it was taken away
    pub is: Option<(String, Value)>,
}

/// What proves who somebody is does not go over the net in the open.
fn safe(server: &str) -> Result<(), Wrong> {
    if ["https://", "http://127.0.0.1:", "http://localhost:"].iter().any(|s| server.starts_with(s)) { Ok(()) } else { Err(Wrong::Offline) }
}

async fn ask(server: &str, method: &str, path: &str, token: &str, body: Option<Value>) -> Result<Value, Wrong> {
    safe(server)?;
    let url = format!("{}/api/v1{path}", server.trim_end_matches('/'));
    let mut a = Ask { url, method: method.into(), ..Default::default() };
    if let Some(b) = body {
        a = a.header("Content-Type", "application/json");
        a.body = Some(b.to_string().into_bytes());
    }
    if !token.is_empty() {
        a = a.header("Authorization", &format!("Bearer {token}"));
    }
    let r = splash_net::ask(a).await.map_err(|_| Wrong::Offline)?;
    let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
    if (200..300).contains(&r.status) {
        return Ok(v);
    }
    Err(match v["error"].as_str().unwrap_or("") {
        "password" => Wrong::Password,
        "email" => Wrong::Email,
        "taken" => Wrong::Taken,
        "closed" => Wrong::Closed,
        "wait" => Wrong::Wait,
        "session" => Wrong::SignedOut,
        "changed" => Wrong::Changed,
        "large" | "full" => Wrong::Full,
        // a proxy that cannot reach it
        _ if matches!(r.status, 502..=504) => Wrong::Offline,
        _ => Wrong::Server,
    })
}

/// The slow part, off the main thread where there is another one.
async fn from_password(email: &str, password: &str) -> Pair {
    let (e, p) = (email.to_string(), password.to_string());
    #[cfg(not(target_os = "emscripten"))]
    return gtk::gio::spawn_blocking(move || keys::from_password(&e, &p)).await.expect("it does not panic");
    #[cfg(target_os = "emscripten")]
    {
        // first a frame that shows something is happening
        glib::timeout_future(std::time::Duration::from_millis(60)).await;
        keys::from_password(&e, &p)
    }
}

fn text(v: &Value, k: &str) -> Result<String, Wrong> {
    v[k].as_str().map(String::from).ok_or(Wrong::Server)
}

impl Session {
    /// A new account; also gives the recovery code, which is shown once.
    pub async fn create(server: &str, email: &str, name: &str, password: &str, me: &Me) -> Result<(Session, String), Wrong> {
        let (code, key): (String, Key) = (keys::new_code(), keys::random());
        let (p, r) = (from_password(email, password).await, keys::from_code(email, &code).expect("it is new"));
        let body = json!({ "email": email, "name": name, "auth": p.proof, "key": keys::lock(&p.lock, "password", &key),
            "recovery_auth": r.proof, "recovery_key": keys::lock(&r.lock, "recovery", &key), "device": device(me) });
        let a = ask(server, "POST", "/account", "", Some(body)).await?;
        Ok((Session { server: server.into(), email: text(&a, "email")?, name: text(&a, "name")?, token: text(&a, "token")?, key }, code))
    }

    pub async fn sign_in(server: &str, email: &str, password: &str, me: &Me) -> Result<Session, Wrong> {
        let p = from_password(email, password).await;
        Session::enter(server, json!({ "email": email, "auth": p.proof, "device": device(me) }), &p.lock, "password").await
    }

    /// With the recovery code, for who forgot the password: it gets a new one.
    pub async fn rescue(server: &str, email: &str, code: &str, password: &str, me: &Me) -> Result<Session, Wrong> {
        let r = keys::from_code(email, code).ok_or(Wrong::Code)?;
        let wrong = |w| if w == Wrong::Password { Wrong::Code } else { w };
        let s = Session::enter(server, json!({ "email": email, "recovery_auth": r.proof, "device": device(me) }), &r.lock, "recovery").await.map_err(wrong)?;
        s.set_password(json!({ "recovery_auth": r.proof }), password).await.map_err(wrong)?;
        Ok(s)
    }

    async fn enter(server: &str, body: Value, lock: &Key, with: &str) -> Result<Session, Wrong> {
        let a = ask(server, "POST", "/session", "", Some(body)).await?;
        // the server cannot make a key up: it would not open with the password
        let key = keys::open(lock, with, &text(&a, "key")?).and_then(|k| k.try_into().ok()).ok_or(Wrong::Server)?;
        Ok(Session { server: server.into(), email: text(&a, "email")?, name: text(&a, "name")?, token: text(&a, "token")?, key })
    }

    async fn ask(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, Wrong> {
        ask(&self.server, method, path, &self.token, body).await
    }

    async fn set_password(&self, mut proof: Value, password: &str) -> Result<(), Wrong> {
        let p = from_password(&self.email, password).await;
        proof["new_key"] = keys::lock(&p.lock, "password", &self.key).into();
        proof["new_auth"] = p.proof.into();
        self.ask("PUT", "/account/password", Some(proof)).await.map(drop)
    }

    /// Every other device has to sign in again.
    pub async fn change_password(&self, old: &str, new: &str) -> Result<(), Wrong> {
        let p = from_password(&self.email, old).await;
        self.set_password(json!({ "auth": p.proof }), new).await
    }

    /// Another recovery code; the old one no longer works.
    pub async fn new_code(&self, password: &str) -> Result<String, Wrong> {
        let (p, code) = (from_password(&self.email, password).await, keys::new_code());
        let r = keys::from_code(&self.email, &code).expect("it is new");
        self.ask("PUT", "/account/recovery", Some(json!({ "auth": p.proof, "new_auth": r.proof, "new_key": keys::lock(&r.lock, "recovery", &self.key) }))).await?;
        Ok(code)
    }

    pub async fn rename(&mut self, name: &str) -> Result<(), Wrong> {
        self.ask("PATCH", "/account", Some(json!({ "name": name }))).await?;
        self.name = name.trim().into();
        Ok(())
    }

    /// The name may have been changed elsewhere.
    pub async fn refresh(&mut self) -> Result<(), Wrong> {
        self.name = text(&self.ask("GET", "/account", None).await?, "name")?;
        Ok(())
    }

    pub async fn sign_out(&self) -> Result<(), Wrong> {
        match self.ask("DELETE", "/session", None).await {
            Err(Wrong::SignedOut) => Ok(()),
            r => r.map(drop),
        }
    }

    /// The account and everything in it.
    pub async fn delete(&self, password: &str) -> Result<(), Wrong> {
        let p = from_password(&self.email, password).await;
        self.ask("DELETE", "/account", Some(json!({ "auth": p.proof }))).await.map(drop)
    }

    pub async fn devices(&self) -> Result<Vec<Device>, Wrong> {
        let all = self.ask("GET", "/devices", None).await?;
        let one = |d: &Value| Some(Device { id: d["id"].as_i64()?, name: d["name"].as_str()?.into(), browser: d["kind"] == "browser", seen: d["seen"].as_i64()?, this: d["this"] == true });
        Ok(all.as_array().into_iter().flatten().filter_map(one).collect())
    }

    pub async fn sign_out_device(&self, id: i64) -> Result<(), Wrong> {
        self.ask("DELETE", &format!("/devices/{id}"), None).await.map(drop)
    }

    /// What the server calls the item `name`.
    pub fn id(&self, name: &str) -> String {
        keys::item(&self.key, name)
    }

    /// What changed after `since`, and where that ends: `since` for the next time.
    pub async fn items(&self, since: i64) -> Result<(i64, Vec<Item>), Wrong> {
        self.changes(since, 0).await
    }

    /// The same, but waits for a change when there is none yet: at most `wait`
    /// seconds, and 25 of them.
    pub async fn changes(&self, since: i64, wait: u32) -> Result<(i64, Vec<Item>), Wrong> {
        // a request as a whole may take 30 seconds
        let a = self.ask("GET", &format!("/items?since={since}&wait={}", wait.min(25)), None).await?;
        let one = |i: &Value| {
            let id = i["id"].as_str()?.to_string();
            let is = match i["data"].as_str() {
                None => None,
                Some(locked) => {
                    let v: Value = serde_json::from_slice(&keys::open(&self.key, &id, locked)?).ok()?;
                    let name = v["name"].as_str()?.to_string();
                    // one thing under the name of another is not from us
                    (self.id(&name) == id).then_some(())?;
                    Some((name, v["value"].clone()))
                }
            };
            Some(Item { version: i["version"].as_i64()?, id, is })
        };
        Ok((a["clock"].as_i64().ok_or(Wrong::Server)?, a["items"].as_array().into_iter().flatten().filter_map(one).collect()))
    }

    /// Keeps something for the other devices, or takes it away. `base` is the
    /// version it was made from, 0 for something new. Gives its version.
    pub async fn put(&self, name: &str, base: i64, value: Option<&Value>) -> Result<i64, Wrong> {
        let id = self.id(name);
        let data = value.map(|v| keys::lock(&self.key, &id, json!({ "name": name, "value": v }).to_string().as_bytes()));
        self.ask("PUT", &format!("/items/{id}"), Some(json!({ "base": base, "data": data }))).await?["version"].as_i64().ok_or(Wrong::Server)
    }

    async fn file(&self, method: &str, id: &str, body: Option<Vec<u8>>) -> Result<Option<Vec<u8>>, Wrong> {
        let url = format!("{}/api/v1/files/{id}", self.server.trim_end_matches('/'));
        safe(&self.server)?;
        let mut a = Ask { url, method: method.into(), body, ..Default::default() }.header("Authorization", &format!("Bearer {}", self.token));
        if a.body.is_some() {
            a = a.header("Content-Type", "application/octet-stream");
        }
        let r = splash_net::ask(a).await.map_err(|_| Wrong::Offline)?;
        match r.status {
            200..=299 => Ok(Some(r.body)),
            404 => Ok(None),
            401 => Err(Wrong::SignedOut),
            413 | 507 => Err(Wrong::Full),
            502..=504 => Err(Wrong::Offline),
            _ => Err(Wrong::Server),
        }
    }

    /// Keeps a file: a picture, up to about 8 MB. It is never changed;
    /// another picture gets another name.
    pub async fn put_file(&self, name: &str, plain: &[u8]) -> Result<(), Wrong> {
        let id = keys::item(&self.key, &format!("file/{name}"));
        self.file("PUT", &id, Some(keys::lock_bytes(&self.key, &id, plain))).await.map(drop)
    }

    /// None: it is not there, or not from us.
    pub async fn get_file(&self, name: &str) -> Result<Option<Vec<u8>>, Wrong> {
        let id = keys::item(&self.key, &format!("file/{name}"));
        Ok(self.file("GET", &id, None).await?.and_then(|b| keys::open_bytes(&self.key, &id, &b)))
    }

    pub async fn remove_file(&self, name: &str) -> Result<(), Wrong> {
        self.file("DELETE", &keys::item(&self.key, &format!("file/{name}")), None).await.map(drop)
    }

    pub fn to_text(&self) -> String {
        json!({ "server": self.server, "email": self.email, "name": self.name, "token": self.token, "key": hex::encode(self.key) }).to_string()
    }

    pub fn from_text(t: &str) -> Option<Session> {
        let v: Value = serde_json::from_str(t).ok()?;
        let t = |k| text(&v, k).ok();
        Some(Session { server: t("server")?, email: t("email")?, name: t("name")?, token: t("token")?, key: hex::decode(t("key")?).ok()?.try_into().ok()? })
    }
}

fn device(me: &Me) -> Value {
    let name: String = me.name.chars().filter(|c| !c.is_control()).take(80).collect();
    json!({ "name": name, "kind": if me.browser { "browser" } else { "computer" } })
}

impl fmt::Debug for Session {
    // not the key, which ends up in a log
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Session({} at {})", self.email, self.server)
    }
}
