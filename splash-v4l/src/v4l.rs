//! Video4Linux: finding cameras and getting pictures out of them. The kernel
//! interface directly; see videodev2.h.

use std::ffi::c_int;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const CAPTURE: u32 = 1; // V4L2_BUF_TYPE_VIDEO_CAPTURE
const MMAP: u32 = 1; // V4L2_MEMORY_MMAP
const BUFFERS: u32 = 4;

#[repr(C)]
struct Capability { driver: [u8; 16], card: [u8; 32], bus: [u8; 32], version: u32, all: u32, device: u32, reserved: [u32; 3] }
#[repr(C)]
struct FmtDesc { index: u32, kind: u32, flags: u32, description: [u8; 32], fourcc: u32, code: u32, reserved: [u32; 3] }
#[repr(C)]
struct FrameSize { index: u32, fourcc: u32, kind: u32, v: [u32; 6], reserved: [u32; 2] }
#[repr(C)]
struct FrameInterval { index: u32, fourcc: u32, width: u32, height: u32, kind: u32, v: [u32; 6], reserved: [u32; 2] }
/// v4l2_format with its pixels part; the union is 200 bytes, aligned to 8.
#[repr(C, align(8))]
struct Format { kind: u32, pad: u32, width: u32, height: u32, fourcc: u32, field: u32, stride: u32, size: u32, rest: [u32; 44] }
#[repr(C)]
struct Parm { kind: u32, capability: u32, mode: u32, num: u32, den: u32, rest: [u32; 46] }
#[repr(C)]
struct RequestBuffers { count: u32, kind: u32, memory: u32, capabilities: u32, flags: [u8; 4] }
#[repr(C)]
struct Buffer { index: u32, kind: u32, used: u32, flags: u32, field: u32, time: libc::timeval, timecode: [u32; 4], sequence: u32, memory: u32, offset: u64, length: u32, reserved: u32, request: u32 }

const fn iowr<T>(dir: u64, nr: u64) -> u64 {
    dir << 30 | (size_of::<T>() as u64) << 16 | (b'V' as u64) << 8 | nr
}
const READ: u64 = 2;
const WRITE: u64 = 1;

/// All of these structs are valid when they are zeroes.
fn zero<T>() -> T {
    unsafe { std::mem::zeroed() }
}

fn ioctl<T>(f: &File, dir: u64, nr: u64, arg: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: the number carries the size of T, and T is what it names
        if unsafe { libc::ioctl(f.as_raw_fd(), iowr::<T>(dir, nr) as _, arg as *mut T) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Mjpeg,
    Yuyv,
    Nv12,
}

impl Pixels {
    const fn fourcc(self) -> u32 {
        u32::from_le_bytes(*match self { Pixels::Mjpeg => b"MJPG", Pixels::Yuyv => b"YUYV", Pixels::Nv12 => b"NV12" })
    }
    fn from(f: u32) -> Option<Pixels> {
        // JPEG: what some old drivers call it
        if f == u32::from_le_bytes(*b"JPEG") { None } else { [Pixels::Mjpeg, Pixels::Yuyv, Pixels::Nv12].into_iter().find(|p| p.fourcc() == f) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub pixels: Pixels,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub path: PathBuf,
    pub name: String,
}

fn open(p: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(p)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(b)).trim().to_string()
}

/// The cameras there are. `Err`: there is something, but it is not for us.
pub fn cameras() -> Result<Vec<Camera>, io::Error> {
    // for trying things without one: a JPEG file that is all it sees
    if let Some(p) = std::env::var_os("SPLASH_CAMERA_PICTURE") {
        return Ok(vec![Camera { path: p.into(), name: "Picture".into() }]);
    }
    let mut nodes: Vec<(u32, PathBuf)> = std::fs::read_dir("/dev")?.flatten().filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("video")?.parse().ok()?, e.path()))).collect();
    nodes.sort();
    let (mut found, mut denied) = (Vec::new(), None);
    for (_, path) in nodes {
        let f = match open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                denied = Some(e);
                continue;
            }
            Err(_) => continue,
        };
        let mut c: Capability = zero();
        if ioctl(&f, READ, 0, &mut c).is_err() {
            continue;
        }
        // what this node does, where the driver says so
        let caps = if c.all & 1 << 31 != 0 { c.device } else { c.all };
        // takes pictures, and streams them
        if caps & 1 == 0 || caps & 1 << 26 == 0 || modes(&f).is_empty() {
            continue;
        }
        // "HD Webcam: HD Webcam"
        let name = text(&c.card);
        let name = match name.split_once(": ") {
            Some((a, b)) if a.starts_with(b) || b.starts_with(a) => a.to_string(),
            _ => name,
        };
        found.push(Camera { path, name });
    }
    match denied {
        Some(e) if found.is_empty() => Err(e),
        _ => Ok(found),
    }
}

