//! Translations over the picture they were found in.

use gtk::{gdk, graphene, gsk, pango, prelude::*};
use splash_translate::Found;

/// One of them, in the points of the picture.
pub struct Label {
    at: (f32, f32),
    size: (f32, f32),
    angle: f32,
    paper: gdk::RGBA,
    ink: gdk::RGBA,
    layout: pango::Layout,
}

/// Room around the letters, of the height of a line.
const ROOM: f32 = 0.12;

pub fn label(f: &Found, over: &impl IsA<gtk::Widget>) -> Label {
    let (p, lines) = (&f.block.place, f.block.lines.max(1) as f32);
    let line = p.height() / lines;
    let room = line * ROOM;
    let size = (p.width() + room * 4.0, p.height() + room);
    let layout = over.create_pango_layout(Some(&f.text));
    let (w, h) = (p.width() + room * 2.0, p.height());
    let mut font = pango::FontDescription::from_string("Sans Medium");
    let mut fits = |s: f32, layout: &pango::Layout| {
        font.set_absolute_size((s * pango::SCALE as f32) as f64);
        layout.set_font_description(Some(&font));
        let (a, b) = layout.size();
        a as f32 <= w * pango::SCALE as f32 && b as f32 <= h * pango::SCALE as f32
    };
    // on one line if it can be read then, else on as many as it takes
    let whole = f.block.lines == 1 && !f.text.contains('\n') && fits(line * 0.42, &layout);
    if !whole {
        layout.set_width((w * pango::SCALE as f32) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_line_spacing(0.92);
    }
    let (mut small, mut large) = (3.0, line * 0.78);
    if !fits(large, &layout) {
        for _ in 0..7 {
            let s = (small + large) / 2.0;
            if fits(s, &layout) { small = s } else { large = s }
        }
        fits(small, &layout);
    }
    layout.set_alignment(if f.block.lines > 1 { pango::Alignment::Left } else { pango::Alignment::Center });
    let rgba = |c: [u8; 3]| gdk::RGBA::new(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0);
    Label { at: p.middle(), size, angle: p.angle(), paper: rgba(f.block.paper), ink: rgba(f.block.ink), layout }
}

/// Where the picture begins, and how large a point of it is.
pub fn paint(s: &gtk::Snapshot, all: &[Label], x: f32, y: f32, scale: f32) {
    for l in all {
        let (w, h) = l.size;
        s.save();
        s.translate(&graphene::Point::new(x + l.at.0 * scale, y + l.at.1 * scale));
        s.scale(scale, scale);
        s.rotate(l.angle.to_degrees());
        let r = graphene::Rect::new(-w / 2.0, -h / 2.0, w, h);
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, (h * 0.12).min(8.0 / scale)));
        s.append_color(&l.paper, &r);
        s.pop();
        let (tw, th) = l.layout.size();
        let k = pango::SCALE as f32;
        let wide = if l.layout.width() > 0 { l.layout.width() } else { tw } as f32 / k;
        s.translate(&graphene::Point::new(-wide / 2.0, -(th as f32 / k) / 2.0));
        s.append_layout(&l.layout, &l.ink);
        s.restore();
    }
}
