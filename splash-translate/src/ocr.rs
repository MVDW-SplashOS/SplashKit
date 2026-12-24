//! Reading text from pictures with the models of PaddleOCR: one finds the
//! lines, one reads them. Lines that belong together become one block.

use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::path::Path;

/// Three bytes for each point: red, green, blue.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub data: &'a [u8],
}

pub type Point = (f32, f32);

/// A place in a picture that may be at an angle: from the top left with the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place(pub [Point; 4]);

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub place: Place,
    pub text: String,
    /// 0 to 1
    pub sure: f32,
}

/// Lines that are read as one text.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub place: Place,
    pub text: String,
    pub lines: usize,
    /// what is behind the letters, and the letters
    pub paper: [u8; 3],
    pub ink: [u8; 3],
}

fn less(a: Point, b: Point) -> Point {
    (a.0 - b.0, a.1 - b.1)
}

fn length(a: Point) -> f32 {
    a.0.hypot(a.1)
}

fn along(a: Point, b: Point, t: f32) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

impl Place {
    pub fn width(&self) -> f32 {
        length(less(self.0[1], self.0[0]))
    }

    pub fn height(&self) -> f32 {
        length(less(self.0[3], self.0[0]))
    }

    /// In radians, with the clock.
    pub fn angle(&self) -> f32 {
        let d = less(self.0[1], self.0[0]);
        d.1.atan2(d.0)
    }

    pub fn middle(&self) -> Point {
        along(self.0[0], self.0[2], 0.5)
    }

    /// Whether a point is in it.
    pub fn has(&self, p: Point) -> bool {
        let (o, a) = (less(p, self.middle()), self.angle());
        let (s, c) = a.sin_cos();
        (o.0 * c + o.1 * s).abs() <= self.width() / 2.0 && (o.1 * c - o.0 * s).abs() <= self.height() / 2.0
    }

    fn times(&self, x: f32, y: f32) -> Place {
        Place(self.0.map(|p| (p.0 * x, p.1 * y)))
    }

    /// The smallest around all of these, at this angle.
    fn around(points: impl Iterator<Item = Point> + Clone, angle: f32) -> Place {
        let (s, c) = angle.sin_cos();
        let turned = points.map(|p| (p.0 * c + p.1 * s, p.1 * c - p.0 * s));
        let (mut a, mut b) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for p in turned {
            a = (a.0.min(p.0), a.1.min(p.1));
            b = (b.0.max(p.0), b.1.max(p.1));
        }
        Place([(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1)].map(|p| (p.0 * c - p.1 * s, p.0 * s + p.1 * c)))
    }
}

pub struct Reader {
    find: Model,
    read: Model,
    letters: Vec<String>,
}

/// The lines are read at this height.
const HIGH: usize = 48;

impl Reader {
    pub fn open(find: &Path, read: &Path) -> Result<Reader, String> {
        let load = |p: &Path| std::fs::read(p).map_err(|e| e.to_string()).and_then(|d| Model::load(d).map_err(|e| e.to_string())).map_err(|e| format!("{}: {e}", p.display()));
        let (find, read) = (load(find)?, load(read)?);
        let letters: Vec<String> = read.metadata().get("character").ok_or("this model does not say which letters it knows")?.lines().map(String::from).collect();
        Ok(Reader { find, read, letters })
    }

    /// The text in a picture, looked at with at most this many points on its
    /// longest side.
    pub fn look(&self, p: &Picture, most: usize) -> Result<Vec<Block>, String> {
        if p.width < 16 || p.height < 16 || p.stride < p.width * 3 || p.data.len() < p.stride * (p.height - 1) + p.width * 3 {
            return Ok(Vec::new());
        }
        let places = self.places(p, most)?;
        let mut lines = self.lines(p, &places)?;
        lines.retain(|l| l.sure > 0.6 && l.text.chars().any(char::is_alphanumeric));
        Ok(blocks(p, lines))
    }