fn modes(f: &File) -> Vec<Mode> {
    let mut all = Vec::new();
    for index in 0..64 {
        let mut d = FmtDesc { index, kind: CAPTURE, ..zero() };
        if ioctl(f, READ | WRITE, 2, &mut d).is_err() {
            break;
        }
        // flag 2: made by libv4l, not by the camera
        let Some(pixels) = Pixels::from(d.fourcc).filter(|_| d.flags & 2 == 0) else { continue };
        let mut sizes = Vec::new();
        for index in 0..100 {
            let mut s = FrameSize { index, fourcc: d.fourcc, ..zero() };
            if ioctl(f, READ | WRITE, 74, &mut s).is_err() {
                break;
            }
            if s.kind == 1 {
                sizes.push((s.v[0], s.v[1]));
            } else {
                // any size in steps: min, max, step of both
                let [w0, w1, _, h0, h1, _] = s.v;
                sizes.extend([(640, 480), (1280, 720), (1920, 1080)].into_iter().filter(|(w, h)| (w0..=w1).contains(w) && (h0..=h1).contains(h)));
                break;
            }
        }
        for (width, height) in sizes {
            let mut fps: f64 = 0.0;
            for index in 0..64 {
                let mut i = FrameInterval { index, fourcc: d.fourcc, width, height, ..zero() };
                if ioctl(f, READ | WRITE, 75, &mut i).is_err() {
                    break;
                }
                // the shortest interval; with steps that is the first one
                if i.v[0] > 0 {
                    fps = fps.max(i.v[1] as f64 / i.v[0] as f64);
                }
                if i.kind != 1 {
                    break;
                }
            }
            all.push(Mode { pixels, width, height, fps: if fps > 0.0 { fps } else { 30.0 } });
        }
    }
    all
}

/// The largest picture up to Full HD that still moves well. Of two the same,
/// the one that needs no unpacking.
pub fn choose(modes: &[Mode]) -> Option<Mode> {
    let score = |m: &Mode| {
        let area = m.width as u64 * m.height as u64;
        let fits = m.width <= 1920 && m.height <= 1200;
        (fits, m.fps >= 23.0, if fits { area } else { u64::MAX - area }, m.fps.min(30.0) as u32, m.pixels != Pixels::Mjpeg)
    };
    modes.iter().copied().max_by_key(score)
}

struct Map {
    at: *mut libc::c_void,
    len: usize,
}
impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: mapped in Capture::start, and nothing borrows it any more
        unsafe { libc::munmap(self.at, self.len) };
    }
}
// SAFETY: plain memory, used by one thread at a time
unsafe impl Send for Map {}

/// A camera that is running. It is off again when this is dropped.
pub struct Capture {
    maps: Vec<Map>,
    file: File,
    pub mode: Mode,
    pub stride: usize,
}

