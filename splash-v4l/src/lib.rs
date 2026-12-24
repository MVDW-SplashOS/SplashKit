//! Cameras, through Video4Linux: `v4l` finds them and starts them, `picture`
//! makes RGB of what they give.

pub mod picture;
pub mod v4l;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use v4l::{Capture, Mode, Pixels};

/// Where the pictures come from.
pub enum Source {
    Camera(Capture),
    /// not a camera: a file, read again for every picture
    File(PathBuf),
}

impl Source {
    /// The source, what its pictures are, and the bytes in a line of them.
    pub fn open(path: &Path) -> io::Result<(Source, Mode, usize)> {
        if path.is_file() {
            // the size is in the file
            return Ok((Source::File(path.into()), Mode { pixels: Pixels::Mjpeg, width: 0, height: 0, fps: 20.0 }, 0));
        }
        let c = Capture::start(path)?;
        let (mode, stride) = (c.mode, c.stride);
        Ok((Source::Camera(c), mode, stride))
    }

    /// The next one, for `picture::decode`. None: nothing came yet.
    pub fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        match self {
            Source::Camera(c) => c.next(200, |b| b.to_vec()),
            Source::File(p) => {
                std::thread::sleep(Duration::from_millis(50));
                std::fs::read(p).map(Some)
            }
        }
    }
}
