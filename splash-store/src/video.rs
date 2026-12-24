//! Videos of an app: where they are. What plays them is up to the [`Shop`](crate::shop::Shop).

/// A video that is on screen.
pub trait Play {
    /// Starts it when it is not.
    fn start(&self);
    fn pause(&self, on: bool);
    /// Starts, pauses, or goes on.
    fn toggle(&self);
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Video {
    /// a file, or a page of YouTube
    pub url: String,
    pub caption: String,
    /// pictures of it, the best first
    pub posters: Vec<String>,
}

impl Video {
    /// None for what is not an address of the web.
    pub fn new(url: &str, caption: &str) -> Option<Video> {
        let url = url.trim();
        if !["https://", "http://", "file://"].iter().any(|s| url.starts_with(s)) || url.contains(char::is_whitespace) {
            return None;
        }
        let posters = youtube(url).map(|id| ["maxresdefault", "hqdefault"].map(|n| format!("https://i.ytimg.com/vi/{id}/{n}.jpg")).to_vec()).unwrap_or_default();
        Some(Video { url: url.into(), caption: caption.into(), posters })
    }
}

/// The video an address of YouTube is about.
pub fn youtube(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let id = match host {
        "youtu.be" => path,
        "youtube.com" | "youtube-nocookie.com" => match path.split_once("watch?") {
            Some((_, q)) => q.split('&').find_map(|p| p.strip_prefix("v="))?,
            None => path.strip_prefix("embed/").or(path.strip_prefix("shorts/"))?,
        },
        _ => return None,
    };
    let id = id.split(['?', '&', '#', '/']).next()?;
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))).then(|| id.to_string())
}

/// A round sign over a picture: this one moves.
pub fn badge(size: i32) -> gtk::Image {
    gtk::Image::builder().icon_name("media-playback-start-symbolic").pixel_size(size).css_classes(["play-badge"]).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos() {
        for u in ["https://www.youtube.com/watch?v=gqfLYIJMv7I", "https://www.youtube.com/watch?list=x&v=gqfLYIJMv7I", "https://youtu.be/gqfLYIJMv7I?t=3", "https://www.youtube.com/embed/gqfLYIJMv7I"] {
            assert_eq!(Video::new(u, "").unwrap().posters[0], "https://i.ytimg.com/vi/gqfLYIJMv7I/maxresdefault.jpg", "{u}");
        }
        assert!(Video::new(" https://example.org/a.webm\n", "x").unwrap().posters.is_empty());
        for u in ["https://www.youtube.com/watch?v=../../a", "https://example.org/watch?v=gqfLYIJMv7I"] {
            assert!(Video::new(u, "").unwrap().posters.is_empty());
        }
        for u in ["", "javascript:x", "/etc/passwd", "https://a b", "--exec=x"] {
            assert!(Video::new(u, "").is_none(), "{u}");
        }
    }
}
