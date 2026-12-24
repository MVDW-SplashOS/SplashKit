//! What there is: the AppStream catalogues flatpak keeps of its remotes. A
//! line per app stays in memory; the rest of its component is read from the
//! file when its page opens.

use crate::images::Icon;
use crate::video::Video;
use gtk::gio;
use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Whose build it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Upstream,
    /// only from SplashOS
    Own,
    /// SplashOS changed it
    Changed,
}

#[derive(Debug)]
pub struct Source {
    pub remote: String,
    /// of the installation for one user
    pub user: bool,
    stock: Stock,
}

/// Where the rest of an app is.
#[derive(Debug)]
enum Stock {
    /// flatpak's catalogue, and the folder with icons beside it
    Files { file: File, icons: PathBuf },
    /// made for the website by UserPackages: `app/ID.xml`, `icon/ID.png`
    Web(String),
}

#[derive(Clone, Debug)]
pub struct App {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub developer: String,
    pub categories: Vec<String>,
    /// it has no window
    pub terminal: bool,
    /// what to type there
    pub commands: Vec<String>,
    pub kind: Kind,
    /// what SplashOS changed
    pub note: String,
    pub verified: bool,
    /// the app's own colour, on light and on dark
    pub colors: [Option<String>; 2],
    /// app/ID/ARCH/BRANCH
    pub reference: String,
    pub version: String,
    pub released: i64,
    pub license: String,
    /// name, keywords and the rest, in small letters
    words: String,
    span: (u64, usize),
    pub source: Arc<Source>,
}

#[derive(Clone, Debug)]
pub struct Addon {
    pub name: String,
    pub summary: String,
    pub reference: String,
    pub extends: Vec<String>,
    pub source: Arc<Source>,
}

