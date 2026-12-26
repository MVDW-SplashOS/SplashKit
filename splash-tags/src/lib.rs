//! The words a file is found by in the search: those somebody gives it, and
//! what splash-search sees in a picture. For the details of a file in Media
//! and Files; the app adds [`STYLE`] to its stylesheet.

use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
pub use splash_search_client as search;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const STYLE: &str = include_str!("style.css");

/// So many are shown before somebody asks for all.
const FEW: usize = 24;

struct Tags {
    path: PathBuf,
    entry: adw::EntryRow,
    own: gtk::Box,
    seen: gtk::Box,
    /// how it is with what is seen
    says: gtk::Label,
    all: gtk::Button,
    looking: std::cell::Cell<bool>,
}

/// Between two words, and between two lines of them.
const GAP: i32 = 6;

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;

    /// One after another, on as many lines as it takes.
    #[derive(Default)]
    pub struct Lines;

    #[glib::object_subclass]
    impl ObjectSubclass for Lines {
        const NAME: &'static str = "SplashTagLines";
        type Type = super::Lines;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Lines {}

    impl Lines {
        /// Where everything goes on lines this wide, and how high that is.
        fn places(&self, w: &gtk::Widget, wide: i32) -> (Vec<(gtk::Widget, gdk::Rectangle)>, i32) {
            let (mut out, mut x, mut y, mut line) = (vec![], 0, 0, 0);
            let mut next = w.first_child();
            while let Some(c) = next {
                next = c.next_sibling();
                if !c.should_layout() {
                    continue;
                }
                let (least, size) = c.preferred_size();
                let cw = size.width().min(wide).max(least.width());
                if x > 0 && x + cw > wide {
                    (x, y, line) = (0, y + line + GAP, 0);
                }
                out.push((c, gdk::Rectangle::new(x, y, cw, size.height())));
                x += cw + GAP;
                line = line.max(size.height());
            }
            (out, y + line)
        }
    }

    impl LayoutManagerImpl for Lines {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, w: &gtk::Widget, o: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
            let widest = |min: bool| std::iter::successors(w.first_child(), |c| c.next_sibling()).map(|c| if min { c.preferred_size().0.width() } else { c.preferred_size().1.width() }).max().unwrap_or(0);
            let least = widest(true);
            let (least, best) = match o {
                gtk::Orientation::Horizontal => (least, widest(false)),
                _ => {
                    let high = self.places(w, if other < 0 { i32::MAX / 2 } else { other.max(least) }).1;
                    (high, high)
                }
            };
            (least, best, -1, -1)
        }

        fn allocate(&self, w: &gtk::Widget, wide: i32, _: i32, _: i32) {
            let turned = w.direction() == gtk::TextDirection::Rtl;
            for (c, r) in self.places(w, wide).0 {
                let x = if turned { wide - r.x() - r.width() } else { r.x() };
                c.size_allocate(&gdk::Rectangle::new(x, r.y(), r.width(), r.height()), -1);
            }
        }
    }
}

glib::wrapper! {
    pub struct Lines(ObjectSubclass<imp::Lines>) @extends gtk::LayoutManager;
}

fn wrap() -> gtk::Box {
    let b = gtk::Box::builder().visible(false).build();
    b.set_layout_manager(Some(glib::Object::new::<Lines>()));
    b
}

fn label(tag: &str) -> gtk::Label {
    gtk::Label::builder().label(tag).ellipsize(pango::EllipsizeMode::End).max_width_chars(28).build()
}

