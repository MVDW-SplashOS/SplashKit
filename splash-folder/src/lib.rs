//! Folders with a color and an icon of their own, the same in every app that
//! shows them. The folder itself keeps them, in an extended attribute: they
//! stay when it is renamed or moved.
//!
//! `color=red;icon=star`, or `emoji=1f60e`: only ASCII, as GLib writes other
//! bytes in another way.

mod choose;
mod draw;

pub use choose::customize;
pub use draw::Folder;
use gtk::gio;
use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// To ask for with `gio::File::query_info`, for [`Look::of`].
pub const ATTRIBUTE: &str = "xattr::splashos.folder";
const XATTR: &CStr = c"user.splashos.folder";

/// For the stylesheet of an app that uses [`customize`].
pub const STYLE: &str = include_str!("style.css");

/// Name, what to call it, and the color of the front of the folder.
pub const COLORS: [(&str, &str, u32); 12] = [
    ("red", "Red", 0xff6b6b),
    ("orange", "Orange", 0xffa04d),
    ("yellow", "Yellow", 0xffd257),
    ("green", "Green", 0x63d17c),
    ("mint", "Mint", 0x66dcc0),
    ("teal", "Teal", 0x3fb3bf),
    ("indigo", "Indigo", 0x6f86f5),
    ("purple", "Purple", 0xb583f2),
    ("pink", "Pink", 0xff85bd),
    ("brown", "Brown", 0xc09a78),
    ("gray", "Gray", 0xa9afb8),
    ("black", "Black", 0x666c75),
];

/// Name, what to call it, and the icon of the theme (without -symbolic).
pub const ICONS: [(&str, &str, &str); 46] = [
    ("star", "Star", "starred"),
    ("heart", "Heart", "emblem-favorite"),
    ("bookmark", "Bookmark", "user-bookmarks"),
    ("check", "Done", "object-select"),
    ("home", "Home", "user-home"),
    ("person", "Person", "avatar-default"),
    ("contacts", "Contacts", "x-office-address-book"),
    ("smile", "Smile", "face-smile"),
    ("document", "Document", "x-office-document"),
    ("table", "Spreadsheet", "x-office-spreadsheet"),
    ("presentation", "Presentation", "x-office-presentation"),
    ("book", "Book", "accessories-dictionary"),
    ("pencil", "Writing", "document-edit"),
    ("calculator", "Calculator", "accessories-calculator"),
    ("calendar", "Calendar", "x-office-calendar"),
    ("clock", "Clock", "alarm"),
    ("mail", "Mail", "mail-unread"),
    ("web", "Web", "web-browser"),
    ("download", "Downloads", "folder-download"),
    ("box", "Package", "package-x-generic"),
    ("picture", "Pictures", "folder-pictures"),
    ("camera", "Camera", "camera-photo"),
    ("film", "Videos", "folder-videos"),
    ("music", "Music", "folder-music"),
    ("headphones", "Headphones", "audio-headphones"),
    ("microphone", "Microphone", "audio-input-microphone"),
    ("palette", "Art", "applications-graphics"),
    ("game", "Games", "applications-games"),
    ("terminal", "Terminal", "utilities-terminal"),
    ("tools", "Tools", "applications-engineering"),
    ("settings", "Settings", "emblem-system"),
    ("science", "Science", "applications-science"),
    ("computer", "Computer", "computer"),
    ("phone", "Phone", "phone"),
    ("lock", "Lock", "changes-prevent"),
    ("shield", "Shield", "security-high"),
    ("trash", "Trash", "user-trash"),
    ("bulb", "Ideas", "emoji-objects"),
    ("shapes", "Shapes", "emoji-symbols"),
    ("ball", "Sports", "emoji-activities"),
    ("food", "Food", "emoji-food"),
    ("car", "Car", "emoji-travel"),
    ("plane", "Travel", "airplane-mode"),
    ("leaf", "Nature", "emoji-nature"),
    ("sun", "Sun", "weather-clear"),
    ("moon", "Moon", "weather-clear-night"),
];

/// What is on the front of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// a name of [`ICONS`]
    Icon(&'static str),
    Emoji(String),
}

/// How somebody wants a folder to look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// a name of [`COLORS`]
    pub color: Option<&'static str>,
    pub mark: Option<Mark>,
}

impl Look {
    /// As any other folder.
    pub fn is_plain(&self) -> bool {
        *self == Look::default()
    }

    /// What this version does not know is left out.
    pub fn parse(text: &str) -> Look {
        let mut look = Look::default();
        for (key, value) in text.split(';').filter_map(|p| p.split_once('=')) {
            match key {
                "color" => look.color = COLORS.iter().map(|c| c.0).find(|c| *c == value),
                "icon" => look.mark = ICONS.iter().map(|c| c.0).find(|c| *c == value).map(Mark::Icon),
                "emoji" => {
                    let e: Option<String> = value.split('-').map(|c| u32::from_str_radix(c, 16).ok().and_then(char::from_u32)).collect();
                    // (the longest ones, families and flags, have about ten)
                    look.mark = e.filter(|e| e.chars().count() <= 16 && !e.chars().any(char::is_control)).map(Mark::Emoji);
                }
                _ => {}
            }
        }
        look
    }

