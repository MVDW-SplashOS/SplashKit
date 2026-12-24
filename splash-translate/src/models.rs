//! What has to be downloaded first: a model for each language, both ways (from
//! Mozilla, as in Firefox), and the models that read text (PaddleOCR). Every
//! file is checked before it is used.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

const LIST: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/translations-models-v2/records";
const FILES: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
const READERS: [&str; 2] = ["https://github.com/MVDW-SplashOS/SplashTranslate/releases/download/reading-1/", "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/"];

/// Which model reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Letters {
    /// Latin, Chinese and Japanese
    Common,
    Slavic,
    Cyrillic,
    Greek,
    Arabic,
    Devanagari,
    Korean,
    Tamil,
    Telugu,
    Thai,
    /// nothing reads it yet
    None,
}

/// Path at the source, checksum, size.
type File = (&'static str, &'static str, u64);

const FINDER: File = ("PP-OCRv6/det/PP-OCRv6_det_small.onnx", "090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f", 9929594);

impl Letters {
    fn file(self) -> Option<File> {
        Some(match self {
            Letters::Common => ("PP-OCRv6/rec/PP-OCRv6_rec_small.onnx", "6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884", 21234383),
            Letters::Slavic => ("PP-OCRv5/rec/eslav_PP-OCRv5_rec_mobile.onnx", "08705d6721849b1347d26187f15a5e362c431963a2a62bfff4feac578c489aab", 7911802),
            Letters::Cyrillic => ("PP-OCRv5/rec/cyrillic_PP-OCRv5_rec_mobile.onnx", "90f761b4bfcce0c8c561c0cb5c887b0971d3ec01c32164bdf7374a35b0982711", 8074092),
            Letters::Greek => ("PP-OCRv5/rec/el_PP-OCRv5_rec_mobile.onnx", "b4368bccd557123c702b7549fee6cd1e94b581337d1c9b65310f109131542b7f", 7832350),
            Letters::Arabic => ("PP-OCRv5/rec/arabic_PP-OCRv5_rec_mobile.onnx", "c1192e632d0baa9146ae5b756a0e635e3dc63c1733737ebfd1629e87144e9295", 8023828),
            Letters::Devanagari => ("PP-OCRv5/rec/devanagari_PP-OCRv5_rec_mobile.onnx", "d6f0a906580e3fa6b324a318718f1f31f268b6ea8ef985f91c2012a37f52c91e", 7940361),
            Letters::Korean => ("PP-OCRv5/rec/korean_PP-OCRv5_rec_mobile.onnx", "cd6e2ea50f6943ca7271eb8c56a877a5a90720b7047fe9c41a2e541a25773c9b", 13488748),
            Letters::Tamil => ("PP-OCRv5/rec/ta_PP-OCRv5_rec_mobile.onnx", "a42448808b7dea87597336f12438935f40353f1949e8360acd9e06b4da21bfe1", 7909926),
            Letters::Telugu => ("PP-OCRv5/rec/te_PP-OCRv5_rec_mobile.onnx", "a3690451b50028a09a3316a1274f7c05728151ea3f8fd392696397a7fefcbd92", 7923102),
            Letters::Thai => ("PP-OCRv5/rec/th_PP-OCRv5_rec_mobile.onnx", "de541dd83161c241ff426f7ecfd602a0ba77d686cf3ab9a6c255ea82fd08006e", 7915294),
            Letters::None => return None,
        })
    }

    pub fn can_be_read(self) -> bool {
        self != Letters::None
    }
}

/// One thing to download.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// from, to
    Way(String, String),
    Finder,
    Reader(Letters),
}

/// A file of a way: its name here, where it is, checksum of what comes, and
/// how large it is there and here.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    name: &'static str,
    location: String,
    hash: String,
    size: u64,
    unpacked: u64,
}

#[derive(Clone, Debug, PartialEq)]
struct Way {
    from: String,
    to: String,
    pieces: Vec<Piece>,
}

