//! What Translate and the Camera both show: the bar with the languages, which
//! also downloads them, the list to take them away again, and translations
//! drawn over a picture. The languages chosen in one are chosen in the other.

mod bar;
mod manage;
mod paint;

pub use bar::{Bar, AUTO};
pub use manage::manage;
pub use paint::{label, paint, Label};
pub use splash_translate as translate;

pub const STYLE: &str = include_str!("style.css");