    fn places(&self, p: &Picture, most: usize) -> Result<Vec<Place>, String> {
        let k = (most as f32 / p.width.max(p.height) as f32).min(1.0);
        let to = |n: usize| ((n as f32 * k / 32.0).round() as usize).max(1) * 32;
        let (w, h) = (to(p.width), to(p.height));
        let (sx, sy) = (p.width as f32 / w as f32, p.height as f32 / h as f32);
        let mut x = NdTensor::<f32, 4>::zeros([1, 3, h, w]);
        let d = x.data_mut().unwrap();
        for y in 0..h {
            for i in 0..w {
                let c = mean(p, i, y, sx, sy);
                for (n, (m, s)) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)].into_iter().enumerate() {
                    // the models want blue first
                    d[(n * h + y) * w + i] = (c[2 - n] / 255.0 - m) / s;
                }
            }
        }
        let out = self.find.run_one(x.view().into(), None).map_err(|e| e.to_string())?;
        let out: NdTensor<f32, 4> = out.try_into().map_err(|_| "a strange answer of the model")?;
        let (oh, ow) = (out.size(2), out.size(3));
        let map = out.to_vec();
        let (fx, fy) = (p.width as f32 / ow as f32, p.height as f32 / oh as f32);
        Ok(spots(&map, ow, oh).into_iter().map(|q| q.times(fx, fy)).collect())
    }

    fn lines(&self, p: &Picture, places: &[Place]) -> Result<Vec<Line>, String> {
        use rayon::prelude::*;
        places.par_iter().map(|q| self.line(p, q)).collect()
    }

    fn line(&self, p: &Picture, place: &Place) -> Result<Line, String> {
        let w = ((HIGH as f32 * place.width() / place.height().max(1.0)).ceil() as usize).clamp(HIGH, 3200);
        // some room at the end, as in what it learned from
        let full = w.max(HIGH * 320 / 48).div_ceil(8) * 8;
        let mut x = NdTensor::<f32, 4>::zeros([1, 3, HIGH, full]);
        let d = x.data_mut().unwrap();
        let q = &place.0;
        for y in 0..HIGH {
            let t = (y as f32 + 0.5) / HIGH as f32;
            let (a, b) = (along(q[0], q[3], t), along(q[1], q[2], t));
            for i in 0..w {
                let c = point(p, along(a, b, (i as f32 + 0.5) / w as f32));
                for n in 0..3 {
                    d[(n * HIGH + y) * full + i] = c[2 - n] / 127.5 - 1.0;
                }
            }
        }
        let out = self.read.run_one(x.view().into(), None).map_err(|e| e.to_string())?;
        let out: NdTensor<f32, 3> = out.try_into().map_err(|_| "a strange answer of the model")?;
        let (text, sure) = self.spell(&out.to_vec(), out.size(2));
        Ok(Line { place: *place, text, sure })
    }

    /// Every step says one letter, or nothing (0); the same twice is once.
    fn spell(&self, all: &[f32], many: usize) -> (String, f32) {
        let (mut text, mut last, mut sum, mut n) = (String::new(), 0, 0.0, 0);
        for step in all.chunks_exact(many) {
            let (i, s) = step.iter().enumerate().fold((0, f32::MIN), |a, (i, s)| if *s > a.1 { (i, *s) } else { a });
            if i != 0 && i != last {
                // after the letters comes the space
                text.push_str(self.letters.get(i - 1).map_or(" ", |l| if l.is_empty() { " " } else { l }));
                sum += s;
                n += 1;
            }
            last = i;
        }
        (leftwards(text.trim()), if n > 0 { sum / n as f32 } else { 0.0 })
    }
}

/// Arabic is read the wrong way round, from left to right: turns it, but not
/// the numbers and Latin words in it.
fn leftwards(text: &str) -> String {
    let arabic = |c: char| matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfeff);
    if !text.contains(arabic) {
        return text.into();
    }
    let other = |c: char| !arabic(c) && c.is_alphanumeric();
    let all: Vec<char> = text.chars().rev().collect();
    let mut out: Vec<char> = Vec::with_capacity(all.len());
    let mut i = 0;
    while i < all.len() {
        // "12:30" and "Wi-Fi" are whole
        let mut j = i;
        while j < all.len() && (other(all[j]) || j > i && matches!(all[j], '.' | ',' | ':' | '-' | '/' | '@') && all.get(j + 1).is_some_and(|c| other(*c))) {
            j += 1;
        }
        if j > i {
            out.extend(all[i..j].iter().rev());
            i = j;
        } else {
            out.push(match all[i] { '(' => ')', ')' => '(', c => c });
            i += 1;
        }
    }
    out.into_iter().collect()
}

