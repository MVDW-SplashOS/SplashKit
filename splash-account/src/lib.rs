//! The SplashOS account. [`Session`] is somebody who is signed in, and
//! [`Account`] the rows to sign in and look after it: in Settings and on the
//! website. Where the session is kept is up to the [`Host`].
//! [`sync`] is what the devices share.
//!
//! The server (SplashCloud) cannot read what is in an account: see [`keys`].

#[cfg(not(target_os = "emscripten"))]
pub mod here;
pub mod keys;
mod pages;
mod session;
pub mod sync;

pub use pages::{ago, Account, Host, STYLE};
pub use session::{Device, Item, Me, Session, Wrong};
