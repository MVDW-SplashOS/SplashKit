//! What an app may do, from flatpak's metadata, in words.

use glib::KeyFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Fine,
    /// worth knowing
    Note,
    /// out of its sandbox
    Wide,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Right {
    pub level: Level,
    pub icon: &'static str,
    pub title: String,
    pub detail: String,
}

pub fn rights(metadata: &str) -> Vec<Right> {
    let kf = KeyFile::new();
    let _ = kf.load_from_data(metadata, glib::KeyFileFlags::NONE);
    let list = |key: &str| -> Vec<String> { kf.string("Context", key).map(|s| s.split(';').filter(|x| !x.is_empty() && !x.starts_with('!')).map(String::from).collect()).unwrap_or_default() };
    let bus = |group: &str, name: &str| kf.string(group, name).is_ok_and(|v| v == "talk" || v == "own");
    let has = |l: &[String], n: &str| l.iter().any(|x| x == n);
    let (shared, sockets, devices, files) = (list("shared"), list("sockets"), list("devices"), list("filesystems"));
    let mut found = Vec::new();
    let mut add = |level, icon, title: &str, detail: &str| found.push(Right { level, icon, title: title.into(), detail: detail.into() });

    if bus("Session Bus Policy", "org.freedesktop.Flatpak") || bus("Session Bus Policy", "org.freedesktop.*") {
        add(Level::Wide, "dialog-warning-symbolic", "Can Run Any Command", "It can leave its sandbox and do whatever you can");
    }
    let place = |f: &String| f.split(':').next().unwrap_or("").to_string();
    let only_reads = |f: &String| f.ends_with(":ro");
    if let Some(f) = files.iter().find(|f| matches!(place(f).as_str(), "host" | "/")) {
        add(Level::Wide, "drive-harddisk-symbolic", "All Files", if only_reads(f) { "Can read every file of yours" } else { "Can read and change every file of yours" });
    } else if let Some(f) = files.iter().find(|f| matches!(place(f).as_str(), "home" | "~")) {
        add(Level::Wide, "user-home-symbolic", "Your Home Folder", if only_reads(f) { "Can read everything in it" } else { "Can read and change everything in it" });
    } else {
        let places: Vec<String> = files.iter().filter_map(|f| folder(&place(f)).map(|n| if only_reads(f) { format!("{n} (reading only)") } else { n })).collect();
        if !places.is_empty() {
            add(Level::Note, "folder-symbolic", "Some Folders", &places.join(", "));
        }
    }
    if has(&sockets, "system-bus") || has(&sockets, "session-bus") {
        add(Level::Wide, "application-x-executable-symbolic", "All System Services", "Can talk to every service and app that runs");
    }
    if has(&sockets, "x11") && !has(&sockets, "fallback-x11") {
        add(Level::Note, "video-display-symbolic", "Old Window System", "Can see what other old apps show and what is typed in them");
    }
    if has(&devices, "all") {
        add(Level::Note, "camera-web-symbolic", "All Devices", "Cameras, game controllers and everything else that is plugged in");
    } else if has(&devices, "input") {
        add(Level::Note, "input-gaming-symbolic", "Game Controllers", "Can read input devices");
    }
    if has(&sockets, "pulseaudio") {
        add(Level::Note, "audio-input-microphone-symbolic", "Sound and Microphone", "Can play sound, and listen without asking");
    }
    if has(&shared, "network") {
        add(Level::Note, "network-workgroup-symbolic", "Network", "Can use the internet");
    } else {
        add(Level::Fine, "network-offline-symbolic", "No Network", "Cannot use the internet");
    }
    if files.is_empty() {
        add(Level::Fine, "folder-symbolic", "Only the Files You Open", "Sees no others");
    }
    found.sort_by_key(|r| std::cmp::Reverse(r.level));
    found
}

fn folder(f: &str) -> Option<String> {
    let base = f.split('/').next().unwrap_or("");
    let name = match base {
        "xdg-download" => "Downloads",
        "xdg-documents" => "Documents",
        "xdg-music" => "Music",
        "xdg-pictures" => "Pictures",
        "xdg-videos" => "Videos",
        "xdg-desktop" => "Desktop",
        "xdg-public-share" => "Public",
        "xdg-templates" => "Templates",
        // where programs meet, not where files are
        "xdg-run" | "xdg-config" | "xdg-cache" | "xdg-data" | "host-etc" | "host-os" => return None,
        _ => return Some(f.to_string()),
    };
    Some(match f.split_once('/') {
        Some((_, rest)) => format!("{name}/{rest}"),
        None => name.into(),
    })
}

/// The worst of them, in a word.
pub fn verdict(rights: &[Right]) -> (Level, &'static str) {
    match rights.iter().map(|r| r.level).max() {
        Some(Level::Wide) => (Level::Wide, "Wide Access"),
        Some(Level::Note) => (Level::Note, "Some Access"),
        _ => (Level::Fine, "Safe"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(m: &str) -> Vec<String> {
        rights(m).into_iter().map(|r| r.title).collect()
    }

    #[test]
    fn little() {
        let r = rights("[Application]\nname=x\n[Context]\nsockets=wayland;fallback-x11;x11;\n");
        assert_eq!(verdict(&r), (Level::Fine, "Safe"));
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn a_lot() {
        let r = rights("[Context]\nshared=network;ipc;\nsockets=x11;pulseaudio;session-bus;\ndevices=all;\nfilesystems=host:ro;xdg-music;\n[Session Bus Policy]\norg.freedesktop.Flatpak=talk\n");
        assert_eq!(verdict(&r), (Level::Wide, "Wide Access"));
        assert_eq!(r.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Can Run Any Command", "All Files", "All System Services", "Old Window System", "All Devices", "Sound and Microphone", "Network"]);
        assert_eq!(r[1].detail, "Can read every file of yours");
    }

    #[test]
    fn folders() {
        let r = rights("[Context]\nfilesystems=xdg-download;xdg-music/Books:ro;xdg-run/pipewire-0;/srv;!home;\ndevices=input;\n");
        assert_eq!(r.iter().find(|r| r.title == "Some Folders").unwrap().detail, "Downloads, Music/Books (reading only), /srv");
        assert!(titles("[Context]\ndevices=input;\n").contains(&"Game Controllers".to_string()));
        assert_eq!(verdict(&r).1, "Some Access");
        assert_eq!(titles("[Context]\nfilesystems=home;\n")[0], "Your Home Folder");
        // damaged is not a reason to stop
        assert_eq!(titles("nonsense").len(), 2);
    }
}
