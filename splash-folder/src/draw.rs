//! The folder of the icon theme in another color, with something on it.

use crate::{Look, Mark, COLORS, ICONS};
use gtk::{gdk, gio, glib, graphene, pango, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

/// How much red the front of the theme's (blue) folder has.
const FRONT: f32 = 0.3;

/// What the theme has on the usual folders. In another color that is hard to
/// see: ours takes its place.
fn usual(icon: &gio::Icon) -> Option<Mark> {
    let names = icon.downcast_ref::<gio::ThemedIcon>()?.names();
    let mark = match names.first()?.as_str() {
        "folder-documents" => "document",
        "folder-download" | "folder-downloads" => "download",
        "folder-music" => "music",
        "folder-pictures" => "picture",
        "folder-videos" => "film",
        "user-home" => "home",
        "user-desktop" => "computer",
        _ => return None,
    };
    Some(Mark::Icon(mark))
}

fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Folder {
        pub look: RefCell<Look>,
        /// what it is without a mark: Documents has its own
        pub base: RefCell<Option<gio::Icon>>,
        pub emoji: RefCell<Option<pango::Layout>>,
        pub scale: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Folder {
        const NAME: &'static str = "SplashFolderPaintable";
        type Type = super::Folder;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Folder {}

    impl PaintableImpl for Folder {
        fn intrinsic_width(&self) -> i32 {
            64
        }

        fn intrinsic_height(&self) -> i32 {
            64
        }

        fn snapshot(&self, s: &gdk::Snapshot, width: f64, height: f64) {
            let (Some(s), Some(display)) = (s.downcast_ref::<gtk::Snapshot>(), gdk::Display::default()) else { return };
            let side = width.min(height);
            let theme = gtk::IconTheme::for_display(&display);
            let look = self.look.borrow();
            s.save();
            s.translate(&graphene::Point::new(((width - side) / 2.0) as f32, ((height - side) / 2.0) as f32));

            // the small ones of the theme are only lines, without a color
            let size = (side.ceil() as i32).max(48);
            let plain = || gio::ThemedIcon::new("folder").upcast::<gio::Icon>();
            let icon = self.base.borrow().clone().filter(|_| look.mark.is_none()).unwrap_or_else(plain);
            let folder = theme.lookup_by_gicon(&icon, size, self.scale.get().max(1), gtk::TextDirection::None, gtk::IconLookupFlags::empty());
            let front = look.color.and_then(|c| COLORS.iter().find(|x| x.0 == c)).map(|c| rgb(c.2));
            if let Some(c) = front {
                // blue has no red in it and white all: from the red alone
                // comes a shade between the darkest and white
                let dark = c.map(|v| (v - FRONT) / (1.0 - FRONT));
                let mut m = [0.0; 16];
                (0..3).for_each(|i| m[i] = 1.0 - dark[i]);
                m[15] = 1.0;
                s.push_color_matrix(&graphene::Matrix::from_float(m), &graphene::Vec4::new(dark[0], dark[1], dark[2], 0.0));
            }
            folder.snapshot(s, side, side);
            if front.is_some() {
                s.pop();
            }

            // in the middle of the front, which starts under the tab
            let part = if side < 40.0 { 0.5 } else { 0.4 };
            let mark = side * part;
            s.translate(&graphene::Point::new(((side - mark) / 2.0) as f32, (side * 0.565 - mark / 2.0) as f32));
            match &look.mark {
                Some(Mark::Icon(name)) => {
                    let name = ICONS.iter().find(|i| i.0 == *name).map_or("", |i| i.2);
                    let p = theme.lookup_icon(&format!("{name}-symbolic"), &[], mark.ceil() as i32, self.scale.get().max(1), gtk::TextDirection::None, gtk::IconLookupFlags::FORCE_SYMBOLIC);
                    // a darker front, as the theme does it; a lighter one when it is dark
                    let light = front.is_some_and(|c| c.iter().sum::<f32>() < 1.2);
                    let c = if light { gdk::RGBA::new(1.0, 1.0, 1.0, 0.5) } else { gdk::RGBA::new(0.0, 0.0, 0.0, 0.34) };
                    // (so that parts of an icon that lie over each other are not darker)
                    s.push_opacity(c.alpha() as f64);
                    p.snapshot_symbolic(s, mark, mark, &[gdk::RGBA::new(c.red(), c.green(), c.blue(), 1.0); 4]);
                    s.pop();
                }
                Some(Mark::Emoji(_)) => {
                    if let Some(l) = &*self.emoji.borrow() {
                        let (w, h) = l.pixel_size();
                        let k = mark as f32 * 1.12 / w.max(h).max(1) as f32;
                        s.translate(&graphene::Point::new((mark as f32 - w as f32 * k) / 2.0, (mark as f32 - h as f32 * k) / 2.0));
                        s.scale(k, k);
                        s.append_layout(l, &gdk::RGBA::BLACK);
                    }
                }
                None => {}
            }
            s.restore();
        }
    }
}

glib::wrapper! {
    /// A folder with a look, for a `gtk::Image`.
    pub struct Folder(ObjectSubclass<imp::Folder>) @implements gdk::Paintable;
}

impl Folder {
    /// `on`: the widget that will show it; `base`: the icon the folder has
    /// by itself.
    pub fn new(look: &Look, base: Option<gio::Icon>, on: &impl IsA<gtk::Widget>) -> Folder {
        let f: Folder = glib::Object::new();
        let i = f.imp();
        let mut look = look.clone();
        if look.color.is_some() && look.mark.is_none() {
            look.mark = base.as_ref().and_then(usual);
        }
        if let Some(Mark::Emoji(e)) = &look.mark {
            let l = on.create_pango_layout(Some(e));
            let mut font = pango::FontDescription::from_string("emoji");
            font.set_absolute_size(64.0 * pango::SCALE as f64);
            l.set_font_description(Some(&font));
            i.emoji.replace(Some(l));
        }
        i.look.replace(look);
        i.base.replace(base);
        i.scale.set(on.scale_factor());
        f
    }
}