#[derive(Default)]
pub struct Catalog {
    pub apps: Vec<Arc<App>>,
    at: HashMap<String, usize>,
    pub addons: Vec<Addon>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Pango markup
    Text(String),
    Item(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    pub caption: String,
    /// width, height, address; the smallest first
    pub images: Vec<(i32, i32, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub date: i64,
    pub notes: Vec<Block>,
}

#[derive(Clone, Debug, Default)]
pub struct Details {
    pub description: Vec<Block>,
    pub shots: Vec<Shot>,
    pub videos: Vec<Video>,
    pub releases: Vec<Release>,
    pub urls: HashMap<String, String>,
    /// None: the app does not say
    pub age: Option<u32>,
}

/// How well a language suits: the lower the better, None is not at all.
fn suits(node: &Node, langs: &[String]) -> Option<usize> {
    match node.attributes().find(|a| a.name() == "lang") {
        None => Some(langs.len()),
        Some(l) => langs.iter().position(|x| x.eq_ignore_ascii_case(&l.value().replace('-', "_"))),
    }
}

/// The child in the best language.
fn local<'a, 'i>(node: &Node<'a, 'i>, name: &str, langs: &[String]) -> Option<Node<'a, 'i>> {
    node.children().filter(|c| c.has_tag_name(name)).filter_map(|c| suits(&c, langs).map(|s| (s, c))).min_by_key(|(s, _)| *s).map(|(_, c)| c)
}

fn text(node: Option<Node>) -> String {
    node.and_then(|n| n.text()).map(one_line).unwrap_or_default()
}

fn one_line(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn child<'a, 'i>(node: &Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// The languages of the session, the best first, without encodings.
pub fn languages() -> Vec<String> {
    let mut l: Vec<String> = Vec::new();
    for n in glib::language_names() {
        let n = n.split('.').next().unwrap_or("").to_string();
        if n != "C" && !n.is_empty() && !l.contains(&n) {
            l.push(n);
        }
    }
    l
}

/// Where every component is in the text.
fn spans(xml: &str) -> Vec<(usize, usize)> {
    const END: &str = "</component>";
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = xml[at..].find("<component").map(|i| i + at) {
        // <components> begins with it too
        if !xml.as_bytes().get(start + 10).is_some_and(|c| c.is_ascii_whitespace() || *c == b'>') {
            at = start + 10;
            continue;
        }
        let Some(end) = xml[start..].find(END).map(|i| i + start + END.len()) else { break };
        found.push((start, end));
        at = end;
    }
    found
}

enum Found {
    App(App),
    Addon(Addon),
}

fn component(xml: &str, start: usize, source: &Arc<Source>, langs: &[String]) -> Option<Found> {
    let doc = Document::parse(xml).ok()?;
    let c = doc.root_element();
    let reference = text(c.children().find(|b| b.has_tag_name("bundle") && b.attribute("type") == Some("flatpak")));
    let id = text(child(&c, "id"));
    let name = text(local(&c, "name", langs));
    if reference.is_empty() || id.is_empty() || name.is_empty() {
        return None;
    }
    let summary = text(local(&c, "summary", langs));
    let kind = c.attribute("type").unwrap_or("");
    if kind == "addon" {
        let extends = c.children().filter(|e| e.has_tag_name("extends")).map(|e| text(Some(e)).trim_end_matches(".desktop").to_string()).collect();
        return Some(Found::Addon(Addon { name, summary, reference, extends, source: source.clone() }));
    }
    if !matches!(kind, "desktop" | "desktop-application" | "web-application" | "console-application") {
        return None;
    }
    // the id in the reference is the one flatpak knows
    let id = reference.split('/').nth(1)?.to_string();
    let custom = |key: &str| c.children().filter(|x| x.has_tag_name("custom") || x.has_tag_name("metadata")).flat_map(|x| x.children()).find(|v| v.attribute("key") == Some(key)).and_then(|v| v.text()).unwrap_or("").to_string();
    let color = |scheme: &str| {
        let b = child(&c, "branding")?;
        let all = || b.children().filter(|x| x.has_tag_name("color") && x.attribute("type") == Some("primary"));
        let c = all().find(|x| x.attribute("scheme_preference") == Some(scheme)).or_else(|| all().find(|x| !x.has_attribute("scheme_preference")))?;
        c.text().map(str::trim).filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())).map(|c| c.to_lowercase())
    };
    let list = |outer: &str, inner: &str| child(&c, outer).into_iter().flat_map(|x| x.children().filter(|k| k.has_tag_name(inner)).filter_map(|k| k.text()).map(|t| t.trim().to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
    let developer = child(&c, "developer").map(|d| text(local(&d, "name", langs))).filter(|d| !d.is_empty()).unwrap_or_else(|| text(local(&c, "developer_name", langs)));
    let newest = child(&c, "releases").and_then(|r| r.children().filter(|r| r.has_tag_name("release")).max_by_key(when));
    let keywords: Vec<String> = c.children().filter(|k| k.has_tag_name("keywords") && suits(k, langs).is_some()).flat_map(|k| k.children().filter_map(|w| w.text().map(one_line)).collect::<Vec<_>>()).collect();
    let mut categories = list("categories", "category");
    let terminal = kind == "console-application";
    let mut commands = Vec::new();
    if terminal {
        categories.push(TERMINAL.into());
        commands = list("provides", "binary");
        if commands.is_empty() {
            // the short name, which every app has (flatpak-commands in SplashOS)
            commands.push(id.rsplit('.').next().unwrap_or(&id).to_lowercase());
        }
    }
    let words = format!("{}\n{}\n{}\n{}\n{}\n{}", name, keywords.join("\n"), commands.join("\n"), summary, developer, id).to_lowercase();
    Some(Found::App(App {
        kind: match custom("splashos::kind").as_str() {
            "own" => Kind::Own,
            "patch" | "tweak" => Kind::Changed,
            _ => Kind::Upstream,
        },
        note: custom("splashos::note"),
        verified: custom("flathub::verification::verified") == "true",
        colors: [color("light"), color("dark")],
        version: newest.and_then(|r| r.attribute("version")).unwrap_or("").to_string(),
        released: newest.as_ref().map(when).unwrap_or(0),
        license: text(child(&c, "project_license")),
        span: (start as u64, xml.len()),
        source: source.clone(),
        id, name, summary, developer, categories, terminal, commands, reference, words,
    }))
}

/// The category of everything without a window; AppStream has none for it.
pub const TERMINAL: &str = "X-Terminal";

fn when(r: &Node) -> i64 {
    r.attribute("timestamp").and_then(|t| t.parse().ok()).or_else(|| r.attribute("date").and_then(day)).unwrap_or(0)
}

/// 2026-12-23, as seconds.
fn day(d: &str) -> Option<i64> {
    let mut p = d.split(['-', 'T']).map(|x| x.parse::<i32>().ok());
    glib::DateTime::from_utc(p.next()??, p.next()??, p.next()??, 0, 0, 0.0).ok().map(|d| d.to_unix())
}

impl Catalog {
    /// Reads the catalogues in these folders; an app in more than one is the
    /// first one's.
    pub fn read(dirs: &[(String, bool, PathBuf)], langs: &[String]) -> Catalog {
        let mut all = Catalog::default();
        for (remote, user, dir) in dirs {
            match read(remote, *user, dir, langs) {
                Ok(found) => all.add(found),
                Err(e) => glib::g_warning!("splash-store", "{}: {e}", dir.display()),
            }
        }
        all
    }

    /// The catalogue of the website: `index.xml` in the folder at `base`.
    pub fn web(xml: &str, remote: &str, base: &str, langs: &[String]) -> Catalog {
        let source = Arc::new(Source { remote: remote.into(), user: false, stock: Stock::Web(base.trim_end_matches('/').into()) });
        let mut all = Catalog::default();
        all.add(spans(xml).into_iter().filter_map(|(a, b)| component(&xml[a..b], a, &source, langs)));
        all
    }

    fn add(&mut self, found: impl IntoIterator<Item = Found>) {
        for f in found {
            match f {
                Found::App(a) if !self.at.contains_key(&a.id) => {
                    self.at.insert(a.id.clone(), self.apps.len());
                    self.apps.push(Arc::new(a));
                }
                Found::App(_) => {}
                Found::Addon(a) => {
                    if !self.addons.iter().any(|x| x.reference == a.reference) {
                        self.addons.push(a);
                    }
                }
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Arc<App>> {
        self.at.get(id).map(|i| &self.apps[*i])
    }

    /// The best matches first. Every word must be somewhere.
    pub fn search(&self, query: &str, popular: impl Fn(&str) -> usize) -> Vec<Arc<App>> {
        let q = query.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u32, usize, &Arc<App>)> = self
            .apps
            .iter()
            .filter(|a| words.iter().all(|w| a.words.contains(w)))
            .map(|a| {
                let name = a.words.split('\n').next().unwrap_or("");
                let line = |w: &str| a.words.split('\n').skip(1).any(|l| l == w);
                let score = if name == q {
                    0
                } else if name.starts_with(&q) {
                    1
                } else if name.split(|c: char| !c.is_alphanumeric()).any(|n| n.starts_with(words[0])) && words.iter().all(|w| name.contains(w)) {
                    2
                } else if name.contains(&q) || line(&q) {
                    3
                } else if words.iter().all(|w| name.contains(w) || line(w)) {
                    4
                } else {
                    5
                };
                (score, popular(&a.id), a)
            })
            .collect();
        found.sort_by(|a, b| (a.0, a.1, &a.2.name).cmp(&(b.0, b.1, &b.2.name)));
        found.into_iter().map(|(_, _, a)| a.clone()).collect()
    }

    pub fn addons_of(&self, id: &str) -> Vec<&Addon> {
        let mut a: Vec<_> = self.addons.iter().filter(|a| a.extends.iter().any(|e| e == id)).collect();
        a.sort_by_key(|a| a.name.to_lowercase());
        a
    }
}

fn read(remote: &str, user: bool, dir: &Path, langs: &[String]) -> std::io::Result<Vec<Found>> {
    let file = File::open(dir.join("appstream.xml"))?;
    let xml = std::io::read_to_string(&file)?;
    // flatpak puts a new folder in place at an update: keep to this one
    let icons = dir.canonicalize()?.join("icons");
    let source = Arc::new(Source { remote: remote.to_string(), user, stock: Stock::Files { file, icons } });
    let spans = spans(&xml);
    let parts = std::thread::available_parallelism().map_or(2, |n| n.get()).min(4);
    Ok(std::thread::scope(|s| {
        let jobs: Vec<_> = spans
            .chunks(spans.len().div_ceil(parts).max(1))
            .map(|chunk| {
                let (xml, source) = (&xml, &source);
                s.spawn(move || chunk.iter().filter_map(|(a, b)| component(&xml[*a..*b], *a, source, langs)).collect::<Vec<_>>())
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
    }))
}

impl Details {
    /// One picture of the app, about this wide.
    pub fn picture(&self, width: i32) -> Option<String> {
        let all = &self.shots.first()?.images;
        all.iter().find(|i| i.0 >= width).or(all.last()).map(|i| i.2.clone())
    }
}

impl App {
    /// The file with its icon, for about this many pixels.
    pub fn icon_file(&self, size: i32) -> Option<PathBuf> {
        let Stock::Files { icons, .. } = &self.source.stock else { return None };
        let order: &[&str] = if size <= 64 { &["64x64", "128x128", "48x48"] } else { &["128x128@2", "128x128", "64x64"] };
        let name = [format!("{}.png", self.id), format!("{}.desktop.png", self.id)];
        order.iter().flat_map(|d| name.iter().map(move |n| icons.join(d).join(n))).find(|p| p.exists())
    }

    /// Its icon, for about this many pixels.
    pub fn icon(&self, size: i32) -> Option<Icon> {
        match &self.source.stock {
            Stock::Files { .. } => self.icon_file(size).map(Icon::File),
            Stock::Web(base) => Some(Icon::Web(format!("{base}/icon/{}.png", self.id))),
        }
    }

    /// The rest of what there is to say, at once. None: it has to be fetched, with [`App::read`].
    pub fn details(&self, langs: &[String]) -> Option<Details> {
        let Stock::Files { file, .. } = &self.source.stock else { return None };
        let mut buf = vec![0; self.span.1];
        if file.read_exact_at(&mut buf, self.span.0).is_err() {
            return Some(Details::default());
        }
        Some(String::from_utf8(buf).ok().and_then(|xml| details(&xml, langs)).unwrap_or_default())
    }

    /// The same, off the main thread or from the web.
    pub async fn read(self: &Arc<Self>, langs: &[String]) -> Details {
        let langs = langs.to_vec();
        if let Stock::Web(base) = &self.source.stock {
            let xml = splash_net::get(&format!("{base}/app/{}.xml", self.id)).await;
            // the pictures are with the server too: some of their hosts let no page read them
            let xml = xml.ok().and_then(|x| String::from_utf8(x).ok()).map(|x| x.replace(">media:", &format!(">{base}/media/")));
            return xml.and_then(|x| details(&x, &langs)).unwrap_or_default();
        }
        let me = self.clone();
        gio::spawn_blocking(move || me.details(&langs)).await.ok().flatten().unwrap_or_default()
    }

    pub fn free(&self) -> bool {
        let l = self.license.to_lowercase();
        !l.is_empty() && !l.contains("proprietary") && !l.contains("licenseref")
    }

    pub fn is(&self, categories: &[&str]) -> bool {
        self.categories.iter().any(|c| categories.contains(&c.as_str()))
    }
}

fn details(xml: &str, langs: &[String]) -> Option<Details> {
    let doc = Document::parse(xml).ok()?;
    let c = doc.root_element();
    let mut shots: Vec<(bool, Shot)> = child(&c, "screenshots")
        .into_iter()
        .flat_map(|s| s.children().filter(|s| s.has_tag_name("screenshot")).collect::<Vec<_>>())
        .map(|s| {
            let n = |i: &Node, k| i.attribute(k).and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut images: Vec<_> = s.children().filter(|i| i.has_tag_name("image") && suits(i, langs).is_some()).filter_map(|i| Some((n(&i, "width"), n(&i, "height"), i.text()?.trim().to_string()))).filter(|i| i.2.starts_with("http") || i.2.starts_with("file:")).collect();
            images.sort();
            images.dedup();
            (s.attribute("type") != Some("default"), Shot { caption: text(local(&s, "caption", langs)), images })
        })
        .filter(|s| !s.1.images.is_empty())
        .collect();
    shots.sort_by_key(|s| s.0);
    let videos = child(&c, "screenshots")
        .into_iter()
        .flat_map(|s| s.children().filter(|s| s.has_tag_name("screenshot")).collect::<Vec<_>>())
        .filter_map(|s| {
            let v = s.children().filter(|v| v.has_tag_name("video")).find(|v| suits(v, langs).is_some())?;
            Video::new(v.text()?, &text(local(&s, "caption", langs)))
        })
        .collect();
    let mut releases: Vec<Release> = child(&c, "releases")
        .into_iter()
        .flat_map(|r| r.children().filter(|r| r.has_tag_name("release")).collect::<Vec<_>>())
        .map(|r| Release { version: r.attribute("version").unwrap_or("").into(), date: when(&r), notes: blocks(&r, langs) })
        .collect();
    releases.sort_by_key(|r| std::cmp::Reverse(r.date));
    Some(Details {
        description: blocks(&c, langs),
        shots: shots.into_iter().map(|s| s.1).collect(),
        videos,
        releases,
        urls: c.children().filter(|u| u.has_tag_name("url")).filter_map(|u| Some((u.attribute("type")?.to_string(), u.text()?.trim().to_string()))).filter(|u| u.1.starts_with("http")).collect(),
        age: child(&c, "content_rating").map(|r| r.children().filter(|a| a.has_tag_name("content_attribute")).map(|a| age(a.attribute("id").unwrap_or(""), a.text().unwrap_or("").trim())).max().unwrap_or(0)),
    })
}

fn blocks(node: &Node, langs: &[String]) -> Vec<Block> {
    let Some(d) = local(node, "description", langs) else { return Vec::new() };
    // one description a language, or one with every paragraph in each
    let best = |n: &Node| {
        let twins = |k: &Node| k.parent().into_iter().flat_map(|p| p.children().collect::<Vec<_>>()).filter_map(|x| suits(&x, langs)).min();
        suits(n, langs).is_some_and(|s| !n.has_attribute(("http://www.w3.org/XML/1998/namespace", "lang")) || Some(s) == twins(n))
    };
    let mut found = Vec::new();
    for b in d.children().filter(|b| b.is_element() && best(b)) {
        if b.has_tag_name("p") {
            found.push(Block::Text(markup(&b)));
        } else {
            let ordered = b.has_tag_name("ol");
            for (i, li) in b.children().filter(|l| l.has_tag_name("li") && best(l)).enumerate() {
                let sign = if ordered { format!("{}.", i + 1) } else { "•".into() };
                found.push(Block::Item(format!("{sign}\u{2002}{}", markup(&li))));
            }
        }
    }
    found.retain(|b| !matches!(b, Block::Text(t) if t.is_empty()));
    found
}

fn markup(node: &Node) -> String {
    fn go(n: &Node, out: &mut String) {
        for c in n.children() {
            if let Some(t) = c.text().filter(|_| c.is_text()) {
                out.push_str(&glib::markup_escape_text(t));
            } else if let Some(tag) = match c.tag_name().name() {
                "em" => Some("i"),
                "code" => Some("tt"),
                _ => None,
            } {
                out.push_str(&format!("<{tag}>"));
                go(&c, out);
                out.push_str(&format!("</{tag}>"));
            }
        }
    }
    let mut s = String::new();
    go(node, &mut s);
    one_line(&s)
}

/// From what age, as Common Sense Media has it; the table AppStream uses.
fn age(id: &str, value: &str) -> u32 {
    let ages = match id {
        "violence-cartoon" => [3, 4, 6],
        "violence-fantasy" => [3, 7, 8],
        "violence-realistic" => [4, 9, 14],
        "violence-bloodshed" => [9, 11, 18],
        "violence-sexual" => [18, 18, 18],
        "violence-desecration" => [13, 15, 18],
        "violence-slavery" => [13, 15, 18],
        "violence-worship" => [13, 15, 18],
        "drugs-alcohol" => [11, 13, 16],
        "drugs-narcotics" => [12, 14, 17],
        "drugs-tobacco" => [10, 13, 13],
        "sex-nudity" => [12, 14, 14],
        "sex-themes" => [13, 14, 15],
        "sex-homosexuality" => [0, 0, 0],
        "sex-prostitution" => [12, 14, 18],
        "sex-adultery" => [8, 10, 18],
        "sex-appearance" => [0, 10, 15],
        "language-profanity" => [8, 11, 14],
        "language-humor" => [3, 8, 14],
        "language-discrimination" => [9, 10, 11],
        "money-advertising" => [7, 8, 10],
        "money-gambling" => [7, 10, 18],
        "money-purchasing" => [12, 14, 15],
        "social-chat" => [4, 10, 13],
        "social-audio" => [15, 15, 15],
        "social-contacts" => [12, 12, 12],
        "social-info" => [0, 13, 13],
        "social-location" => [13, 13, 13],
        _ => [0, 0, 0],
    };
    match value {
        "mild" => ages[0],
        "moderate" => ages[1],
        "intense" => ages[2],
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(langs: &[&str]) -> Catalog {
        let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/catalog"));
        let langs: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
        Catalog::read(&[("splashos".into(), true, dir)], &langs)
    }

    #[test]
    fn apps() {
        let c = catalog(&[]);
        assert_eq!(c.apps.len(), 6, "{:?}", c.apps.iter().map(|a| &a.id).collect::<Vec<_>>());
        let a = c.get("org.example.Paint").unwrap();
        assert_eq!((a.name.as_str(), a.developer.as_str(), a.version.as_str(), a.kind, a.verified), ("Paint", "Example People", "2.0", Kind::Changed, true));
        assert_eq!(a.note, "Starts faster");
        assert_eq!(a.colors, [Some("#ffcc00".into()), Some("#332200".into())]);
        assert_eq!(a.reference, "app/org.example.Paint/x86_64/stable");
        assert!(a.free() && a.is(&["Graphics"]) && a.icon_file(64).is_some() && a.icon_file(128).is_some());
        assert_eq!(c.get("com.splashos.Hello").unwrap().kind, Kind::Own);
        assert_eq!(c.addons_of("org.example.Paint").iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Brushes"]);
        // the same twice: the first counts
        let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/catalog"));
        let c = Catalog::read(&[("a".into(), true, dir.clone()), ("b".into(), true, dir), ("c".into(), true, "/nothing".into())], &[]);
        assert_eq!((c.apps.len(), c.apps[0].source.remote.as_str(), c.addons.len()), (6, "a", 1));
    }

    #[test]
    fn languages() {
        let c = catalog(&["nl_NL", "nl"]);
        let a = c.get("org.example.Paint").unwrap();
        assert_eq!((a.name.as_str(), a.summary.as_str()), ("Verf", "Teken en schilder"));
        let d = a.details(&["nl_NL".into(), "nl".into()]).unwrap();
        assert_eq!(d.description[0], Block::Text("Een <i>klein</i> tekenprogramma &amp; meer.".into()));
        assert_eq!(d.description.len(), 1);
    }

    #[test]
    fn all_of_it() {
        let c = catalog(&[]);
        let d = c.get("org.example.Paint").unwrap().details(&[]).unwrap();
        assert_eq!(d.description[0], Block::Text("A <i>small</i> &amp; quick painting app.".into()));
        assert_eq!(d.description[1], Block::Item("•\u{2002}Layers".into()));
        assert_eq!(d.shots.len(), 2);
        assert_eq!(d.videos.iter().map(|v| (v.url.as_str(), v.caption.as_str())).collect::<Vec<_>>(), [("https://example.org/film.webm", "It moves")]);
        assert_eq!(d.shots[0].caption, "The canvas");
        assert_eq!(d.shots[0].images.iter().map(|i| i.0).collect::<Vec<_>>(), [320, 640]);
        assert_eq!(d.releases.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["2.0", "1.0"]);
        assert_eq!(d.urls["homepage"], "https://example.org");
        assert!(!d.urls.contains_key("donation"), "not a web address");
        assert_eq!(d.age, Some(10));
        assert_eq!(c.get("org.example.Chess").unwrap().details(&[]).unwrap().age, None);
        assert_eq!(age("violence-sexual", "none"), 0);
    }

    #[test]
    fn on_the_web() {
        let c = Catalog::web(include_str!("../tests/catalog/appstream.xml"), "splashos", "https://a/web/", &[]);
        let a = c.get("org.example.Paint").unwrap();
        assert_eq!((c.apps.len(), a.icon(64), a.details(&[]).is_none()), (6, Some(Icon::Web("https://a/web/icon/org.example.Paint.png".into())), true));
    }

    #[test]
    fn searching() {
        let c = catalog(&[]);
        let find = |q: &str| c.search(q, |id| if id == "org.example.Chess" { 0 } else { 9 }).iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert_eq!(find("paint")[0], "Paint");
        assert_eq!(find("PAI"), ["Paint", "Paintball"]);
        // what to type
        assert_eq!(find("trm-fmt"), ["Term"]);
        let term = c.get("org.example.Term").unwrap();
        assert!(term.is(&[TERMINAL]) && !c.get("org.example.Chess").unwrap().terminal);
        assert_eq!(term.commands, ["trm", "trm-fmt"]);
        // a keyword, and a word of the summary
        assert_eq!(find("drawing"), ["Paint"]);
        assert_eq!(find("board game"), ["Chess"]);
        assert!(find("  ").is_empty() && find("nothing like it").is_empty());
    }
}
