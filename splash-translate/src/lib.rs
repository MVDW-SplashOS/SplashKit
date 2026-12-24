//! Translating text, and reading it from pictures, on the computer itself:
//! nothing of it goes over the network. Only the languages are downloaded,
//! once. No GTK in here, and everything waits until it is done: call it from a
//! thread of its own.

pub mod langs;
pub mod live;
pub mod marian;
pub mod models;
pub mod ocr;
pub mod spm;

use marian::Model;
use models::{Letters, Shelf};
use ocr::{Block, Picture, Reader};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

type Way = (String, String);

/// Keeps the models it used last, and what it translated: in a live picture
/// the same text comes again and again.
pub struct Translator {
    pub shelf: Shelf,
    models: Mutex<Vec<(Way, Arc<Model>)>>,
    reader: Mutex<Option<(Letters, Arc<Reader>)>>,
    known: Mutex<HashMap<(String, String, String), String>>,
}

/// A text in a picture, and what it means.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub block: Block,
    pub text: String,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for Translator {
    fn default() -> Self {
        Translator::new(Shelf::default())
    }
}

impl Translator {
    pub fn new(shelf: Shelf) -> Translator {
        Translator { shelf, models: Default::default(), reader: Default::default(), known: Default::default() }
    }

    fn model(&self, from: &str, to: &str) -> Result<Arc<Model>, String> {
        let mut all = lock(&self.models);
        let way = (from.to_string(), to.to_string());
        if let Some(i) = all.iter().position(|m| m.0 == way) {
            let m = all.remove(i);
            all.push(m.clone());
            return Ok(m.1);
        }
        let f = self.shelf.files(from, to)?;
        let m = Arc::new(Model::new(&f.model, &f.source, f.target.as_deref())?);
        // there and back, both through English
        if all.len() >= 4 {
            all.remove(0);
        }
        all.push((way, m.clone()));
        Ok(m)
    }

    /// Languages that were taken away or replaced are not used any more.
    pub fn forget(&self) {
        lock(&self.models).clear();
        lock(&self.known).clear();
        *lock(&self.reader) = None;
    }

    /// Lines stay lines.
    pub fn translate(&self, from: &str, to: &str, text: &str) -> Result<String, String> {
        if from == to {
            return Ok(text.into());
        }
        let models = models::steps(from, to).into_iter().map(|(a, b)| self.model(a, b)).collect::<Result<Vec<_>, _>>()?;
        let lines: Vec<Vec<&str>> = text.split('\n').map(sentences).collect();
        let done: Vec<Vec<String>> = lines.par_iter().map(|l| l.par_iter().map(|s| one(&models, s)).collect()).collect();
        let close = ["ja", "zh-Hans", "zh-Hant", "th"].contains(&to);
        Ok(done.into_iter().map(|l| l.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(if close { "" } else { " " })).collect::<Vec<_>>().join("\n"))
    }

    fn reader(&self, letters: Letters) -> Result<Arc<Reader>, String> {
        let mut r = lock(&self.reader);
        if let Some((_, r)) = r.as_ref().filter(|r| r.0 == letters) {
            return Ok(r.clone());
        }
        let (find, read) = self.shelf.readers(letters).ok_or("Text in this language cannot be read from pictures yet")?;
        let new = Arc::new(Reader::open(&find, &read)?);
        *r = Some((letters, new.clone()));
        Ok(new)
    }

    /// The text in a picture. `most`: how closely it looks, in points on the
    /// longest side; 960 is good for a camera.
    pub fn read(&self, letters: Letters, p: &Picture, most: usize) -> Result<Vec<Block>, String> {
        self.reader(letters)?.look(p, most)
    }

