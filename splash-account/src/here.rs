//! The account on this computer, for apps that keep something in it. Settings
//! signs in and out, and has the switches (its src/cloud.rs writes the files).
//! Only programs of the system: a sandbox does not see these files.

use crate::session::Session;
use gtk::glib;
use serde_json::Value;
use std::path::PathBuf;

/// Changes when somebody signs in or out, or uses a switch.
pub fn folder() -> PathBuf {
    glib::user_data_dir().join("splashos/accounts")
}

pub const SESSION: &str = "splashos.json";
pub const OPTIONS: &str = "sync-options.json";

/// Who is signed in.
pub fn session() -> Option<Session> {
    Session::from_text(&std::fs::read_to_string(folder().join(SESSION)).ok()?)
}

/// Is `part` synced? Yes, unless somebody switched it off.
pub fn syncs(part: &str) -> bool {
    let options = std::fs::read(folder().join(OPTIONS)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    options.is_none_or(|o| o[part] != false)
}
