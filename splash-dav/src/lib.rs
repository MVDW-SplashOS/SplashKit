//! Calendars of online accounts. Settings links them ([`put`]), Calendar's
//! service keeps them the same as on the server (its `src/sync.rs`), and
//! leaves a word on how that went ([`tell`]).
//!
//! Two ways: CalDAV (RFC 4791: Apple, Nextcloud and most others), and the
//! address of an iCalendar file, which can only be read. Google and Microsoft
//! let only apps that are registered with them do more than that.

use serde::{Deserialize, Serialize};
use splash_net::{Answer, Ask};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

// ---- what is linked ----

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Login {
    /// where to start looking
    pub url: String,
    pub user: String,
    pub pass: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    CalDav(Login),
    /// addresses of files, only to read
    Links(Vec<Link>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub url: String,
    /// of the calendar, when it was linked
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// of the account in Settings
    pub id: String,
    /// "Apple Work"
    pub name: String,
    pub how: How,
    /// the switch in Settings
    pub on: bool,
}

/// How the last time went, by account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Went {
    /// the last time that it worked, in seconds
    pub when: i64,
    /// what was wrong since
    pub error: String,
}

/// What is linked. Follow it to hear of changes. It has passwords: only the
/// user can read it, but it is not encrypted.
pub fn file() -> PathBuf {
    glib::user_data_dir().join("splashos/accounts/calendars.json")
}

/// How it went; follow it too.
pub fn went_file() -> PathBuf {
    glib::user_state_dir().join("splash-calendar/sync.json")
}

fn read<T: serde::de::DeserializeOwned>(path: &PathBuf) -> io::Result<Option<T>> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(io::Error::from),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn write(path: &PathBuf, what: &impl Serialize) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_vec_pretty(what)?;
    glib::file_set_contents_full(path, &text, glib::FileSetContentsFlags::CONSISTENT, 0o600).map_err(io::Error::other)
}

/// An error is not "none": who syncs would take the calendars away.
pub fn accounts() -> io::Result<Vec<Account>> {
    Ok(read(&file())?.unwrap_or_default())
}

/// Adds it, or takes the place of the one with its id.
pub fn put(a: Account) -> io::Result<()> {
    let mut all = accounts()?;
    match all.iter_mut().find(|o| o.id == a.id) {
        Some(o) => *o = a,
        None => all.push(a),
    }
    write(&file(), &all)
}

pub fn remove(id: &str) -> io::Result<()> {
    let mut all = accounts()?;
    all.retain(|a| a.id != id);
    write(&file(), &all)
}

pub fn went() -> BTreeMap<String, Went> {
    read(&went_file()).ok().flatten().unwrap_or_default()
}

pub fn tell(all: &BTreeMap<String, Went>) -> io::Result<()> {
    write(&went_file(), all)
}

// ---- the server ----

#[derive(Clone, Debug, PartialEq)]
pub struct Calendar {
    pub url: String,
    pub name: String,
    /// #rrggbb, or empty
    pub color: String,
    /// another one: something changed. Empty: the server does not say
    pub tag: String,
    pub read_only: bool,
}

/// An event with everything that belongs to it, as the server has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub url: String,
    pub etag: String,
    pub text: String,
}

pub const DENIED: &str = "The user name or the password was not accepted";

/// `https://host:port`
fn origin(url: &str) -> &str {
    let from = url.find("://").map_or(0, |i| i + 3);
    url[from..].find('/').map_or(url, |i| &url[..from + i])
}

fn host(url: &str) -> &str {
    let o = origin(url);
    let o = o.split_once("://").map_or(o, |x| x.1);
    let o = o.rsplit_once('@').map_or(o, |x| x.1);
    o.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(o, |x| x.0)
}

/// An address the server gave. The password goes there, so only to itself;
/// Apple has the calendars on other computers of its own.
fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.starts_with('/') && !href.starts_with("//") {
        return Some(format!("{}{href}", origin(base)));
    }
    let apple = |u: &str| host(u) == "icloud.com" || host(u).ends_with(".icloud.com");
    let safe = origin(href) == origin(base) || href.starts_with("https://") && (host(href) == host(base) || apple(base) && apple(href));
    (safe && !href.contains(char::is_whitespace)).then(|| href.to_string())
}

