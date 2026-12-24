//! SentencePiece vocabularies: text to the numbers a model knows, and back.
//! Only what the models of Firefox use: unigram pieces.

use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Normal,
    Unknown,
    Control,
    Mine,
    Byte(u8),
}

pub struct Vocabulary {
    pieces: Vec<(String, f32, Kind)>,
    ids: HashMap<String, u32>,
    bytes: Option<Box<[u32; 256]>>,
    longest: usize,
    lowest: f32,
    pub end: u32,
    pub unknown: u32,
}

const SPACE: char = '\u{2581}';

/// The fields of a protocol buffer: number, value or bytes.
struct Fields<'a>(&'a [u8]);

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..10 {
        let (x, rest) = b.split_first()?;
        *b = rest;
        v |= ((x & 0x7f) as u64) << (7 * i);
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Value<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let key = varint(&mut self.0)?;
        let mut take = |n: usize| {
            let (a, b) = self.0.split_at_checked(n)?;
            self.0 = b;
            Some(a)
        };
        let v = match key & 7 {
            0 => Value::Number(varint(&mut self.0)?),
            1 => Value::Bytes(take(8)?),
            5 => Value::Number(u32::from_le_bytes(take(4)?.try_into().ok()?) as u64),
            2 => {
                let n = varint(&mut self.0)?;
                let (a, b) = self.0.split_at_checked(n as usize)?;
                self.0 = b;
                Value::Bytes(a)
            }
            _ => return None,
        };
        Some((key >> 3, v))
    }
}

impl Vocabulary {
    pub fn read(data: &[u8]) -> Result<Vocabulary, String> {
        let mut pieces = Vec::new();
        for (n, v) in Fields(data) {
            let (1, Value::Bytes(b)) = (n, v) else { continue };
            let (mut text, mut score, mut kind) = (String::new(), 0.0, Kind::Normal);
            for f in Fields(b) {
                match f {
                    (1, Value::Bytes(b)) => text = String::from_utf8_lossy(b).into_owned(),
                    (2, Value::Number(n)) => score = f32::from_bits(n as u32),
                    (3, Value::Number(2)) => kind = Kind::Unknown,
                    (3, Value::Number(3)) => kind = Kind::Control,
                    (3, Value::Number(4)) => kind = Kind::Mine,
                    (3, Value::Number(6)) => kind = Kind::Byte(0),
                    _ => {}
                }
            }
            if kind == Kind::Byte(0) {
                kind = Kind::Byte(u8::from_str_radix(text.trim_start_matches("<0x").trim_end_matches('>'), 16).map_err(|_| "a strange byte in the vocabulary")?);
            }
            pieces.push((text, score, kind));
        }
        let find = |t: &str| pieces.iter().position(|p| p.0 == t).map(|i| i as u32);
        let end = find("</s>").ok_or("not a vocabulary")?;
        let unknown = pieces.iter().position(|p| p.2 == Kind::Unknown).ok_or("not a vocabulary")? as u32;
        let ids: HashMap<_, _> = pieces.iter().enumerate().filter(|(_, p)| matches!(p.2, Kind::Normal | Kind::Mine)).map(|(i, p)| (p.0.clone(), i as u32)).collect();
        let mut bytes = Box::new([unknown; 256]);
        let mut any = 0;
        for (i, p) in pieces.iter().enumerate() {
            if let Kind::Byte(b) = p.2 {
                bytes[b as usize] = i as u32;
                any += 1;
            }
        }
        Ok(Vocabulary {
            longest: ids.keys().map(|k| k.chars().count()).max().unwrap_or(1),
            lowest: pieces.iter().filter(|p| p.2 == Kind::Normal).map(|p| p.1).fold(0.0, f32::min),
            bytes: (any == 256).then_some(bytes),
            pieces,
            ids,
            end,
            unknown,
        })
    }

    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The best way to cut a text into pieces, without the end mark.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut clean = String::new();
        for w in text.nfkc().collect::<String>().split(|c: char| c.is_whitespace() || c.is_control() || c == '\u{200b}' || c == '\u{feff}').filter(|w| !w.is_empty()) {
            clean.push(SPACE);
            clean.push_str(w);
        }
        let at: Vec<usize> = clean.char_indices().map(|c| c.0).chain([clean.len()]).collect();
        let n = at.len() - 1;
        // the best score up to a place, and the piece that ends there
        let mut best = vec![(f32::NEG_INFINITY, 0usize, self.unknown); n + 1];
        best[0].0 = 0.0;
        for i in 0..n {
            let mut single = false;
            for j in i + 1..=(i + self.longest).min(n) {
                let Some(&id) = self.ids.get(&clean[at[i]..at[j]]) else { continue };
                let p = &self.pieces[id as usize];
                // one that was added by hand always wins
                let s = best[i].0 + if p.2 == Kind::Mine { (j - i) as f32 * 0.1 } else { p.1 };
                single |= j == i + 1;
                if s > best[j].0 {
                    best[j] = (s, i, id);
                }
            }
            let s = best[i].0 + self.lowest - 10.0;
            if !single && s > best[i + 1].0 {
                best[i + 1] = (s, i, self.unknown);
            }
        }
        let (mut ids, mut j) = (Vec::new(), n);
        while j > 0 {
            let (_, i, id) = best[j];
            match &self.bytes {
                Some(bytes) if id == self.unknown => ids.extend(clean[at[i]..at[j]].bytes().rev().map(|b| bytes[b as usize])),
                // several unknown ones after each other are one
                _ if id == self.unknown && ids.last() == Some(&id) => {}
                _ => ids.push(id),
            }
            j = i;
        }
        ids.reverse();
        ids
    }

    pub fn decode(&self, ids: &[u32]) -> String {
        let mut out: Vec<u8> = Vec::new();
        for id in ids {
            match self.pieces.get(*id as usize) {
                Some((t, _, Kind::Normal | Kind::Mine)) => out.extend(t.as_bytes()),
                Some((_, _, Kind::Byte(b))) => out.push(*b),
                _ => {}
            }
        }
        String::from_utf8_lossy(&out).replace(SPACE, " ").trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(text: &str, score: f32, kind: u8) -> Vec<u8> {
        let mut b = vec![10, text.len() as u8];
        b.extend(text.as_bytes());
        b.push(0x15);
        b.extend(score.to_le_bytes());
        b.extend([0x18, kind]);
        let mut all = vec![10, b.len() as u8];
        all.extend(b);
        all
    }

    #[test]
    fn there_and_back() {
        let all = [("<unk>", 0.0, 2), ("</s>", 0.0, 3), ("▁", -4.0, 1), ("▁hel", -3.0, 1), ("lo", -3.0, 1), ("▁hello", -5.0, 1), ("w", -6.0, 1), ("or", -5.0, 1), ("ld", -5.0, 1)];
        let v = Vocabulary::read(&all.iter().flat_map(|(t, s, k)| piece(t, *s, *k)).collect::<Vec<_>>()).unwrap();
        assert_eq!((v.len(), v.end, v.unknown), (9, 1, 0));
        // -5 is better than -3 and -3
        assert_eq!(v.encode("  hello\n world "), [5, 2, 6, 7, 8]);
        assert_eq!(v.decode(&[5, 2, 6, 7, 8, 1]), "hello world");
        // wide letters are the same letters
        assert_eq!(v.encode("ｈｅｌｌｏ"), [5]);
        assert_eq!(v.encode("hello ??"), [5, 2, 0]);
        assert!(v.encode("").is_empty());
        assert!(Vocabulary::read(b"nonsense").is_err() && Vocabulary::read(&[]).is_err());
    }
}