/// The colour of a point of a smaller picture.
fn mean(p: &Picture, x: usize, y: usize, sx: f32, sy: f32) -> [f32; 3] {
    let to = |i: usize, s: f32, n: usize| {
        let a = ((i as f32 * s) as usize).min(n - 1);
        (a, (((i + 1) as f32 * s) as usize).clamp(a + 1, n))
    };
    let ((xa, xb), (ya, yb)) = (to(x, sx, p.width), to(y, sy, p.height));
    let mut c = [0u32; 3];
    for y in ya..yb {
        for q in p.data[y * p.stride + xa * 3..y * p.stride + xb * 3].chunks_exact(3) {
            (0..3).for_each(|n| c[n] += q[n] as u32);
        }
    }
    let n = ((xb - xa) * (yb - ya)) as f32;
    c.map(|c| c as f32 / n)
}

/// The colour between four points.
fn point(p: &Picture, at: Point) -> [f32; 3] {
    let (x, y) = ((at.0 - 0.5).clamp(0.0, (p.width - 1) as f32), (at.1 - 0.5).clamp(0.0, (p.height - 1) as f32));
    let (a, b) = (x as usize, y as usize);
    let (fx, fy) = (x - a as f32, y - b as f32);
    let (a2, b2) = ((a + 1).min(p.width - 1), (b + 1).min(p.height - 1));
    [0, 1, 2].map(|n| {
        let c = |x: usize, y: usize| p.data[y * p.stride + x * 3 + n] as f32;
        (c(a, b) * (1.0 - fx) + c(a2, b) * fx) * (1.0 - fy) + (c(a, b2) * (1.0 - fx) + c(a2, b2) * fx) * fy
    })
}

/// Where the map says there is text. What it marks is thinner than the line.
fn spots(map: &[f32], w: usize, h: usize) -> Vec<Place> {
    let mut seen: Vec<bool> = map.iter().map(|v| *v <= 0.3).collect();
    let (mut found, mut todo) = (Vec::new(), Vec::new());
    for start in 0..map.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        todo.push(start);
        let (mut sum, mut n, mut edge) = (0.0, 0usize, Vec::new());
        while let Some(i) = todo.pop() {
            let (x, y) = (i % w, i / w);
            sum += map[i];
            n += 1;
            let mut around = 0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (a, b) = (x as i32 + dx, y as i32 + dy);
                    if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                        continue;
                    }
                    let j = b as usize * w + a as usize;
                    around += (map[j] > 0.3) as u32;
                    if !seen[j] {
                        seen[j] = true;
                        todo.push(j);
                    }
                }
            }
            if around < 9 {
                edge.extend([(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|p| (p.0 as f32, p.1 as f32)));
            }
        }
        if n < 12 || sum / (n as f32) < 0.5 {
            continue;
        }
        let q = smallest(&hull(edge));
        let (a, b) = (q.width(), q.height());
        if a.min(b) < 2.5 {
            continue;
        }
        // as much on every side
        let more = a * b * 1.6 / (2.0 * (a + b));
        found.push(wider(&q, more));
    }
    // from top to bottom
    found.sort_by(|a, b| a.middle().1.total_cmp(&b.middle().1));
    found
}

fn wider(q: &Place, by: f32) -> Place {
    let (s, c) = q.angle().sin_cos();
    let (x, y) = ((c * by, s * by), (-s * by, c * by));
    let p = q.0;
    Place([(p[0].0 - x.0 - y.0, p[0].1 - x.1 - y.1), (p[1].0 + x.0 - y.0, p[1].1 + x.1 - y.1), (p[2].0 + x.0 + y.0, p[2].1 + x.1 + y.1), (p[3].0 - x.0 + y.0, p[3].1 - x.1 + y.1)])
}