async fn ask(l: &Login, method: &str, url: &str, headers: &[(&str, &str)], body: String) -> Result<Answer, String> {
    let secret = glib::base64_encode(format!("{}:{}", l.user, l.pass).as_bytes());
    let mut a = Ask { url: url.into(), method: method.into(), headers: vec![("Authorization".into(), format!("Basic {secret}"))], body: (!body.is_empty()).then(|| body.into_bytes()) };
    for (k, v) in headers {
        a = a.header(k, v);
    }
    let a = splash_net::ask(a).await.map_err(|e| offline(&e))?;
    match a.status {
        401 => Err(DENIED.into()),
        _ => Ok(a),
    }
}

/// curl's words, for people.
fn offline(e: &str) -> String {
    let known = [("resolve host", "The server was not found"), ("onnect", "The server cannot be reached"), ("timed out", "The server does not answer"), ("ertificate", "The server cannot prove who it is")];
    known.iter().find(|(k, _)| e.contains(k)).map_or_else(|| e.to_string(), |k| k.1.to_string())
}

/// What a server says of several things at once (207).
async fn many(l: &Login, method: &str, url: &str, depth: &str, body: &str) -> Result<Vec<Found>, String> {
    let body = format!(r#"<?xml version="1.0" encoding="utf-8"?>{body}"#);
    let a = ask(l, method, url, &[("Depth", depth), ("Content-Type", "application/xml; charset=utf-8")], body).await?;
    match a.status {
        207 => found(url, &String::from_utf8_lossy(&a.body)),
        404 | 405 => Err("There are no calendars at this address".into()),
        403 => Err("The server does not allow it".into()),
        s => Err(format!("The server gave an error ({s})")),
    }
}

/// One `response`.
#[derive(Debug, Default)]
struct Found {
    url: String,
    /// nothing is there
    gone: bool,
    /// the names of properties, and their text
    text: BTreeMap<String, String>,
    /// the names of what is in them
    inside: BTreeMap<String, Vec<String>>,
    /// the address in them, and `name` attributes
    hrefs: BTreeMap<String, String>,
}

impl Found {
    fn text(&self, name: &str) -> &str {
        self.text.get(name).map_or("", |t| t.trim())
    }

    fn has(&self, name: &str, what: &str) -> bool {
        self.inside.get(name).is_some_and(|v| v.iter().any(|x| x == what))
    }
}

fn found(base: &str, xml: &str) -> Result<Vec<Found>, String> {
    let odd = |_| "The server gave an answer that is not about calendars".to_string();
    let doc = roxmltree::Document::parse(xml).map_err(odd)?;
    let named = |n: &roxmltree::Node, name: &str| n.is_element() && n.tag_name().name() == name;
    let mut out = Vec::new();
    for r in doc.root_element().children().filter(|n| named(n, "response")) {
        let Some(url) = r.children().find(|n| named(n, "href")).and_then(|h| resolve(base, h.text()?)) else { continue };
        let status = |n: &roxmltree::Node| n.children().find(|n| named(n, "status")).and_then(|s| s.text()?.split_whitespace().nth(1)?.parse::<u16>().ok());
        // "507": this is not all there is. Taking it for all would lose events
        if status(&r).is_some_and(|s| s >= 500) {
            return Err("The server did not give everything".into());
        }
        let mut f = Found { url, gone: status(&r) == Some(404), ..Default::default() };
        for p in r.children().filter(|n| named(n, "propstat")).filter(|p| status(p).is_none_or(|s| s < 300)) {
            for prop in p.children().filter(|n| named(n, "prop")).flat_map(|n| n.children()).filter(|n| n.is_element()) {
                let name = prop.tag_name().name().to_string();
                f.text.insert(name.clone(), prop.children().filter_map(|t| if t.is_text() { t.text() } else { None }).collect());
                let below: Vec<_> = prop.descendants().filter(|n| n.is_element() && *n != prop).collect();
                f.inside.insert(name.clone(), below.iter().map(|n| n.attribute("name").unwrap_or(n.tag_name().name()).to_string()).collect());
                if let Some(h) = below.iter().find(|n| named(n, "href")).and_then(|h| h.text()) {
                    f.hrefs.insert(name, h.to_string());
                }
            }
        }
        out.push(f);
    }
    Ok(out)
}

const SPACES: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:s="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/""#;

/// The calendars of an account that have events.
pub async fn calendars(l: &Login) -> Result<Vec<Calendar>, String> {
    let none = || "There are no calendars at this address".to_string();
    let next = |url: String, prop: &'static str| async move {
        let ns = if prop == "calendar-home-set" { "c" } else { "d" };
        let all = many(l, "PROPFIND", &url, "0", &format!("<d:propfind {SPACES}><d:prop><{ns}:{prop}/></d:prop></d:propfind>")).await?;
        all.iter().find_map(|f| resolve(&url, f.hrefs.get(prop)?)).ok_or_else(none)
    };
    let me = next(l.url.clone(), "current-user-principal").await?;
    let home = next(me, "calendar-home-set").await?;
    let body = format!("<d:propfind {SPACES}><d:prop><d:resourcetype/><d:displayname/><a:calendar-color/><s:getctag/><c:supported-calendar-component-set/><d:current-user-privilege-set/></d:prop></d:propfind>");
    let all = many(l, "PROPFIND", &home, "1", &body).await?;
    let events = |f: &&Found| f.has("resourcetype", "calendar") && (f.inside.get("supported-calendar-component-set").is_none_or(|v| v.is_empty()) || f.has("supported-calendar-component-set", "VEVENT"));
    Ok(all.iter().filter(events).map(|f| {
        let may = |p: &str| f.has("current-user-privilege-set", p);
        let last = f.url.trim_end_matches('/').rsplit('/').next().unwrap_or("Calendar");
        Calendar {
            url: f.url.clone(),
            name: Some(f.text("displayname")).filter(|n| !n.is_empty()).unwrap_or(last).to_string(),
            color: f.text("calendar-color").get(..7).filter(|c| c.starts_with('#') && c[1..].chars().all(|c| c.is_ascii_hexdigit())).unwrap_or("").to_lowercase(),
            tag: f.text("getctag").into(),
            // a server that says nothing says no when it comes to it
            read_only: f.inside.get("current-user-privilege-set").is_some_and(|v| !v.is_empty()) && !["all", "write", "write-content", "bind"].iter().any(|p| may(p)),
        }
    }).collect())
}

