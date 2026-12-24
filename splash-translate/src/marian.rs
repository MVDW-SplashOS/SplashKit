//! The translation models of Firefox (Marian, "intgemm8" files): a transformer
//! that reads, and a simple recurrent network that writes. The weights are
//! small whole numbers in the file; here most of them are ordinary numbers, so
//! that it computes the same on every processor.

use crate::spm::Vocabulary;
use std::collections::HashMap;

/// Rows of numbers.
#[derive(Clone, Debug, Default)]
struct Mat {
    rows: usize,
    cols: usize,
    v: Vec<f32>,
}

impl Mat {
    fn new(rows: usize, cols: usize) -> Mat {
        Mat { rows, cols, v: vec![0.0; rows * cols] }
    }

    fn row(&self, i: usize) -> &[f32] {
        &self.v[i * self.cols..][..self.cols]
    }
}

/// c = a · b, of parts of larger ones: offset, step to the next row, to the next column.
#[allow(clippy::too_many_arguments)]
fn multiply(m: usize, k: usize, n: usize, scale: f32, a: (&[f32], usize, usize), b: (&[f32], usize, usize), c: &mut [f32], (rc, cc): (usize, usize)) {
    if m == 0 || k == 0 || n == 0 {
        return;
    }
    let last = |r: usize, rs: usize, c: usize, cs: usize| (r - 1) * rs + (c - 1) * cs;
    assert!(last(m, a.1, k, a.2) < a.0.len() && last(k, b.1, n, b.2) < b.0.len() && last(m, rc, n, cc) < c.len());
    // SAFETY: the last element of each is inside, checked above
    unsafe { matrixmultiply::sgemm(m, k, n, scale, a.0.as_ptr(), a.1 as isize, a.2 as isize, b.0.as_ptr(), b.1 as isize, b.2 as isize, 0.0, c.as_mut_ptr(), rc as isize, cc as isize) }
}

struct Affine {
    w: Mat,
    b: Option<Vec<f32>>,
}

impl Affine {
    fn go(&self, x: &Mat) -> Mat {
        let mut y = Mat::new(x.rows, self.w.cols);
        multiply(x.rows, x.cols, y.cols, 1.0, (&x.v, x.cols, 1), (&self.w.v, self.w.cols, 1), &mut y.v, (self.w.cols, 1));
        if let Some(b) = &self.b {
            y.v.chunks_exact_mut(b.len()).for_each(|r| r.iter_mut().zip(b).for_each(|(y, b)| *y += b));
        }
        y
    }
}

struct Norm {
    scale: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    /// Of the sum of two.
    fn go(&self, mut x: Mat, plus: &Mat) -> Mat {
        x.v.iter_mut().zip(&plus.v).for_each(|(a, b)| *a += b);
        for r in x.v.chunks_exact_mut(x.cols) {
            let n = r.len() as f32;
            let mean = r.iter().sum::<f32>() / n;
            let deviation = (r.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n + 1e-9).sqrt();
            for ((v, s), b) in r.iter_mut().zip(&self.scale).zip(&self.bias) {
                *v = (*v - mean) / deviation * s + b;
            }
        }
        x
    }
}

struct Attention {
    q: Affine,
    k: Affine,
    v: Affine,
    o: Affine,
    norm: Norm,
}

impl Attention {
    /// What x finds in the keys and values.
    fn go(&self, x: &Mat, k: &Mat, v: &Mat, heads: usize) -> Mat {
        let q = self.q.go(x);
        let (dim, part) = (q.cols, q.cols / heads);
        let mut out = Mat::new(q.rows, dim);
        let mut found = Mat::new(q.rows, k.rows);
        for h in 0..heads {
            let o = h * part;
            multiply(q.rows, part, k.rows, 1.0 / (part as f32).sqrt(), (&q.v[o..], dim, 1), (&k.v[o..], 1, dim), &mut found.v, (k.rows, 1));
            found.v.chunks_exact_mut(k.rows).for_each(softmax);
            multiply(q.rows, k.rows, part, 1.0, (&found.v, k.rows, 1), (&v.v[o..], dim, 1), &mut out.v[o..], (dim, 1));
        }
        self.norm.go(self.o.go(&out), x)
    }
}

fn softmax(r: &mut [f32]) {
    let top = r.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in r.iter_mut() {
        *v = (*v - top).exp();
        sum += *v;
    }
    r.iter_mut().for_each(|v| *v /= sum);
}

