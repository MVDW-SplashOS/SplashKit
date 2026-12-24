use crate::{Answer, Ask};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

static PICTURES: OnceLock<PathBuf> = OnceLock::new();

/// Where an app keeps its pictures; before the first one.
pub fn keep_pictures_in(dir: PathBuf) {
    let _ = PICTURES.set(dir);
}

fn pictures() -> PathBuf {
    PICTURES.get().cloned().unwrap_or_else(|| glib::user_cache_dir().join("splash/pictures"))
}

/// The arguments are not secret to others on this computer, so what is asked
/// goes to curl as a file with options.
fn quoted(s: &str) -> String {
    s.chars().flat_map(|c| match c {
        '"' | '\\' => vec!['\\', c],
        '\n' | '\r' => vec![' '],
        c => vec![c],
    }).collect()
}

pub fn fetch(a: &Ask) -> Result<Answer, String> {
    if a.url.starts_with('-') || a.url.contains(char::is_whitespace) {
        return Err("not an address".into());
    }
    let mut body = None;
    let mut options = format!("url = \"{}\"\n", quoted(&a.url));
    if !a.method.is_empty() {
        options += &format!("request = \"{}\"\n", quoted(&a.method));
    }
    for (k, v) in &a.headers {
        options += &format!("header = \"{}: {}\"\n", quoted(k), quoted(v));
    }
    if let Some(b) = &a.body {
        // curl reads the options from stdin, so this goes by a file only we can read
        let (file, stream) = gio::File::new_tmp(Some("splash-XXXXXX")).map_err(|e| e.to_string())?;
        let path = file.peek_path().ok_or("no place for it")?;
        drop(stream);
        std::fs::write(&path, b).map_err(|e| e.to_string())?;
        options += &format!("data-binary = \"@{}\"\n", quoted(&path.display().to_string()));
        body = Some(path);
    }
    let run = || {
        let mut child = Command::new("curl")
            .args(["-q", "-sSL", "--globoff", "--max-time", "30", "--max-filesize", "40000000", "--proto", "=https,http,file", "--proto-redir", "=https,http", "-A", "splashos", "-w", "\n%{http_code}", "--config", "-"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("curl: {e}"))?;
        if let Some(mut i) = child.stdin.take() {
            let _ = i.write_all(options.as_bytes());
        }
        child.wait_with_output().map_err(|e| e.to_string())
    };
    let out = run();
    if let Some(p) = body {
        let _ = std::fs::remove_file(p);
    }
    let out = out?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let mut body = out.stdout;
    let at = body.iter().rposition(|b| *b == b'\n').ok_or("no answer")?;
    let status = std::str::from_utf8(&body[at + 1..]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    body.truncate(at);
    Ok(Answer { status, body })
}

pub async fn ask(a: Ask) -> Result<Answer, String> {
    gio::spawn_blocking(move || fetch(&a)).await.unwrap_or_else(|_| Err("stopped".into()))
}

fn kept(url: &str) -> PathBuf {
    pictures().join(glib::compute_checksum_for_string(glib::ChecksumType::Sha256, url).unwrap_or_default().as_str())
}

pub async fn picture(url: &str) -> Result<gdk::Texture, String> {
    let url = url.to_string();
    let get = move || {
        let path = kept(&url);
        if let Ok(t) = gdk::Texture::from_filename(&path) {
            return Ok(t);
        }
        let a = fetch(&Ask::get(&url))?;
        if !matches!(a.status, 0 | 200..=299) {
            return Err(format!("{url}: {}", a.status));
        }
        let t = gdk::Texture::from_bytes(&glib::Bytes::from(&a.body)).map_err(|e| e.to_string())?;
        let _ = std::fs::create_dir_all(pictures());
        let _ = std::fs::write(&path, a.body);
        Ok(t)
    };
    gio::spawn_blocking(get).await.unwrap_or_else(|_| Err("stopped".into()))
}

/// Takes away the pictures nobody looked at for a month. Slow: not on the main thread.
pub fn tidy() {
    let old = std::time::Duration::from_secs(30 * 24 * 3600);
    for f in std::fs::read_dir(pictures()).into_iter().flatten().flatten() {
        let used = f.metadata().and_then(|m| m.accessed().or(m.modified()));
        if used.ok().and_then(|u| u.elapsed().ok()).is_some_and(|e| e > old) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

pub fn open(url: &str, over: Option<&gtk::Window>) {
    gtk::UriLauncher::new(url).launch(over, gio::Cancellable::NONE, |_| ());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};

    /// Answers once, and says what was asked.
    fn server(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", l.local_addr().unwrap());
        (url, std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut all, mut len) = (String::new(), 0);
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
                all += &line;
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            s.write_all(answer.as_bytes()).unwrap();
            all + &String::from_utf8(body).unwrap()
        }))
    }

    #[test]
    fn asking() {
        let (url, t) = server("HTTP/1.1 403 No\r\nContent-Length: 7\r\n\r\na\nb\nc\n!");
        let a = fetch(&Ask::json("PUT", &url, r#"{"a":"\"@/etc/passwd"}"#.into()).header("Authorization", "Bearer x\"y")).unwrap();
        assert_eq!(a, Answer { status: 403, body: b"a\nb\nc\n!".to_vec() });
        let said = t.join().unwrap();
        assert!(said.starts_with("PUT /x ") && said.contains("Authorization: Bearer x\"y\r\n") && said.ends_with(r#"{"a":"\"@/etc/passwd"}"#), "{said}");
    }

    #[test]
    fn files() {
        assert!(fetch(&Ask::get("file:///nothing/there")).is_err());
        assert!(fetch(&Ask::get("ftp://example.org/x")).is_err() && fetch(&Ask::get("-V")).is_err());
        let a = fetch(&Ask::get(concat!("file://", env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))).unwrap();
        assert_eq!((a.status, a.body), (0, include_bytes!("../Cargo.toml").to_vec()));
    }
}