impl Capture {
    pub fn start(path: &Path) -> io::Result<Capture> {
        let file = open(path)?;
        let m = choose(&modes(&file)).ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "its pictures are of an unknown kind"))?;
        let mut f = Format { kind: CAPTURE, width: m.width, height: m.height, fourcc: m.pixels.fourcc(), field: 1, ..zero() };
        ioctl(&file, READ | WRITE, 5, &mut f)?;
        let pixels = Pixels::from(f.fourcc).ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "its pictures are of an unknown kind"))?;
        let mut p = Parm { kind: CAPTURE, num: 1000, den: (m.fps.min(30.0) * 1000.0) as u32, ..zero() };
        // a wish
        let _ = ioctl(&file, READ | WRITE, 22, &mut p);
        let mut r = RequestBuffers { count: BUFFERS, kind: CAPTURE, memory: MMAP, ..zero() };
        ioctl(&file, READ | WRITE, 8, &mut r)?;
        let mut c = Capture { maps: Vec::new(), file, mode: Mode { pixels, width: f.width, height: f.height, fps: m.fps.min(30.0) }, stride: f.stride as usize };
        for index in 0..r.count {
            let mut b = Buffer { index, kind: CAPTURE, memory: MMAP, ..zero() };
            ioctl(&c.file, READ | WRITE, 9, &mut b)?;
            // SAFETY: the length and the offset are from the driver
            let at = unsafe { libc::mmap(std::ptr::null_mut(), b.length as usize, libc::PROT_READ, libc::MAP_SHARED, c.file.as_raw_fd(), b.offset as libc::off_t) };
            if at == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            c.maps.push(Map { at, len: b.length as usize });
            ioctl(&c.file, READ | WRITE, 15, &mut b)?;
        }
        let mut kind = CAPTURE as c_int;
        ioctl(&c.file, WRITE, 18, &mut kind)?;
        Ok(c)
    }

    /// Wait up to `ms` for a picture and look at it. `Ok(None)`: none came, or
    /// a damaged one.
    pub fn next<T>(&mut self, ms: i32, look: impl FnOnce(&[u8]) -> T) -> io::Result<Option<T>> {
        let mut p = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd
        match unsafe { libc::poll(&mut p, 1, ms) } {
            0 => return Ok(None),
            n if n < 0 => {
                let e = io::Error::last_os_error();
                return if e.kind() == io::ErrorKind::Interrupted { Ok(None) } else { Err(e) };
            }
            _ => {}
        }
        let mut b = Buffer { kind: CAPTURE, memory: MMAP, ..zero() };
        match ioctl(&self.file, READ | WRITE, 17, &mut b) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && p.revents & (libc::POLLERR | libc::POLLHUP) == 0 => return Ok(None),
            r => r?,
        }
        let map = self.maps.get(b.index as usize).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
        // flag 0x40: V4L2_BUF_FLAG_ERROR
        let seen = (b.flags & 0x40 == 0 && b.used > 0).then(|| {
            // SAFETY: the buffer is ours until it is queued again below
            look(unsafe { std::slice::from_raw_parts(map.at as *const u8, map.len.min(b.used as usize)) })
        });
        let mut b = Buffer { index: b.index, kind: CAPTURE, memory: MMAP, ..zero() };
        ioctl(&self.file, READ | WRITE, 15, &mut b)?;
        Ok(seen)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let mut kind = CAPTURE as c_int;
        let _ = ioctl(&self.file, WRITE, 19, &mut kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_agrees_on_sizes() {
        // the numbers in videodev2.h on 64 bits
        assert_eq!(iowr::<Capability>(READ, 0), 0x80685600);
        assert_eq!(iowr::<FmtDesc>(3, 2), 0xc0405602);
        assert_eq!(iowr::<Format>(3, 5), 0xc0d05605);
        assert_eq!(iowr::<RequestBuffers>(3, 8), 0xc0145608);
        assert_eq!(iowr::<Buffer>(3, 9), 0xc0585609);
        assert_eq!(iowr::<Parm>(3, 22), 0xc0cc5616);
        assert_eq!(iowr::<FrameSize>(3, 74), 0xc02c564a);
        assert_eq!(iowr::<FrameInterval>(3, 75), 0xc034564b);
    }

    #[test]
    fn the_best_mode() {
        let m = |pixels, width, height, fps| Mode { pixels, width, height, fps };
        use Pixels::*;
        // a usual webcam: plain pictures are small or slow
        let usual = [m(Yuyv, 640, 480, 30.0), m(Yuyv, 1920, 1080, 5.0), m(Mjpeg, 640, 480, 30.0), m(Mjpeg, 1920, 1080, 30.0), m(Mjpeg, 3840, 2160, 30.0)];
        assert_eq!(choose(&usual), Some(usual[3]));
        assert_eq!(choose(&usual[..3]), Some(usual[0]));
        assert_eq!(choose(&usual[1..2]), Some(usual[1]));
        assert_eq!(choose(&usual[4..]), Some(usual[4]));
        assert_eq!(choose(&[]), None);
    }

    /// With `modprobe vivid`.
    #[test]
    fn a_virtual_camera() {
        let Some(c) = cameras().unwrap_or_default().into_iter().find(|c| c.name.starts_with("vivid")) else { return eprintln!("no vivid: skipped") };
        let mut s = Capture::start(&c.path).unwrap();
        let (w, h, stride) = (s.mode.width as usize, s.mode.height as usize, s.stride);
        let need = if s.mode.pixels == Pixels::Nv12 { stride * h * 3 / 2 } else { stride * h };
        assert!(w >= 640 && stride >= w, "{:?}", s.mode);
        let mut n = 0;
        for _ in 0..40 {
            n += s.next(1000, |b| assert!(b.len() >= need, "{} of {need}", b.len())).unwrap().is_some() as u32;
        }
        assert!(n > 30, "{n}");
    }
}