struct Forward {
    one: Affine,
    two: Affine,
    norm: Norm,
}

impl Forward {
    fn go(&self, x: &Mat) -> Mat {
        let mut y = self.one.go(x);
        y.v.iter_mut().for_each(|v| *v = v.max(0.0));
        self.norm.go(self.two.go(&y), x)
    }
}

struct Writer {
    keep: Affine,
    take: Affine,
    norm: Norm,
    context: Attention,
    forward: Forward,
}

/// The words, as they are in the file: they are most of it.
struct Words {
    dim: usize,
    q: Vec<i8>,
    unit: f32,
}

impl Words {
    fn put(&self, id: u32, to: &mut [f32]) {
        let q = &self.q[id as usize * self.dim..][..self.dim];
        to.iter_mut().zip(q).for_each(|(t, q)| *t = *q as f32 * self.unit);
    }

    /// How well each word fits. These are the most sums of all, so they are
    /// done in whole numbers, as the words are.
    fn fit(&self, x: &[f32], bias: &[f32], to: &mut [f32]) {
        let top = x.iter().fold(1e-9f32, |a, b| a.max(b.abs()));
        let k = 8000.0 / top;
        let x: Vec<i16> = x.iter().map(|v| (v * k).round() as i16).collect();
        let unit = self.unit / k;
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: this processor has it
            return unsafe { fit_wide(&x, &self.q, unit, bias, to) };
        }
        fit(&x, &self.q, unit, bias, to);
    }
}

#[inline(always)]
fn fit(x: &[i16], q: &[i8], unit: f32, bias: &[f32], to: &mut [f32]) {
    for ((t, q), b) in to.iter_mut().zip(q.chunks_exact(x.len())).zip(bias) {
        // at most 8000 · 128 · a few hundred: it fits
        *t = x.iter().zip(q).map(|(x, q)| *x as i32 * *q as i32).sum::<i32>() as f32 * unit + b;
    }
}

/// The same, for processors that do sixteen at once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn fit_wide(x: &[i16], q: &[i8], unit: f32, bias: &[f32], to: &mut [f32]) {
    fit(x, q, unit, bias, to)
}

pub struct Model {
    words: Words,
    bias: Vec<f32>,
    heads: usize,
    readers: Vec<(Attention, Forward)>,
    writers: Vec<Writer>,
    source: Vocabulary,
    /// when it is another one
    target: Option<Vocabulary>,
}

enum Item<'a> {
    Whole(&'a [u8], Vec<usize>),
    Real(&'a [u8], Vec<usize>),
}

/// The parts of a Marian file by name, and its settings.
fn items(b: &[u8]) -> Option<(HashMap<String, Item<'_>>, String)> {
    let mut at = 0usize;
    let mut take = |n: usize| {
        let s = b.get(at..at.checked_add(n)?)?;
        at += n;
        Some(s)
    };
    let number = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap()) as usize;
    if number(take(8)?) != 1 {
        return None;
    }
    let n = number(take(8)?);
    let heads: Vec<[usize; 4]> = take(n.checked_mul(32)?)?.chunks_exact(32).map(|h| [0, 8, 16, 24].map(|i| number(&h[i..i + 8]))).collect();
    let mut names = Vec::new();
    for h in &heads {
        names.push(String::from_utf8_lossy(take(h[0])?).trim_end_matches('\0').to_string());
    }
    let mut shapes = Vec::new();
    for h in &heads {
        shapes.push(take(h[2].checked_mul(4)?)?.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()).max(0) as usize).collect::<Vec<_>>());
    }
    let gap = number(take(8)?);
    take(gap)?;
    let (mut all, mut settings) = (HashMap::new(), String::new());
    for ((h, name), shape) in heads.iter().zip(names).zip(shapes) {
        let data = take(h[3])?;
        match h[1] {
            0x4101 => drop(all.insert(name, Item::Whole(data, shape))),
            0x404 => drop(all.insert(name, Item::Real(data, shape))),
            0x101 if name.starts_with("special:") => settings = String::from_utf8_lossy(data).trim_end_matches('\0').to_string(),
            _ => return None,
        }
    }
    Some((all, settings))
}