    /// For [`parse`](Self::parse).
    pub fn text(&self) -> String {
        let color = self.color.map(|c| format!("color={c}"));
        let mark = self.mark.as_ref().map(|m| match m {
            Mark::Icon(i) => format!("icon={i}"),
            Mark::Emoji(e) => format!("emoji={}", e.chars().map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join("-")),
        });
        [color, mark].into_iter().flatten().collect::<Vec<_>>().join(";")
    }

    /// Of a folder that was asked for with [`ATTRIBUTE`]; plain for a file.
    pub fn of(i: &gio::FileInfo) -> Look {
        if i.file_type() != gio::FileType::Directory || !i.has_attribute(ATTRIBUTE) {
            return Look::default();
        }
        i.attribute_string(ATTRIBUTE).map(|t| Look::parse(&t)).unwrap_or_default()
    }

    pub fn read(folder: &Path) -> Look {
        let Ok(p) = CString::new(folder.as_os_str().as_bytes()) else { return Look::default() };
        let mut b = [0u8; 512];
        // SAFETY: both names end in a zero, and b is as long as is said
        let n = unsafe { libc::getxattr(p.as_ptr(), XATTR.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
        usize::try_from(n).ok().and_then(|n| std::str::from_utf8(&b[..n]).ok()).map(Look::parse).unwrap_or_default()
    }

    pub fn write(&self, folder: &Path) -> io::Result<()> {
        let p = CString::new(folder.as_os_str().as_bytes())?;
        let text = self.text();
        // SAFETY: both names end in a zero, and text is as long as is said
        let r = unsafe {
            if self.is_plain() { libc::removexattr(p.as_ptr(), XATTR.as_ptr()) } else { libc::setxattr(p.as_ptr(), XATTR.as_ptr(), text.as_ptr().cast(), text.len(), 0) }
        };
        match io::Error::last_os_error() {
            _ if r == 0 => Ok(()),
            // it was plain, or is where nothing can be kept
            e if self.is_plain() && matches!(e.raw_os_error(), Some(libc::ENODATA | libc::ENOTSUP)) => Ok(()),
            e => Err(e),
        }
    }
}

/// For a copy of a folder. A drive that cannot keep it is no failure.
pub fn copy(from: &Path, to: &Path) {
    let look = Look::read(from);
    if !look.is_plain() {
        let _ = look.write(to);
    }
}

/// Why a folder did not change, for people.
fn explain(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::ENOTSUP) => "This drive cannot keep colors and icons.".into(),
        Some(libc::EACCES | libc::EPERM) => "You may not change this folder.".into(),
        Some(libc::EROFS) => "This drive can only be read.".into(),
        Some(libc::ENOENT) => "The folder is not there any more.".into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::prelude::*;

    #[test]
    fn text_and_back() {
        let emoji = Mark::Emoji("👩‍💻".into());
        for look in [Look::default(), Look { color: Some("red"), mark: None }, Look { color: None, mark: Some(Mark::Icon("star")) }, Look { color: Some("black"), mark: Some(emoji) }] {
            assert!(look.text().is_ascii());
            assert_eq!(Look::parse(&look.text()), look);
        }
        // of a newer version, or nonsense
        assert_eq!(Look::parse("color=red;icon=dragon;border=3"), Look { color: Some("red"), mark: None });
        for bad in ["", "red", "emoji=", "emoji=zz", "emoji=d800", "emoji=a", ";;=", "color="] {
            assert!(Look::parse(bad).is_plain(), "{bad}");
        }
    }

    #[test]
    fn a_folder_keeps_it() {
        let d = std::env::temp_dir().join(format!("splash-folder-{}", std::process::id()));
        let (a, b, c) = (d.join("a"), d.join("b"), d.join("c"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&c).unwrap();
        let look = Look { color: Some("green"), mark: Some(Mark::Emoji("🌵".into())) };
        match look.write(&a) {
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => eprintln!("not tested: nothing is kept in {}", d.display()),
            r => {
                r.unwrap();
                std::fs::rename(&a, &b).unwrap();
                assert_eq!(Look::read(&b), look);
                let i = gio::File::for_path(&b).query_info(&format!("standard::type,{ATTRIBUTE}"), gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).unwrap();
                assert_eq!(Look::of(&i), look);
                copy(&b, &c);
                assert_eq!(Look::read(&c), look);
                Look::default().write(&b).unwrap();
                Look::default().write(&b).unwrap();
                assert!(Look::read(&b).is_plain());
            }
        }
        assert!(look.write(&d.join("gone")).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn names_are_there_once() {
        let mut n: Vec<_> = ICONS.iter().map(|i| i.0).chain(COLORS.iter().map(|c| c.0)).collect();
        let all = n.len();
        n.sort();
        n.dedup();
        assert_eq!(n.len(), all);
    }
}
