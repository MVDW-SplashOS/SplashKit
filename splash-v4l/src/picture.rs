//! Pictures as cameras give them, to RGB and JPEG.

use crate::v4l::{Mode, Pixels};

#[derive(Clone, Debug, PartialEq)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub data: Vec<u8>,
}

/// None for a damaged picture: they happen with USB.
pub fn decode(m: &Mode, stride: usize, b: &[u8]) -> Option<Rgb> {
    let (w, h) = (m.width as usize, m.height as usize);
    match m.pixels {
        Pixels::Mjpeg => unpack(b),
        Pixels::Yuyv => {
            if b.len() < stride * h || stride < w * 2 {
                return None;
            }
            let mut data = Vec::with_capacity(w * h * 3);
            for row in b.chunks_exact(stride).take(h) {
                for p in row[..w * 2].chunks_exact(4) {
                    let c = chroma(p[1], p[3]);
                    data.extend(rgb(p[0], c));
                    data.extend(rgb(p[2], c));
                }
            }
            Some(Rgb { width: w / 2 * 2, height: h, stride: w / 2 * 6, data })
        }
        Pixels::Nv12 => {
            if b.len() < stride * h / 2 * 3 || stride < w {
                return None;
            }
            let (luma, colour) = b.split_at(stride * h);
            let mut data = Vec::with_capacity(w * h * 3);
            for y in 0..h {
                let (l, c) = (&luma[y * stride..][..w], &colour[(y / 2).min(h / 2 - 1) * stride..][..w]);
                for (l, c) in l.chunks_exact(2).zip(c.chunks_exact(2)) {
                    let c = chroma(c[0], c[1]);
                    data.extend(rgb(l[0], c));
                    data.extend(rgb(l[1], c));
                }
            }
            Some(Rgb { width: w / 2 * 2, height: h, stride: w / 2 * 6, data })
        }
    }
}

/// BT.601, 16 to 235: what webcams give. In 1/256.
fn chroma(u: u8, v: u8) -> [i32; 3] {
    let (u, v) = (u as i32 - 128, v as i32 - 128);
    [409 * v + 128, -100 * u - 208 * v + 128, 516 * u + 128]
}

fn rgb(y: u8, c: [i32; 3]) -> [u8; 3] {
    let y = 298 * (y as i32 - 16);
    c.map(|c| ((y + c) >> 8).clamp(0, 255) as u8)
}

pub fn unpack(b: &[u8]) -> Option<Rgb> {
    let p = image::load_from_memory_with_format(&whole_jpeg(b), image::ImageFormat::Jpeg).ok()?.into_rgb8();
    let (width, height) = (p.width() as usize, p.height() as usize);
    Some(Rgb { width, height, stride: width * 3, data: p.into_raw() })
}

pub fn jpeg(p: &Rgb, quality: u8) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, quality);
    let (w, h) = (p.width as u32, p.height as u32);
    if p.stride == p.width * 3 {
        e.encode(&p.data, w, h, image::ExtendedColorType::Rgb8).ok()?;
    } else {
        let tight: Vec<u8> = p.data.chunks(p.stride).take(p.height).flat_map(|r| &r[..p.width * 3]).copied().collect();
        e.encode(&tight, w, h, image::ExtendedColorType::Rgb8).ok()?;
    }
    Some(file)
}

/// A small one of a file, at most this wide and high.
pub fn small(path: &std::path::Path, most: u32) -> Option<Rgb> {
    let p = unpack(&std::fs::read(path).ok()?)?;
    let p = image::RgbImage::from_raw(p.width as u32, p.height as u32, p.data)?;
    let p = image::DynamicImage::from(p).thumbnail(most, most).into_rgb8();
    let (width, height) = (p.width() as usize, p.height() as usize);
    Some(Rgb { width, height, stride: width * 3, data: p.into_raw() })
}

/// The frames of many cameras leave the Huffman tables out, as everybody
/// knows the standard ones. Files need them.
pub fn whole_jpeg(b: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let mut at = 2;
    while at + 4 <= b.len() && b[at] == 0xff {
        match b[at + 1] {
            0xc4 => return b.into(), // has tables
            0xda => return [&b[..at], &tables(), &b[at..]].concat().into(),
            _ => at += 2 + u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize,
        }
    }
    b.into()
}

