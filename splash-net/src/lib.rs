//! Files and pictures from the web. On the system curl gets them, off the main
//! thread; in WebAssembly the browser does (`web.js`, a library for emcc).

#[cfg(not(target_os = "emscripten"))]
#[path = "system.rs"]
mod imp;
#[cfg(target_os = "emscripten")]
#[path = "web.rs"]
mod imp;

use gtk::gdk;

/// What is asked of a server.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub url: String,
    /// GET when empty
    pub method: String,
    /// name, value
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// 200; 0 for a file
    pub status: u16,
    pub body: Vec<u8>,
}

impl Ask {
    pub fn get(url: &str) -> Ask {
        Ask { url: url.into(), ..Default::default() }
    }

    pub fn json(method: &str, url: &str, body: String) -> Ask {
        Ask { url: url.into(), method: method.into(), headers: vec![("Content-Type".into(), "application/json".into())], body: Some(body.into_bytes()) }
    }

    pub fn header(mut self, name: &str, value: &str) -> Ask {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Any answer of the server, also when it says no. An error is no answer.
pub async fn ask(what: Ask) -> Result<Answer, String> {
    imp::ask(what).await
}

/// A file.
pub async fn get(url: &str) -> Result<Vec<u8>, String> {
    let a = ask(Ask::get(url)).await?;
    if matches!(a.status, 0 | 200..=299) { Ok(a.body) } else { Err(format!("{url}: {}", a.status)) }
}

/// A picture, kept for the next time.
pub async fn picture(url: &str) -> Result<gdk::Texture, String> {
    imp::picture(url).await
}

/// Opens an address in the browser of the user.
pub fn open(url: &str, over: Option<&gtk::Window>) {
    if ["https://", "http://", "appstream:", "mailto:"].iter().any(|s| url.starts_with(s)) {
        imp::open(url, over);
    }
}

#[cfg(not(target_os = "emscripten"))]
pub use imp::{keep_pictures_in, tidy};