/// What is in a calendar: the address of everything, and its etag.
pub async fn etags(l: &Login, calendar: &str) -> Result<BTreeMap<String, String>, String> {
    let all = many(l, "PROPFIND", calendar, "1", &format!("<d:propfind {SPACES}><d:prop><d:getetag/><d:resourcetype/></d:prop></d:propfind>")).await?;
    if all.is_empty() {
        // at least itself
        return Err("The server gave an answer that is not about calendars".into());
    }
    Ok(all.into_iter().filter(|f| !f.gone && !f.has("resourcetype", "collection") && !f.text("getetag").is_empty()).map(|f| (f.url.clone(), f.text("getetag").to_string())).collect())
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// These events, under the addresses that were asked: servers do not always
/// write them the same way (%40 and @). One that is gone in the meantime is
/// not in the answer.
pub async fn items(l: &Login, calendar: &str, urls: &[String]) -> Result<Vec<Item>, String> {
    let plain = |u: &str| glib::Uri::unescape_string(u, None).map_or_else(|| u.to_string(), |s| s.to_string());
    let asked: BTreeMap<String, &String> = urls.iter().map(|u| (plain(u), u)).collect();
    let mut out = Vec::new();
    for some in urls.chunks(50) {
        let hrefs: String = some.iter().map(|u| format!("<d:href>{}</d:href>", xml_text(&u[origin(u).len()..]))).collect();
        let all = many(l, "REPORT", calendar, "1", &format!("<c:calendar-multiget {SPACES}><d:prop><d:getetag/><c:calendar-data/></d:prop>{hrefs}</c:calendar-multiget>")).await?;
        out.extend(all.into_iter().filter(|f| !f.text("calendar-data").is_empty()).filter_map(|f| {
            Some(Item { etag: f.text("getetag").into(), text: f.text("calendar-data").into(), url: asked.get(&plain(&f.url))?.to_string() })
        }));
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sent {
    Done,
    /// somebody else was first
    Changed,
    /// never: it is not right, or not allowed
    Refused,
}

async fn send(l: &Login, method: &str, url: &str, etag: Option<&str>, body: String) -> Result<Sent, String> {
    let when = match etag {
        Some(e) => ("If-Match", e),
        None => ("If-None-Match", "*"),
    };
    let a = ask(l, method, url, &[when, ("Content-Type", "text/calendar; charset=utf-8")], body).await?;
    match a.status {
        200..=299 => Ok(Sent::Done),
        404 | 410 if method == "DELETE" => Ok(Sent::Done),
        404 | 409 | 410 | 412 => Ok(Sent::Changed),
        400 | 403 | 405 | 413 | 415 | 422 => Ok(Sent::Refused),
        s => Err(format!("The server gave an error ({s})")),
    }
}

/// A new event (no etag), or a change of the one with this etag.
pub async fn upload(l: &Login, url: &str, etag: Option<&str>, text: String) -> Result<Sent, String> {
    send(l, "PUT", url, etag, text).await
}

pub async fn delete(l: &Login, url: &str, etag: &str) -> Result<Sent, String> {
    send(l, "DELETE", url, Some(etag), String::new()).await
}

/// The address of a file as people paste it.
pub fn link(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix("webcal://").or(t.strip_prefix("webcals://")).map_or(t.to_string(), |r| format!("https://{r}"));
    ((t.starts_with("https://") || t.starts_with("http://")) && !host(&t).is_empty() && !t.contains(char::is_whitespace)).then_some(t)
}

/// The name in an iCalendar file.
pub fn name(text: &str) -> Option<String> {
    let l = text.lines().take_while(|l| !l.starts_with("BEGIN:VEVENT")).find(|l| l.starts_with("X-WR-CALNAME"))?;
    let n = l.split_once(':')?.1.trim().replace("\\,", ",").replace("\\;", ";");
    (!n.is_empty()).then_some(n)
}

/// The iCalendar file at a link.
pub async fn linked(url: &str) -> Result<String, String> {
    let a = splash_net::ask(Ask::get(url)).await.map_err(|e| offline(&e))?;
    let text = String::from_utf8_lossy(&a.body).into_owned();
    match a.status {
        200 if text.trim_start_matches('\u{feff}').trim_start().starts_with("BEGIN:VCALENDAR") => Ok(text),
        200 => Err("There is no calendar at this address".into()),
        401 | 403 | 404 | 410 => Err("There is no calendar at this address any more, or it is not shared".into()),
        s => Err(format!("The server gave an error ({s})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_password_goes() {
        let r = |b, h| resolve(b, h);
        assert_eq!(r("https://h:8/dav/", "/x/").as_deref(), Some("https://h:8/x/"));
        assert_eq!(r("https://caldav.icloud.com/", "https://p42-caldav.icloud.com:443/1/").as_deref(), Some("https://p42-caldav.icloud.com:443/1/"));
        assert_eq!(r("http://h/", "https://h/x").as_deref(), Some("https://h/x"));
        for bad in ["https://evil.com/", "//evil.com/", "http://p42-caldav.icloud.com/", "https://icloud.com.evil.com/", "https://caldav.icloud.com@evil.com/", "x"] {
            assert_eq!(r("https://caldav.icloud.com/", bad), None, "{bad}");
        }
        assert_eq!(link(" webcal://a.b/c.ics ").as_deref(), Some("https://a.b/c.ics"));
        assert_eq!(name("BEGIN:VCALENDAR\r\nX-WR-CALNAME;X=1:Work\\, more\r\nBEGIN:VEVENT").as_deref(), Some("Work, more"));
        assert!(link("file:///etc/passwd").is_none() && link("https://").is_none() && link("a b").is_none());
    }

    #[test]
    fn answers() {
        let xml = r#"<?xml version="1.0"?><multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
<response><href>/c/work/</href><propstat><prop><resourcetype><collection/><C:calendar/></resourcetype><displayname>Work &amp; more</displayname>
<C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set></prop><status>HTTP/1.1 200 OK</status></propstat>
<propstat><prop><getctag xmlns="http://calendarserver.org/ns/">no</getctag></prop><status>HTTP/1.1 404 Not Found</status></propstat></response>
<response><href>/c/x.ics</href><status>HTTP/1.1 404 Not Found</status></response>
<response><href>https://evil.com/</href></response></multistatus>"#;
        let f = found("https://h/c/", xml).unwrap();
        assert_eq!((f.len(), f[0].url.as_str(), f[0].text("displayname"), f[0].text("getctag"), f[1].gone), (2, "https://h/c/work/", "Work & more", "", true));
        assert!(f[0].has("resourcetype", "calendar") && f[0].has("supported-calendar-component-set", "VEVENT"));
        assert!(found("https://h/", "<html><br></html>").is_err());
    }
}
