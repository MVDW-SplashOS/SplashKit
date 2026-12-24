//! `translate FROM TO TEXT|PICTURE...`: downloads what it needs and translates.
use splash_translate::{langs, ocr::Picture, Translator};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, what @ ..] = &a[..] else { return Err("translate FROM TO TEXT|PICTURE...".into()) };
    let t = Translator::default();
    t.shelf.refresh(false)?;
    let mut need = t.shelf.missing(from, to);
    if what.iter().any(|w| std::path::Path::new(w).exists()) {
        need.extend(t.shelf.missing_to_read(from));
    }
    if !need.is_empty() {
        eprintln!("downloading {} MB", t.shelf.size(&need) >> 20);
        t.shelf.get(&need, &mut |_| (), &AtomicBool::new(false))?;
    }
    for w in what {
        let start = Instant::now();
        if let Ok(i) = image::open(w) {
            let i = i.to_rgb8();
            let (w, h) = (i.width() as usize, i.height() as usize);
            let found = t.see(from, to, &Picture { width: w, height: h, stride: w * 3, data: &i }, 960)?;
            found.iter().for_each(|f| println!("{} -> {}", f.block.text, f.text));
        } else {
            println!("{} -> {} (looks like {:?})", w, t.translate(from, to, w)?, langs::guess(w, &[]));
        }
        eprintln!("{:?}", start.elapsed());
    }
    Ok(())
}