impl Model {
    pub fn new(model: &[u8], source: &[u8], target: Option<&[u8]>) -> Result<Model, String> {
        let (all, settings) = items(model).ok_or("this is not a translation model")?;
        let set = |k: &str| settings.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).map(|v| v.trim().to_string()).unwrap_or_default();
        if set("type") != "transformer" || set("dec-cell") != "ssru" || set("transformer-postprocess") != "dan" || !set("transformer-preprocess").trim_matches('"').is_empty() {
            return Err("a translation model of another kind".into());
        }
        let real = |name: &str| match all.get(name) {
            Some(Item::Real(d, s)) => d.get(..s.iter().product::<usize>() * 4).map(|d| d.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>()).ok_or("short"),
            _ => Err("missing"),
        }
        .map_err(|e| format!("{name} is {e} in the model"));
        let whole = |name: &str| match all.get(name) {
            Some(Item::Whole(d, s)) if s.len() == 2 && d.len() >= s[0] * s[1] + 4 => {
                let (q, rest) = d.split_at(s[0] * s[1]);
                Ok((s[0], s[1], q, 1.0 / f32::from_le_bytes(rest[..4].try_into().unwrap())))
            }
            _ => Err(format!("{name} is missing in the model")),
        };
        // column after column in the file, but for the words
        let mat = |name: &str| whole(name).map(|(rows, cols, q, unit)| Mat { rows, cols, v: (0..rows * cols).map(|i| q[i % cols * rows + i / cols] as i8 as f32 * unit).collect() });
        let affine = |w: String, b: String| {
            let (w, b) = (mat(&w)?, real(&b)?);
            if b.len() == w.cols { Ok(Affine { w, b: Some(b) }) } else { Err("a wrong size in the model".to_string()) }
        };
        let (count, dim, q, unit) = whole("Wemb")?;
        let norm = |p: String| {
            let n = Norm { scale: real(&format!("{p}_ln_scale"))?, bias: real(&format!("{p}_ln_bias"))? };
            if n.scale.len() == dim && n.bias.len() == dim { Ok(n) } else { Err("a wrong size in the model".to_string()) }
        };
        let square = |a: Affine| if a.w.rows == dim && a.w.cols == dim { Ok(a) } else { Err("a wrong size in the model".to_string()) };
        let attention = |p: String| {
            let one = |x: &str| square(affine(format!("{p}_W{x}"), format!("{p}_b{x}"))?);
            Ok::<_, String>(Attention { q: one("q")?, k: one("k")?, v: one("v")?, o: one("o")?, norm: norm(format!("{p}_Wo"))? })
        };
        let forward = |p: String| {
            let f = Forward { one: affine(format!("{p}_ffn_W1"), format!("{p}_ffn_b1"))?, two: affine(format!("{p}_ffn_W2"), format!("{p}_ffn_b2"))?, norm: norm(format!("{p}_ffn_ffn"))? };
            if f.one.w.rows == dim && f.two.w.cols == dim && f.one.w.cols == f.two.w.rows { Ok(f) } else { Err("a wrong size in the model".to_string()) }
        };
        let many = |k: &str| set(k).parse::<usize>().ok().filter(|n| (1..100).contains(n)).ok_or("a translation model of another kind");
        let mut readers = Vec::new();
        for i in 1..=many("enc-depth")? {
            readers.push((attention(format!("encoder_l{i}_self"))?, forward(format!("encoder_l{i}"))?));
        }
        let mut writers = Vec::new();
        for i in 1..=many("dec-depth")? {
            let p = format!("decoder_l{i}");
            writers.push(Writer {
                keep: square(affine(format!("{p}_rnn_Wf"), format!("{p}_rnn_bf"))?)?,
                take: square(Affine { w: mat(&format!("{p}_rnn_W"))?, b: None })?,
                norm: norm(format!("{p}_rnn_ffn"))?,
                context: attention(format!("{p}_context"))?,
                forward: forward(p)?,
            });
        }
        let heads = many("transformer-heads")?;
        let bias = real("decoder_ff_logit_out_b")?;
        let (source, target) = (Vocabulary::read(source)?, target.map(Vocabulary::read).transpose()?);
        if dim % heads != 0 || !(4..=2048).contains(&dim) || bias.len() != count || source.len() > count || target.as_ref().is_some_and(|t| t.len() > count) {
            return Err("the model and its vocabulary do not belong together".into());
        }
        Ok(Model { words: Words { dim, q: q.iter().map(|q| *q as i8).collect(), unit }, bias, heads, readers, writers, source, target })
    }

    fn target(&self) -> &Vocabulary {
        self.target.as_ref().unwrap_or(&self.source)
    }

    /// Words get their size, and where they are in the sentence.
    fn place(&self, r: &mut [f32], at: usize) {
        let (half, size) = (r.len() / 2, (r.len() as f32).sqrt());
        r.iter_mut().for_each(|v| *v *= size);
        let step = 10000f32.ln() / (half as f32 - 1.0);
        for i in 0..half {
            let a = at as f32 * (-(i as f32) * step).exp();
            r[i] += a.sin();
            r[half + i] += a.cos();
        }
    }

    /// One sentence. Longer than some hundred words is cut before this.
    pub fn translate(&self, text: &str) -> String {
        let mut ids = self.source.encode(text);
        if ids.is_empty() {
            return String::new();
        }
        ids.truncate(MOST);
        ids.push(self.source.end);
        let dim = self.words.dim;
        let mut x = Mat::new(ids.len(), dim);
        for (i, (r, id)) in x.v.chunks_exact_mut(dim).zip(&ids).enumerate() {
            self.words.put(*id, r);
            self.place(r, i);
        }
        for (a, f) in &self.readers {
            let (k, v) = (a.k.go(&x), a.v.go(&x));
            x = f.go(&a.go(&x, &k, &v, self.heads));
        }
        let known: Vec<(Mat, Mat)> = self.writers.iter().map(|w| (w.context.k.go(&x), w.context.v.go(&x))).collect();

        let mut states = vec![vec![0.0f32; dim]; self.writers.len()];
        let mut out: Vec<u32> = Vec::new();
        let mut scores = vec![0.0; self.target().len()];
        for step in 0..ids.len() * 3 + 8 {
            let mut x = Mat::new(1, dim);
            if let Some(last) = out.last() {
                self.words.put(*last, &mut x.v);
            }
            self.place(&mut x.v, step);
            for ((w, state), (k, v)) in self.writers.iter().zip(&mut states).zip(&known) {
                let (keep, take) = (w.keep.go(&x), w.take.go(&x));
                for ((s, k), t) in state.iter_mut().zip(&keep.v).zip(&take.v) {
                    let k = 1.0 / (1.0 + (-k).exp());
                    *s = k * *s + (1.0 - k) * t;
                }
                let y = Mat { rows: 1, cols: dim, v: state.iter().map(|s| s.max(0.0)).collect() };
                let y = w.norm.go(y, &x);
                x = w.forward.go(&w.context.go(&y, k, v, self.heads));
            }
            self.words.fit(x.row(0), &self.bias, &mut scores);
            scores[self.target().unknown as usize] = f32::NEG_INFINITY;
            let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|b| b.0 as u32);
            match best {
                Some(id) if id != self.target().end => out.push(id),
                _ => break,
            }
            if stuck(&out) {
                break;
            }
        }
        self.target().decode(&out)
    }
}