/// What Mozilla has: of every way the newest.
fn ways(list: &Value) -> Vec<Way> {
    type Version = Vec<u32>;
    let mut all: Vec<(Version, Way)> = Vec::new();
    let text = |r: &Value, k: &str| r[k].as_str().unwrap_or_default().to_string();
    for r in list["data"].as_array().into_iter().flatten() {
        // not the smaller ones for phones, or those for test versions of Firefox
        if !matches!(text(r, "filter_expression").as_str(), "" | "env.appinfo.OS != 'Android'") {
            continue;
        }
        let name = match r["fileType"].as_str() {
            Some("model") => "model",
            Some("vocab") => "vocab",
            Some("srcvocab") => "source",
            Some("trgvocab") => "target",
            // "lex" only makes it faster, and worse
            _ => continue,
        };
        let a = &r["attachment"];
        let p = Piece { name, location: text(a, "location"), hash: text(a, "hash"), size: a["size"].as_u64().unwrap_or(0), unpacked: r["decompressedSize"].as_u64().unwrap_or(0) };
        let version: Version = text(r, "version").split('.').map(|n| n.parse().unwrap_or(0)).collect();
        let (from, to) = (text(r, "sourceLanguage"), text(r, "targetLanguage"));
        if p.location.is_empty() || !p.location.ends_with(".zst") || from.is_empty() || to.is_empty() {
            continue;
        }
        match all.iter_mut().find(|w| w.0 == version && w.1.from == from && w.1.to == to) {
            Some(w) => w.1.pieces.push(p),
            None => all.push((version, Way { from, to, pieces: vec![p] })),
        }
    }
    all.retain(|w| {
        let has = |n: &str| w.1.pieces.iter().filter(|p| p.name == n).count() == 1;
        has("model") && (has("vocab") || has("source") && has("target"))
    });
    all.sort_by(|a, b| (&a.1.from, &a.1.to, &b.0).cmp(&(&b.1.from, &b.1.to, &a.0)));
    let mut all: Vec<Way> = all.into_iter().map(|w| w.1).collect();
    all.dedup_by(|a, b| a.from == b.from && a.to == b.to);
    all
}

/// The folder with everything, shared by the apps.
#[derive(Clone, Debug)]
pub struct Shelf {
    dir: PathBuf,
}

/// The pieces of a way that are on the disk.
pub(crate) struct Files {
    pub model: Vec<u8>,
    pub source: Vec<u8>,
    pub target: Option<Vec<u8>>,
}

impl Default for Shelf {
    fn default() -> Self {
        let full = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let data = full("XDG_DATA_HOME").or_else(|| Some(full("HOME")?.join(".local/share"))).unwrap_or_else(std::env::temp_dir);
        Shelf::new(data.join("splash-translate"))
    }
}

