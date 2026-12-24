//! Icons and pictures in their places.

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::future::Future;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    File(PathBuf),
    Web(String),
}

impl From<PathBuf> for Icon {
    fn from(p: PathBuf) -> Icon {
        Icon::File(p)
    }
}

/// An icon, decoded off the main thread. The widget may want another by then.
pub fn icon(image: &gtk::Image, icon: Option<impl Into<Icon>>) {
    let icon: Option<Icon> = icon.map(Into::into);
    let mark = match &icon {
        Some(Icon::File(p)) => p.display().to_string(),
        Some(Icon::Web(u)) => u.clone(),
        None => String::new(),
    };
    image.set_widget_name(&mark);
    image.set_icon_name(Some("application-x-executable"));
    let Some(icon) = icon else { return };
    let weak = image.downgrade();
    glib::spawn_future_local(async move {
        let t = match icon {
            Icon::File(p) => gio::spawn_blocking(move || gdk::Texture::from_filename(p)).await.ok().and_then(Result::ok),
            Icon::Web(u) => splash_net::picture(&u).await.ok(),
        };
        // a row that is used again may be another app's by now
        if let (Some(i), Some(t)) = (weak.upgrade().filter(|i| i.widget_name() == mark), t) {
            i.set_paintable(Some(&t));
        }
    });
}

/// Shows a picture of the web; `done` hears whether it worked.
pub fn picture(p: &gtk::Picture, url: &str, done: impl Fn(bool) + 'static) {
    let url = url.to_string();
    first(p, async move { vec![url] }, done);
}

/// Shows the first of these that there is.
pub fn first(p: &gtk::Picture, urls: impl Future<Output = Vec<String>> + 'static, done: impl Fn(bool) + 'static) {
    let weak = p.downgrade();
    glib::spawn_future_local(async move {
        let mut found = None;
        for u in urls.await {
            // nobody looks any more
            if weak.upgrade().is_none() {
                return;
            }
            if let Ok(t) = splash_net::picture(&u).await {
                found = Some(t);
                break;
            }
        }
        let Some(p) = weak.upgrade() else { return };
        if let Some(t) = &found {
            p.set_paintable(Some(t));
        }
        done(found.is_some());
    });
}