    /// What a text is written in. A short one is most likely in a language that
    /// is here.
    pub fn detect(&self, text: &str) -> Option<&'static str> {
        let mut here = self.shelf.here();
        let short = text.chars().filter(|c| c.is_alphabetic()).count() < 25;
        if short && !here.is_empty() {
            here.push("en");
            if let Some(l) = langs::guess(text, &here) {
                return Some(l);
            }
        }
        langs::guess(text, &[])
    }

    /// The same when it is not known what it is written in: that is one of the
    /// languages that are here. `last` is what it was in the picture before.
    pub fn see_any(&self, last: Option<&'static str>, to: &str, p: &Picture, most: usize) -> Result<(Option<&'static str>, Vec<Found>), String> {
        let blocks = self.read(last.map_or(Letters::Common, langs::letters), p, most)?;
        let all: String = blocks.iter().map(|b| b.text.to_lowercase() + "\n").collect();
        let mut here = self.shelf.here();
        here.extend(["en"].into_iter().filter(|_| to != "en"));
        if !here.contains(&to) {
            here.extend(langs::LANGUAGES.iter().map(|l| l.0).filter(|l| *l == to));
        }
        let letters = all.chars().filter(|c| c.is_alphabetic()).count();
        // a few letters say nothing
        let from = match last {
            Some(l) if letters < 25 => Some(l),
            _ if letters < 3 => None,
            _ => langs::guess(&all, &here).or(last),
        };
        match from {
            Some(f) if f != to => Ok((from, self.explain(f, to, blocks)?)),
            _ => Ok((from, Vec::new())),
        }
    }

    /// The text in a picture, translated. What is already in the language of
    /// the user, or says nothing, is left out.
    pub fn see(&self, from: &str, to: &str, p: &Picture, most: usize) -> Result<Vec<Found>, String> {
        self.explain(from, to, self.read(langs::letters(from), p, most)?)
    }

    fn explain(&self, from: &str, to: &str, blocks: Vec<Block>) -> Result<Vec<Found>, String> {
        // first the languages, so that it fails when they are not there
        models::steps(from, to).into_iter().try_for_each(|(a, b)| self.model(a, b).map(drop))?;
        let all: Vec<Result<Found, String>> = blocks.into_par_iter().map(|block| {
            let key = (from.to_string(), to.to_string(), block.text.clone());
            let old = lock(&self.known).get(&key).cloned();
            let text = match old {
                Some(t) => t,
                None => {
                    let t = self.translate(from, to, &block.text)?;
                    let mut known = lock(&self.known);
                    if known.len() > 2000 {
                        known.clear();
                    }
                    known.insert(key, t.clone());
                    t
                }
            };
            Ok(Found { block, text })
        }).collect();
        let all = all.into_iter().collect::<Result<Vec<_>, _>>()?;
        Ok(all.into_iter().filter(|f| !f.text.is_empty() && plain(&f.text) != plain(&f.block.text)).collect())
    }
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn one(models: &[Arc<Model>], text: &str) -> String {
    // a number, a price, an address: not something to translate
    if !text.chars().any(char::is_alphabetic) || !text.contains(' ') && (text.contains("://") || text.contains('@') || text.starts_with("www.")) {
        return text.trim().into();
    }
    // the models know capitals less well
    let loud = text.chars().filter(|c| c.is_alphabetic()).count() > 1 && !text.chars().any(char::is_lowercase) && text.chars().any(char::is_uppercase);
    let mut now = if loud { first_up(&text.to_lowercase()) } else { text.to_string() };
    for m in models {
        now = m.translate(&now);
    }
    if loud { now.to_uppercase() } else { now }
}

fn first_up(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The models learned from single sentences.
fn sentences(line: &str) -> Vec<&str> {
    let (mut all, mut start) = (Vec::new(), 0);
    let mut it = line.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let end = i + c.len_utf8();
        let next = it.peek().map(|n| n.1);
        let over = match c {
            '。' | '！' | '？' | '।' | '؟' | '۔' => !matches!(next, Some('」' | '』' | '）' | '。' | '！' | '？')),
            '.' | '!' | '?' | '…' if next.is_some_and(char::is_whitespace) => {
                // "Dr. Smith", "e.g. this", "J. Bach", "3. floor"
                let word = line[start..i].rsplit(char::is_whitespace).next().unwrap_or("");
                let after = line[end..].trim_start().chars().next();
                let short = c == '.' && (word.chars().count() < 2 || word.contains('.') || word.chars().all(|c| c.is_ascii_digit()) || SHORT.contains(&word.to_lowercase().as_str()));
                !short && !after.is_some_and(char::is_lowercase)
            }
            _ => false,
        };
        // nobody writes sentences this long: cut at a space
        if over || end - start > 700 && (c == ' ' || dense(c)) {
            all.push(line[start..end].trim());
            start = end;
        }
    }
    all.push(line[start..].trim());
    all.retain(|s| !s.is_empty());
    all
}

fn dense(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30ff | 0x3400..=0x9fff | 0x0e00..=0x0e7f)
}

const SHORT: &[&str] = &["dr", "mr", "mrs", "ms", "prof", "st", "nr", "no", "tel", "str", "ca", "bzw", "vs", "dhr", "mevr", "sr", "sra", "jr", "min", "max", "art", "abs", "bijv", "incl", "excl", "resp", "mme"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_into_sentences() {
        assert_eq!(sentences("Hello there. How are you? Fine!"), ["Hello there.", "How are you?", "Fine!"]);
        assert_eq!(sentences("Dr. Smith pays 3.50 at 10. floor, e.g. today. Bye"), ["Dr. Smith pays 3.50 at 10. floor, e.g. today.", "Bye"]);
        assert_eq!(sentences("工事中です。入れません！"), ["工事中です。", "入れません！"]);
        assert!(sentences("   ").is_empty());
        let long = "word ".repeat(400);
        assert!(sentences(&long).len() >= 2 && sentences(&long).iter().all(|s| s.len() <= 710));
        assert!(sentences(&"漢".repeat(900)).len() > 2);
    }

    #[test]
    fn without_languages() {
        let t = Translator::new(Shelf::new("/nonexistent".into()));
        assert_eq!(t.translate("nl", "nl", "hoi").unwrap(), "hoi");
        assert_eq!(t.translate("nl", "en", "hoi").unwrap_err(), "Dutch to English is not downloaded");
        let p = Picture { width: 32, height: 32, stride: 96, data: &[0; 3072] };
        assert!(t.see("nl", "en", &p, 960).is_err());
        assert!(t.see("he", "en", &p, 960).unwrap_err().contains("cannot be read"));
        assert_eq!(one(&[], "€ 12,50"), "€ 12,50");
        assert_eq!(one(&[], "EXIT"), "EXIT");
        assert_eq!(first_up("élan"), "Élan");
    }
}
