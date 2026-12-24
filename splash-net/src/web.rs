use crate::{Answer, Ask};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};

extern "C" {
    // web.js; headers is one "name: value" a line
    fn splash_net_js_ask(id: u32, url: *const c_char, method: *const c_char, headers: *const c_char, body: *const u8, len: usize);
    fn splash_net_js_picture(id: u32, url: *const c_char);
    fn splash_net_js_open(url: *const c_char);
    fn free(p: *mut c_void);
}

/// Memory the page made for us with malloc.
struct Given(*mut u8, usize);

impl AsRef<[u8]> for Given {
    fn as_ref(&self) -> &[u8] {
        if self.0.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(self.0, self.1) } }
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        unsafe { free(self.0.cast()) }
    }
}

// the page has one thread
unsafe impl Send for Given {}

type Waiting = async_channel::Sender<(i32, i32, Given)>;

thread_local! {
    static WAITING: RefCell<(u32, HashMap<u32, Waiting>)> = RefCell::default();
}

fn wait() -> (u32, async_channel::Receiver<(i32, i32, Given)>) {
    let (send, receive) = async_channel::bounded(1);
    WAITING.with_borrow_mut(|w| {
        w.0 += 1;
        w.1.insert(w.0, send);
        (w.0, receive)
    })
}

/// The answer to `id`: a status, or a width and height. (-1, 0) is no answer.
#[no_mangle]
pub extern "C" fn splash_net_done(id: u32, a: i32, b: i32, data: *mut u8, len: usize) {
    let data = Given(data, len);
    if let Some(s) = WAITING.with_borrow_mut(|w| w.1.remove(&id)) {
        let _ = s.try_send((a, b, data));
    }
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

pub async fn ask(a: Ask) -> Result<Answer, String> {
    let (id, answer) = wait();
    let headers = a.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n");
    let body = a.body.unwrap_or_default();
    // the page has copied it all when this returns
    unsafe { splash_net_js_ask(id, c(&a.url).as_ptr(), c(&a.method).as_ptr(), c(&headers).as_ptr(), body.as_ptr(), body.len()) };
    match answer.recv().await {
        Ok((status @ 0.., _, data)) => Ok(Answer { status: status as u16, body: data.as_ref().to_vec() }),
        _ => Err(format!("{}: no answer", a.url)),
    }
}

pub async fn picture(url: &str) -> Result<gdk::Texture, String> {
    let (id, answer) = wait();
    unsafe { splash_net_js_picture(id, c(url).as_ptr()) };
    match answer.recv().await {
        Ok((w @ 1.., h @ 1.., data)) => Ok(gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_owned(data), w as usize * 4).upcast()),
        _ => Err(format!("{url}: no picture")),
    }
}

pub fn open(url: &str, _: Option<&gtk::Window>) {
    unsafe { splash_net_js_open(c(url).as_ptr()) }
}