/// The tables of the JPEG standard, K.3 to K.6.
fn tables() -> Vec<u8> {
    const DC: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    const DC_LUMA: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
    const DC_CHROMA: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
    const AC_LUMA: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
    const AC_CHROMA: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
    // the short codes; the long ones follow in order
    const LUMA: &str = "01020300041105122131410613516107227114328191a1082342b1c11552d1f02433627282090a161718191a25262728292a3435363738393a434445464748494a535455565758595a636465666768696a737475767778797a838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae1e2e3e4e5e6e7e8e9eaf1f2f3f4f5f6f7f8f9fa";
    const CHROMA: &str = "0001020311040521310612415107617113223281081442 91a1b1c109233352f0156272d10a162434e125f11718191a262728292a35363738393a434445464748494a535455565758595a636465666768696a737475767778797a82838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae2e3e4e5e6e7e8e9eaf2f3f4f5f6f7f8f9fa";
    let hex = |s: &str| -> Vec<u8> {
        let s: Vec<u32> = s.chars().filter_map(|c| c.to_digit(16)).collect();
        s.chunks_exact(2).map(|p| (p[0] * 16 + p[1]) as u8).collect()
    };
    let mut body = Vec::new();
    for (id, counts, values) in [(0x00, DC_LUMA, DC.to_vec()), (0x10, AC_LUMA, hex(LUMA)), (0x01, DC_CHROMA, DC.to_vec()), (0x11, AC_CHROMA, hex(CHROMA))] {
        body.push(id);
        body.extend(counts);
        body.extend(values);
    }
    let mut t = vec![0xff, 0xc4];
    t.extend((body.len() as u16 + 2).to_be_bytes());
    t.extend(body);
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(pixels: Pixels, width: u32, height: u32) -> Mode {
        Mode { pixels, width, height, fps: 30.0 }
    }

    #[test]
    fn colours() {
        // white, black; red with padding after the row
        let d = decode(&mode(Pixels::Yuyv, 2, 2), 6, &[235, 128, 16, 128, 9, 9, 81, 90, 81, 240, 9, 9]).unwrap();
        assert_eq!((d.width, d.height, d.stride), (2, 2, 6));
        assert_eq!(d.data[..6], [255, 255, 255, 0, 0, 0]);
        assert!(d.data[6] > 250 && d.data[7] < 5 && d.data[8] < 5, "{:?}", d.data);
        let d = decode(&mode(Pixels::Nv12, 2, 2), 4, &[235, 16, 0, 0, 235, 16, 0, 0, 128, 128, 0, 0]).unwrap();
        assert_eq!(d.data, [255, 255, 255, 0, 0, 0, 255, 255, 255, 0, 0, 0]);
        // too short
        assert_eq!(decode(&mode(Pixels::Yuyv, 2, 2), 4, &[0; 7]), None);
        assert_eq!(decode(&mode(Pixels::Mjpeg, 2, 2), 0, b"\xff\xd8garbage"), None);
    }

    #[test]
    fn jpeg_without_tables() {
        let p = Rgb { width: 64, height: 48, stride: 192, data: (0..64 * 48).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 5) as u8, 90]).collect() };
        let file = jpeg(&p, 95).unwrap();
        assert_eq!(whole_jpeg(&file), file);
        // take the tables out, as cameras do
        let (mut bare, mut at) = (file[..2].to_vec(), 2);
        loop {
            let len = 2 + u16::from_be_bytes([file[at + 2], file[at + 3]]) as usize;
            if file[at + 1] == 0xda {
                break;
            }
            if file[at + 1] != 0xc4 {
                bare.extend(&file[at..at + len]);
            }
            at += len;
        }
        bare.extend(&file[at..]);
        assert!(bare.len() + 400 < file.len());
        let (a, b) = (unpack(&file).unwrap(), unpack(&bare).unwrap());
        assert_eq!(a, b);
        assert!(a.data.iter().zip(&p.data).all(|(a, b)| a.abs_diff(*b) < 24));
        // and what is put in is what libjpeg itself writes, when it does not
        // make its own
        assert_eq!(tables().len(), 2 + 2 + 4 * 17 + 12 * 2 + 162 * 2);
    }
}
