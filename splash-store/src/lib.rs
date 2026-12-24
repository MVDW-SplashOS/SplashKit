//! The pages of the Store. They know what there is ([`catalog`], [`front`]);
//! where they are shown they ask of a [`shop::Shop`]: the app answers with
//! flatpak, the website with an account.

pub mod browse;
pub mod cards;
pub mod catalog;
pub mod detail;
pub mod discover;
mod fold;
pub mod front;
pub mod grid;
pub mod images;
pub mod safety;
pub mod shop;
pub mod video;

/// For `splash_ui::style`, once.
pub const STYLE: &str = include_str!("style.css");