fn safe(code: &str) -> bool {
    !code.is_empty() && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Shelf {
    pub fn new(dir: PathBuf) -> Shelf {
        Shelf { dir }
    }

    fn way(&self, from: &str, to: &str) -> PathBuf {
        self.dir.join("languages").join(format!("{from}_{to}"))
    }

    fn list(&self) -> Vec<Way> {
        let read = std::fs::read(self.dir.join("list.json")).ok();
        read.and_then(|b| serde_json::from_slice(&b).ok()).map(|v| ways(&v)).unwrap_or_default()
    }

    /// Asks which languages there are. At most once a week, but for `now`.
    pub fn refresh(&self, now: bool) -> Result<(), String> {
        let file = self.dir.join("list.json");
        let young = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() < 7 * 86400);
        if young && !now {
            return Ok(());
        }
        let b = fetch(LIST, None, 50 << 20, &mut |_| (), &AtomicBool::new(false))?;
        let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        if ways(&v).is_empty() {
            return Err("the list of languages is empty".into());
        }
        put(&file, &b)
    }

    /// The languages that can be downloaded or are here, next to English.
    pub fn languages(&self) -> Vec<&'static str> {
        let list = self.list();
        let here = self.here();
        crate::langs::LANGUAGES.iter().map(|l| l.0).filter(|c| *c == "en" || here.contains(c) || list.iter().any(|w| w.from == *c || w.to == *c)).collect()
    }

    fn has_way(&self, from: &str, to: &str) -> bool {
        self.way(from, to).join("model").exists()
    }

    /// The languages that are here, in any direction. English comes with all.
    pub fn here(&self) -> Vec<&'static str> {
        crate::langs::LANGUAGES.iter().map(|l| l.0).filter(|c| self.has_way(c, "en") || self.has_way("en", c)).collect()
    }

    /// Whether this can be translated at all, now or after a download.
    pub fn can(&self, from: &str, to: &str) -> bool {
        let list = self.list();
        steps(from, to).iter().all(|(a, b)| self.has_way(a, b) || list.iter().any(|w| w.from == *a && w.to == *b))
    }

    /// What is missing to translate from one to the other.
    pub fn missing(&self, from: &str, to: &str) -> Vec<Part> {
        steps(from, to).into_iter().filter(|(a, b)| !self.has_way(a, b)).map(|(a, b)| Part::Way(a.into(), b.into())).collect()
    }

    /// What is missing to read this language in pictures.
    pub fn missing_to_read(&self, code: &str) -> Vec<Part> {
        let l = crate::langs::letters(code);
        [Part::Finder, Part::Reader(l)].into_iter().filter(|p| reading(p).is_some_and(|f| !self.reader(f).exists())).collect()
    }

    fn reader(&self, f: File) -> PathBuf {
        self.dir.join("reading").join(f.0.rsplit('/').next().unwrap())
    }

    pub(crate) fn readers(&self, l: Letters) -> Option<(PathBuf, PathBuf)> {
        Some((self.reader(FINDER), self.reader(l.file()?)))
    }

    pub(crate) fn files(&self, from: &str, to: &str) -> Result<Files, String> {
        let d = self.way(from, to);
        let read = |n: &str| std::fs::read(d.join(n)).ok();
        let model = read("model").ok_or_else(|| format!("{} to {} is not downloaded", crate::langs::name(from), crate::langs::name(to)))?;
        let (source, target) = match read("vocab") {
            Some(v) => (v, None),
            None => (read("source").ok_or("a part of the language is missing")?, Some(read("target").ok_or("a part of the language is missing")?)),
        };
        Ok(Files { model, source, target })
    }

    /// Bytes to download.
    pub fn size(&self, parts: &[Part]) -> u64 {
        let list = self.list();
        parts.iter().map(|p| self.pieces(p, &list).map_or(0, |a| a.iter().map(|p| p.size).sum())).sum()
    }

    fn pieces(&self, p: &Part, list: &[Way]) -> Option<Vec<Piece>> {
        match p {
            Part::Way(a, b) => list.iter().find(|w| w.from == *a && w.to == *b).map(|w| w.pieces.clone()),
            _ => reading(p).map(|(location, hash, size)| vec![Piece { name: "", location: location.into(), hash: hash.into(), size, unpacked: 0 }]),
        }
    }

    /// Downloads; says how much is done, from 0 to 1.
    pub fn get(&self, parts: &[Part], told: &mut dyn FnMut(f64), stop: &AtomicBool) -> Result<(), String> {
        if parts.iter().any(|p| matches!(p, Part::Way(..))) {
            let list = self.list();
            if parts.iter().any(|p| self.pieces(p, &list).is_none()) {
                self.refresh(true)?;
            }
        }
        let list = self.list();
        let all = self.size(parts).max(1);
        let mut done = 0;
        for p in parts {
            let pieces = self.pieces(p, &list).ok_or("this language cannot be downloaded")?;
            if let Part::Way(a, b) = p {
                if !safe(a) || !safe(b) {
                    return Err("a strange language".into());
                }
                // all of it, or nothing
                let (dir, new) = (self.way(a, b), self.dir.join("languages").join(format!(".{a}_{b}.{}", std::process::id())));
                let _ = std::fs::remove_dir_all(&new);
                let r = pieces.iter().try_for_each(|x| {
                    let data = fetch(&format!("{FILES}{}", x.location), Some(&x.hash), x.size, &mut |n| told((done + n) as f64 / all as f64), stop)?;
                    done += x.size;
                    put(&new.join(x.name), &unpack(&data, x.unpacked)?)
                });
                let r = r.and_then(|_| {
                    let _ = std::fs::remove_dir_all(&dir);
                    std::fs::rename(&new, &dir).map_err(|e| e.to_string())
                });
                if r.is_err() {
                    let _ = std::fs::remove_dir_all(&new);
                    return r;
                }
            } else {
                let x = &pieces[0];
                let file = self.dir.join("reading").join(x.location.rsplit('/').next().unwrap());
                let urls = [format!("{}{}", READERS[0], x.location.rsplit('/').next().unwrap()), format!("{}{}", READERS[1], x.location)];
                let mut last = Err(String::new());
                for u in urls {
                    last = fetch(&u, Some(&x.hash), x.size, &mut |n| told((done + n) as f64 / all as f64), stop);
                    if last.is_ok() || stop.load(Ordering::Relaxed) {
                        break;
                    }
                }
                put(&file, &last?)?;
                done += x.size;
            }
        }
        Ok(())
    }

    /// Takes a language away, in both directions.
    pub fn remove(&self, code: &str) {
        if safe(code) && code != "en" {
            for d in [self.way(code, "en"), self.way("en", code)] {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }

    /// Bytes on the disk of a language.
    pub fn taken(&self, code: &str) -> u64 {
        let all = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum::<u64>();
        all(self.way(code, "en")) + all(self.way("en", code))
    }
}

/// Every model has English on one side.
pub(crate) fn steps<'a>(from: &'a str, to: &'a str) -> Vec<(&'a str, &'a str)> {
    match (from, to) {
        _ if from == to => vec![],
        (_, "en") | ("en", _) => vec![(from, to)],
        _ => vec![(from, "en"), ("en", to)],
    }
}