/// For the details of a file or folder. `picture`: also what is seen in it.
pub fn group(path: &Path, picture: bool) -> adw::PreferencesGroup {
    let entry = adw::EntryRow::builder().title("Add a Tag").build();
    let add = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("Add").valign(gtk::Align::Center).sensitive(false).css_classes(["flat", "circular"]).build();
    entry.add_suffix(&add);
    let says = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["dim-label", "caption"]).build();
    let all = gtk::Button::builder().css_classes(["flat"]).halign(gtk::Align::Start).visible(false).build();
    let t = Rc::new(Tags { path: path.into(), entry, own: wrap(), seen: wrap(), says, all, looking: Default::default() });
    let group = adw::PreferencesGroup::builder().title("Tags").description(if picture { "Search finds the picture by these words" } else { "Search finds it by these words" }).build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    list.append(&t.entry);
    let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    page.append(&list);
    for w in [t.own.upcast_ref::<gtk::Widget>(), t.says.upcast_ref(), t.seen.upcast_ref(), t.all.upcast_ref()] {
        page.append(w);
    }
    group.add(&page);
    t.show_own(search::own_tags(path));
    let weak = Rc::downgrade(&t);
    t.entry.connect_entry_activated(move |e| {
        let Some(this) = weak.upgrade() else { return };
        if e.text().trim().is_empty() {
            return;
        }
        match search::add_tags(&this.path, &e.text()) {
            Ok(all) => {
                e.set_text("");
                e.remove_css_class("error");
                this.found();
                this.show_own(all);
            }
            Err(error) => this.fail(&error),
        }
        // the next one can be typed at once
        e.grab_focus();
    });
    let entry = t.entry.downgrade();
    add.connect_clicked(move |_| {
        if let Some(e) = entry.upgrade() {
            e.emit_by_name::<()>("entry-activated", &[]);
        }
    });
    t.entry.connect_changed(move |e| {
        e.remove_css_class("error");
        add.set_sensitive(!e.text().trim().is_empty());
    });
    t.found();
    if picture {
        t.look();
    }
    // it is there as long as the group is
    let hold = std::cell::Cell::new(Some(t));
    group.connect_destroy(move |_| drop(hold.take()));
    group
}

impl Tags {
    fn fail(&self, e: &std::io::Error) {
        self.entry.add_css_class("error");
        let why = match e.kind() {
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => "You cannot change this.".into(),
            std::io::ErrorKind::Unsupported => "This disk cannot keep tags.".into(),
            std::io::ErrorKind::NotFound => "It is not there any more.".into(),
            _ => format!("The tag cannot be kept: {e}"),
        };
        self.says.set_label(&why);
        self.says.set_visible(true);
    }

    fn show_own(self: &Rc<Self>, tags: Vec<String>) {
        while let Some(c) = self.own.first_child() {
            self.own.remove(&c);
        }
        self.own.set_visible(!tags.is_empty());
        for tag in tags {
            let one = gtk::Box::builder().spacing(2).css_classes(["tag", "own"]).build();
            one.append(&label(&tag));
            let away = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text("Remove").valign(gtk::Align::Center).css_classes(["flat", "circular"]).build();
            away.update_property(&[gtk::accessible::Property::Label(&format!("Remove {tag}"))]);
            let weak = Rc::downgrade(self);
            away.connect_clicked(move |_| {
                let Some(t) = weak.upgrade() else { return };
                match search::remove_tag(&t.path, &tag) {
                    Ok(all) => {
                        t.entry.grab_focus();
                        t.show_own(all);
                    }
                    Err(e) => t.fail(&e),
                }
            });
            one.append(&away);
            self.own.append(&one);
        }
    }

    /// What there is to say about the words below it.
    fn found(&self) {
        self.says.set_visible(self.looking.get() || self.seen.is_visible());
        self.says.set_label(if self.looking.get() { "Looking at the picture…" } else { "Seen in the picture" });
    }

    fn look(self: &Rc<Self>) {
        self.looking.set(search::available());
        self.found();
        let (weak, path) = (Rc::downgrade(self), self.path.clone());
        glib::spawn_future_local(async move {
            let seen = gio::spawn_blocking(move || search::seen_tags(&path)).await.unwrap_or_default();
            let Some(t) = weak.upgrade() else { return };
            t.looking.set(false);
            t.seen.set_visible(!seen.is_empty());
            if !t.entry.has_css_class("error") {
                t.found();
            }
            for tag in seen.iter().take(FEW) {
                t.show_seen(tag);
            }
            if seen.len() > FEW {
                t.all.set_label(&format!("Show All {}", seen.len()));
                t.all.set_visible(true);
                let weak = Rc::downgrade(&t);
                t.all.connect_clicked(move |b| {
                    if let Some(t) = weak.upgrade() {
                        b.set_visible(false);
                        seen.iter().skip(FEW).for_each(|tag| t.show_seen(tag));
                    }
                });
            }
        });
    }

    fn show_seen(&self, tag: &str) {
        let l = label(tag);
        l.add_css_class("tag");
        self.seen.append(&l);
    }
}
