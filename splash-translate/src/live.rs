//! Keeps the text over a moving picture still: what is read differs a little
//! every time, and now and then something is missed.

use crate::ocr::{Place, Point};
use crate::Found;

#[derive(Default)]
pub struct Steady {
    shown: Vec<(Found, bool)>,
}

fn apart(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn covers(a: &Place, p: Point) -> bool {
    apart(a.middle(), p) < (a.width() + a.height()) / 2.0
}

/// How many letters differ, of all of them.
fn differs(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (corner + (x != y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            corner = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

impl Steady {
    /// What to show now that this was found.
    pub fn next(&mut self, new: Vec<Found>) -> Vec<Found> {
        let mut old = std::mem::take(&mut self.shown);
        let mut now: Vec<(Found, bool)> = Vec::new();
        for mut f in new {
            let (p, h) = (f.block.place, f.block.place.height() / f.block.lines.max(1) as f32);
            let same = |o: &(Found, bool)| apart(o.0.block.place.middle(), p.middle()) < h * 1.5 && differs(&o.0.block.text, &f.block.text) < 0.25;
            if let Some(i) = old.iter().position(same) {
                let (o, _) = old.swap_remove(i);
                // hardly moved: it did not
                let still = o.block.place.0.iter().zip(&p.0).all(|(a, b)| apart(*a, *b) < h * 0.2);
                f = Found { block: crate::ocr::Block { place: if still { o.block.place } else { p }, ..o.block }, text: o.text };
            }
            now.push((f, false));
        }
        // missed once is not gone, unless everything is
        if !now.is_empty() {
            old.retain(|o| !o.1 && !now.iter().any(|n| covers(&n.0.block.place, o.0.block.place.middle()) || covers(&o.0.block.place, n.0.block.place.middle())));
            now.extend(old.into_iter().map(|o| (o.0, true)));
        }
        self.shown = now;
        self.shown.iter().map(|s| s.0.clone()).collect()
    }

    pub fn clear(&mut self) {
        self.shown.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::Block;

    fn found(x: f32, y: f32, from: &str, to: &str) -> Found {
        Found { block: Block { place: Place([(x, y), (x + 100., y), (x + 100., y + 20.), (x, y + 20.)]), text: from.into(), lines: 1, paper: [255; 3], ink: [0; 3] }, text: to.into() }
    }

    #[test]
    fn stays_the_same() {
        let mut s = Steady::default();
        s.next(vec![found(10., 10., "Pas op voor de hond", "Beware of the dog"), found(10., 200., "Uitgang", "Exit")]);
        // read a bit wrong, shaken a bit, and the other one is missed
        let n = s.next(vec![found(12., 11., "Pas op voor de hend", "Beware of the hand")]);
        assert_eq!(n, [found(10., 10., "Pas op voor de hond", "Beware of the dog"), found(10., 200., "Uitgang", "Exit")]);
        // moved, and missed twice
        let n = s.next(vec![found(25., 20., "Pas op voor de hond", "x")]);
        assert_eq!(n, [found(25., 20., "Pas op voor de hond", "Beware of the dog")]);
        // something else at the same place
        let n = s.next(vec![found(25., 20., "Verboden toegang", "No access")]);
        assert_eq!(n, [found(25., 20., "Verboden toegang", "No access")]);
        assert!(s.next(vec![]).is_empty());
    }

    #[test]
    fn differences() {
        assert_eq!((differs("", ""), differs("abc", "abc"), differs("abcd", "abce"), differs("a", "")), (0.0, 0.0, 0.25, 1.0));
    }
}