/// How many pieces of words go in at once.
const MOST: usize = 200;

/// The same few words again and again: what models do with noise.
fn stuck(out: &[u32]) -> bool {
    (1..=4).any(|n| {
        let many = 6.max(12 / n);
        out.len() >= n * many && out[out.len() - n * many..].windows(n + 1).all(|w| w[0] == w[n])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonsense_is_refused() {
        for b in [&b""[..], b"hello", &[1, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255], &[1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]] {
            assert!(Model::new(b, b"", None).is_err());
        }
    }

    #[test]
    fn going_round_in_circles() {
        assert!(!stuck(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]));
        assert!(!stuck(&[7, 7, 7]));
        assert!(stuck(&[7; 12]));
        assert!(stuck(&[9, 1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3]));
    }

    #[test]
    fn products() {
        let a = Affine { w: Mat { rows: 2, cols: 3, v: vec![1., 2., 3., 4., 5., 6.] }, b: Some(vec![1., 0., 0.]) };
        assert_eq!(a.go(&Mat { rows: 1, cols: 2, v: vec![1., 10.] }).v, [42., 52., 63.]);
        let w = Words { dim: 4, q: vec![1, 2, 3, 4, -128, 127, 0, 5], unit: 0.5 };
        let mut to = [0.0; 2];
        w.fit(&[1.0, -2.0, 0.5, 4.0], &[0.0, 10.0], &mut to);
        // (1 - 4 + 1.5 + 16) / 2, and (-128 - 254 + 20) / 2 + 10
        assert!((to[0] - 7.25).abs() < 0.01 && (to[1] + 171.0).abs() < 0.01, "{to:?}");
        let mut r = [0.0, 0.0];
        softmax(&mut r);
        assert_eq!(r, [0.5, 0.5]);
    }
}