/// The outermost points.
fn hull(mut p: Vec<Point>) -> Vec<Point> {
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    p.dedup();
    let half = |it: &mut dyn Iterator<Item = Point>| {
        let mut out: Vec<Point> = Vec::new();
        for q in it {
            while out.len() > 1 {
                let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
                if (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(q);
        }
        out.pop();
        out
    };
    let mut all = half(&mut p.iter().copied());
    all.extend(half(&mut p.iter().rev().copied()));
    all
}

/// The smallest rectangle around it, the way the text goes: more across than
/// up and down, unless it is clearly tall.
fn smallest(hull: &[Point]) -> Place {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
    let mut best = (f32::MAX, Place::around(hull.iter().copied(), 0.0));
    for (i, a) in hull.iter().enumerate() {
        let d = less(hull[(i + 1) % hull.len()], *a);
        // the same rectangle four times: the one nearest to level
        let angle = (d.1.atan2(d.0) + FRAC_PI_4).rem_euclid(FRAC_PI_2) - FRAC_PI_4;
        let q = Place::around(hull.iter().copied(), angle);
        let size = q.width() * q.height();
        if size < best.0 * 0.999 {
            best = (size, q);
        }
    }
    let q = best.1;
    // a line that goes up or down is turned
    if q.height() > q.width() * 2.5 {
        let p = q.0;
        return if q.angle() < 0.0 { Place([p[1], p[2], p[3], p[0]]) } else { Place([p[3], p[0], p[1], p[2]]) };
    }
    q
}

/// Letters that need no space between two lines.
fn dense(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30ff | 0x3400..=0x9fff | 0xff00..=0xffef | 0x0e00..=0x0e7f)
}

/// Puts lines under each other together: as high, as far apart as lines are,
/// and beginning or centred at the same place.
fn blocks(p: &Picture, lines: Vec<Line>) -> Vec<Block> {
    let mut all: Vec<Vec<Line>> = Vec::new();
    for l in lines {
        let fits = |b: &&mut Vec<Line>| {
            let o = &b[b.len() - 1];
            let (a, h) = (o.place.angle(), o.place.height());
            let turn = l.place.angle() - a;
            if turn.sin().abs() > 0.12 || turn.cos() < 0.0 || !(0.72..1.4).contains(&(l.place.height() / h)) {
                return false;
            }
            // seen from the line above
            let (s, c) = a.sin_cos();
            let from = |q: Point| {
                let d = less(q, o.place.0[0]);
                (d.0 * c + d.1 * s, d.1 * c - d.0 * s)
            };
            let (start, stop, down) = (from(l.place.0[0]).0, from(l.place.0[1]).0, from(l.place.middle()).1 - h / 2.0);
            let wide = o.place.width();
            (0.5 * h..1.55 * h).contains(&down) && (start.abs() < h * 0.8 || ((start + stop) / 2.0 - wide / 2.0).abs() < h * 0.8)
        };
        match all.iter_mut().find(fits) {
            Some(b) => b.push(l),
            None => all.push(vec![l]),
        }
    }
    all.into_iter()
        .map(|b| {
            let mut text = String::new();
            for l in &b {
                let next = l.text.chars().next();
                if let (Some(a), Some(n)) = (text.chars().last(), next) {
                    // a word that was cut at the end of a line
                    if a == '-' && n.is_lowercase() && text.chars().rev().nth(1).is_some_and(char::is_alphabetic) {
                        text.pop();
                    } else if !(dense(a) && dense(n)) {
                        text.push(' ');
                    }
                }
                text.push_str(&l.text);
            }
            let place = if b.len() == 1 { b[0].place } else { Place::around(b.iter().flat_map(|l| l.place.0).collect::<Vec<_>>().into_iter(), b[0].place.angle()) };
            let (paper, ink) = colours(p, &b[0].place);
            Block { place, text, lines: b.len(), paper, ink }
        })
        .collect()
}

/// Of a line: most of it is paper, and the ink is what is furthest from it.
fn colours(p: &Picture, q: &Place) -> ([u8; 3], [u8; 3]) {
    let mut all = Vec::with_capacity(64 * 12);
    for y in 0..12 {
        let t = (y as f32 + 0.5) / 12.0;
        let (a, b) = (along(q.0[0], q.0[3], t), along(q.0[1], q.0[2], t));
        all.extend((0..64).map(|x| point(p, along(a, b, (x as f32 + 0.5) / 64.0))));
    }
    let light = |c: &[f32; 3]| c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
    all.sort_by(|a, b| light(a).total_cmp(&light(b)));
    let mean = |s: &[[f32; 3]]| [0, 1, 2].map(|n| s.iter().map(|c| c[n]).sum::<f32>() / s.len().max(1) as f32);
    let middle = (light(&all[all.len() / 50]) + light(&all[all.len() * 49 / 50])) / 2.0;
    let (dark, bright) = all.split_at(all.partition_point(|c| light(c) < middle));
    let tenth = all.len() / 10;
    let (paper, ink) = if bright.len() >= dark.len() { (mean(bright), mean(&all[..tenth])) } else { (mean(dark), mean(&all[all.len() - tenth..])) };
    // hardly to be told apart: black or white can always be read
    let ink = if (light(&paper) - light(&ink)).abs() < 70.0 { if light(&paper) > 128.0 { [0.0; 3] } else { [255.0; 3] } } else { ink };
    (paper.map(|v| v as u8), ink.map(|v| v as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.5
    }

    #[test]
    fn places_at_an_angle() {
        // a bar of 120 by 20 at 20 degrees
        let (w, h, angle) = (200, 160, 0.35f32);
        let (s, c) = angle.sin_cos();
        let map: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 + 0.5 - 100.0, (i / w) as f32 + 0.5 - 80.0);
                ((x * c + y * s).abs() < 60.0 && (y * c - x * s).abs() < 10.0) as u8 as f32 * 0.9
            })
            .collect();
        let all = spots(&map, w, h);
        assert_eq!(all.len(), 1);
        let (q, more) = (all[0], 120.0 * 20.0 * 1.6 / 280.0 * 2.0);
        assert!((q.angle() - angle).abs() < 0.03 && (q.width() - 120.0 - more).abs() < 5.0 && (q.height() - 20.0 - more).abs() < 5.0, "{q:?}");
        assert!(near(q.middle().0, 100.0) && near(q.middle().1, 80.0));
        assert!(spots(&vec![0.1; 100], 10, 10).is_empty());
        // faint, or a speck
        assert!(spots(&vec![0.4; 400], 20, 20).is_empty());
    }

    fn line(x: f32, y: f32, w: f32, h: f32, text: &str) -> Line {
        Line { place: Place([(x, y), (x + w, y), (x + w, y + h), (x, y + h)]), text: text.into(), sure: 1.0 }
    }

    #[test]
    fn lines_that_belong_together() {
        let data = vec![200u8; 300 * 300 * 3];
        let p = Picture { width: 300, height: 300, stride: 900, data: &data };
        let b = blocks(&p, vec![line(10., 10., 200., 30., "A TITLE"), line(10., 60., 180., 20., "the first line is hy-"), line(160., 60., 0.1, 20., "x"), line(11., 84., 150., 20., "phenated here"), line(10., 200., 100., 20., "elsewhere")]);
        assert_eq!(b.iter().map(|b| (b.text.as_str(), b.lines)).collect::<Vec<_>>(), [("A TITLE", 1), ("the first line is hyphenated here", 2), ("x", 1), ("elsewhere", 1)]);
        assert!(near(b[1].place.height(), 44.0) && near(b[1].place.width(), 180.0));
        // centred, and without spaces in Japanese
        let b = blocks(&p, vec![line(50., 10., 100., 20., "工事中"), line(80., 35., 40., 20., "です")]);
        assert_eq!(b[0].text, "工事中です");
        // on one colour the letters still show
        assert_eq!((b[0].paper, b[0].ink), ([200; 3], [0; 3]));
    }

    #[test]
    fn from_right_to_left() {
        assert_eq!(leftwards("12:30 abc"), "12:30 abc");
        assert_eq!(leftwards("12:30 ملس"), "سلم 12:30");
    }

    #[test]
    fn small_pictures_have_nothing() {
        let p = Picture { width: 4, height: 4, stride: 12, data: &[9; 48] };
        assert_eq!(point(&p, (2.0, 2.0)), [9.0; 3]);
        assert_eq!(mean(&p, 0, 0, 2.0, 2.0), [9.0; 3]);
    }

    #[test]
    fn a_point_in_a_place() {
        let p = Place::around([(0., 0.), (100., 0.), (100., 20.), (0., 20.)].into_iter(), 0.0);
        assert!(p.has((99., 19.)) && !p.has((99., 21.)) && !p.has((-1., 5.)));
        // a quarter turn: 20 wide on the screen, 100 high
        let p = Place([(20., 0.), (20., 100.), (0., 100.), (0., 0.)]);
        assert!(p.has((10., 90.)) && !p.has((30., 10.)));
    }
}
