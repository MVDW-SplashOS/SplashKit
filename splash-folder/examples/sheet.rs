//! `sheet THEME FILE.png`: folders in every color, with icons and emoji.

use gtk::{gdk, gio, graphene, gsk, prelude::*};
use splash_folder::{Folder, Look, Mark, COLORS, ICONS};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    gtk::init().unwrap();
    gtk::Settings::default().unwrap().set_gtk_icon_theme_name(Some(&a[1]));
    let on = gtk::Label::new(None);
    let (s, all) = (gtk::Snapshot::new(), graphene::Rect::new(0.0, 0.0, 13.0 * 100.0, 780.0));
    s.append_color(&gdk::RGBA::WHITE, &graphene::Rect::new(0.0, 0.0, 1300.0, 390.0));
    s.append_color(&gdk::RGBA::new(0.13, 0.13, 0.14, 1.0), &graphene::Rect::new(0.0, 390.0, 1300.0, 390.0));
    let put = |look: Look, base: &str, size: f64, x: f32, y: f32| {
        s.save();
        s.translate(&graphene::Point::new(x, y));
        Folder::new(&look, Some(gio::ThemedIcon::new(base).upcast()), &on).snapshot(&s, size, size);
        s.restore();
    };
    let colors: Vec<Option<&'static str>> = std::iter::once(None).chain(COLORS.iter().map(|c| Some(c.0))).collect();
    for (half, y) in [(0, 0.0), (1, 390.0)] {
        for (i, color) in colors.iter().enumerate() {
            let x = i as f32 * 100.0 + 10.0;
            let icon = |n: usize| Some(Mark::Icon(ICONS[(n + half * 23) % ICONS.len()].0));
            let emoji = ["😎", "🌵", "👩‍💻", "🇳🇱", "❤️", "🎸", "🚀", "🐶", "🍕", "⚽", "🎄", "📚", "1️⃣"][i];
            put(Look { color: *color, mark: None }, "folder", 80.0, x, y + 5.0);
            put(Look { color: *color, mark: None }, "folder-documents", 80.0, x, y + 90.0);
            put(Look { color: *color, mark: icon(i) }, "folder", 80.0, x, y + 175.0);
            put(Look { color: *color, mark: Some(Mark::Emoji(emoji.into())) }, "folder", 80.0, x, y + 260.0);
            put(Look { color: *color, mark: icon(i + 13) }, "folder", 24.0, x, y + 350.0);
            put(Look { color: *color, mark: Some(Mark::Emoji(emoji.into())) }, "folder", 24.0, x + 35.0, y + 350.0);
        }
    }
    let r = gsk::CairoRenderer::new();
    r.realize(None::<&gdk::Surface>).unwrap();
    r.render_texture(s.to_node().unwrap(), Some(&all)).save_to_png(&a[2]).unwrap();
}