fn reading(p: &Part) -> Option<File> {
    match p {
        Part::Finder => Some(FINDER),
        Part::Reader(l) => l.file(),
        Part::Way(..) => None,
    }
}

/// In one step: it is there whole, or not.
fn put(file: &Path, data: &[u8]) -> Result<(), String> {
    let new = file.with_extension(format!("new{}", std::process::id()));
    let go = || {
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(&new, data)?;
        std::fs::rename(&new, file)
    };
    go().map_err(|e: std::io::Error| {
        let _ = std::fs::remove_file(&new);
        format!("it could not be saved: {e}")
    })
}

fn unpack(data: &[u8], size: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(size.min(1 << 28) as usize);
    let d = ruzstd::decoding::StreamingDecoder::new(data).map_err(|e| e.to_string())?;
    d.take(size + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 == size { Ok(out) } else { Err("the download is damaged".into()) }
}

/// A file from the web, with curl as in the other apps.
fn fetch(url: &str, hash: Option<&str>, most: u64, told: &mut dyn FnMut(u64), stop: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut c = Command::new("curl")
        .args(["-q", "-fsSL", "--proto", "=https", "--connect-timeout", "20", "--speed-limit", "1", "--speed-time", "30", "-A", "splash-translate", "--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    let (mut out, mut data, mut b) = (c.stdout.take().unwrap(), Vec::new(), vec![0; 1 << 16]);
    let end = loop {
        if stop.load(Ordering::Relaxed) {
            break Err("stopped".to_string());
        }
        match out.read(&mut b) {
            Ok(0) => break Ok(()),
            Ok(n) => data.extend_from_slice(&b[..n]),
            Err(e) => break Err(e.to_string()),
        }
        if data.len() as u64 > most {
            break Err("the download is larger than it should be".into());
        }
        told(data.len() as u64);
    };
    if let Err(e) = end {
        let _ = c.kill();
        let _ = c.wait();
        return Err(e);
    }
    let mut why = String::new();
    let _ = c.stderr.take().unwrap().read_to_string(&mut why);
    if !c.wait().map_err(|e| e.to_string())?.success() {
        return Err(why.trim().rsplit(") ").next().unwrap_or("the download failed").to_string());
    }
    if let Some(h) = hash {
        let is: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        if is != h {
            return Err("the download is damaged".into());
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(kind: &str, from: &str, to: &str, version: &str) -> Value {
        json!({"fileType": kind, "sourceLanguage": from, "targetLanguage": to, "version": version, "decompressedSize": 20, "filter_expression": "",
            "attachment": {"location": format!("x/{kind}-{version}.zst"), "hash": "00", "size": 10}})
    }

    #[test]
    fn the_newest_that_is_whole() {
        let mut test = record("model", "nl", "en", "9.0");
        test["filter_expression"] = json!("env.channel == 'nightly'");
        let list = json!({"data": [
            record("model", "nl", "en", "3.0"), record("vocab", "nl", "en", "3.0"), record("lex", "nl", "en", "3.0"),
            record("model", "nl", "en", "3.10"), record("vocab", "nl", "en", "3.10"),
            record("model", "nl", "en", "4.0"), test,
            record("model", "en", "ja", "3.0"), record("srcvocab", "en", "ja", "3.0"), record("trgvocab", "en", "ja", "3.0"),
            record("model", "en", "fr", "3.0"), record("srcvocab", "en", "fr", "3.0"),
        ]});
        let w = ways(&list);
        assert_eq!(w.iter().map(|w| (w.from.as_str(), w.to.as_str(), w.pieces.len())).collect::<Vec<_>>(), [("en", "ja", 3), ("nl", "en", 2)]);
        assert_eq!(w[1].pieces[0].location, "x/model-3.10.zst");

        let dir = std::env::temp_dir().join(format!("splash-shelf-{}", std::process::id()));
        let s = Shelf::new(dir.clone());
        assert!(s.languages() == ["en"] && !s.can("nl", "ja") && s.can("en", "en"));
        put(&dir.join("list.json"), list.to_string().as_bytes()).unwrap();
        assert_eq!(s.languages(), ["en", "ja", "nl"]);
        assert!(s.can("nl", "ja") && !s.can("ja", "nl"));
        let parts = s.missing("nl", "ja");
        assert_eq!((parts.len(), s.size(&parts)), (2, 50));
        assert!(s.here().is_empty() && s.files("nl", "en").is_err());
        put(&s.way("nl", "en").join("model"), b"12345").unwrap();
        put(&s.way("nl", "en").join("vocab"), b"1").unwrap();
        assert_eq!((s.here(), s.taken("nl"), s.missing("nl", "ja").len()), (vec!["nl"], 6, 1));
        assert!(s.files("nl", "en").is_ok_and(|f| f.model == b"12345" && f.target.is_none()));
        s.remove("../..");
        s.remove("nl");
        assert!(s.here().is_empty());
        assert_eq!(s.missing_to_read("nl"), [Part::Finder, Part::Reader(Letters::Common)]);
        assert_eq!(s.missing_to_read("he"), [Part::Finder]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_downloads() {
        assert!(unpack(b"not zstd", 8).is_err());
        assert!(fetch("https://127.0.0.1:1/x", None, 10, &mut |_| (), &AtomicBool::new(false)).is_err());
        assert!(fetch("file:///etc/hostname", None, 1000, &mut |_| (), &AtomicBool::new(false)).is_err());
        assert_eq!(fetch("https://127.0.0.1:1/x", None, 10, &mut |_| (), &AtomicBool::new(true)), Err("stopped".into()));
    }
}
