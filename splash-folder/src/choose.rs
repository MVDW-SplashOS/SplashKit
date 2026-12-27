//! Where a color and an icon are chosen; every click changes the folder.

use crate::{explain, Folder, Look, Mark, COLORS, ICONS};
use adw::prelude::*;
use gtk::gio;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

const COLUMNS: i32 = 8;

struct Choice {
    folders: Vec<PathBuf>,
    /// of the first one, that is shown
    icon: Option<gio::Icon>,
    image: gtk::Image,
    problem: gtk::Label,
    colors: Vec<(Option<&'static str>, gtk::ToggleButton)>,
    marks: Vec<(Option<&'static str>, gtk::ToggleButton)>,
    emoji: gtk::MenuButton,
    reset: gtk::Button,
    /// the buttons follow, nobody pressed them
    showing: Cell<bool>,
}

impl Choice {
    /// The others keep what is not changed.
    fn change(&self, f: impl Fn(&mut Look)) {
        let mut failed = None;
        for p in &self.folders {
            let mut look = Look::read(p);
            f(&mut look);
            if let Err(e) = look.write(p) {
                failed.get_or_insert(e);
            }
        }
        self.problem.set_label(&failed.as_ref().map(explain).unwrap_or_default());
        self.problem.set_visible(failed.is_some());
        self.show();
    }

    fn show(&self) {
        self.showing.set(true);
        let look = Look::read(&self.folders[0]);
        self.image.set_paintable(Some(&Folder::new(&look, self.icon.clone(), &self.image)));
        self.colors.iter().for_each(|(c, b)| b.set_active(*c == look.color));
        let (icon, emoji) = match &look.mark {
            Some(Mark::Icon(i)) => (Some(*i), None),
            Some(Mark::Emoji(e)) => (None, Some(e.as_str())),
            None => (None, None),
        };
        self.marks.iter().for_each(|(m, b)| b.set_active(emoji.is_none() && *m == icon));
        self.emoji.set_label(&emoji.map_or("_Emoji…".into(), |e| format!("{e}  Other _Emoji…")));
        self.reset.set_sensitive(self.folders.iter().any(|p| !Look::read(p).is_plain()));
        self.showing.set(false);
    }
}

/// Ask how these folders should look. `done`: the dialog has closed.
pub fn customize(parent: &impl IsA<gtk::Widget>, folders: Vec<PathBuf>, done: impl Fn() + 'static) {
    let Some(first) = folders.first() else { return };
    let icon = gio::File::for_path(first).query_info("standard::icon", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok().and_then(|i| i.icon());
    let title = match folders.as_slice() {
        [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        many => format!("{} Folders", many.len()),
    };
    let button = |class: &str, name: &str| {
        let b = gtk::ToggleButton::builder().css_classes([class]).tooltip_text(name).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        b.update_property(&[gtk::accessible::Property::Label(name)]);
        b
    };
    let grid = |space: i32| gtk::Grid::builder().row_spacing(space).column_spacing(space).halign(gtk::Align::Center).build();
    let heading = |text: &str| gtk::Label::builder().label(text).xalign(0.0).css_classes(["heading"]).build();

    let swatches = grid(12);
    let plain = [(None, "Standard Color", "plain")].into_iter();
    let colors: Vec<_> = plain
        .chain(COLORS.iter().map(|(c, name, _)| (Some(*c), *name, *c)))
        .enumerate()
        .map(|(i, (c, name, class))| {
            let b = button("folder-color", name);
            b.add_css_class(class);
            // seven and six
            swatches.attach(&b, i as i32 % 7, i as i32 / 7, 1, 1);
            (c, b)
        })
        .collect();

    let pictures = grid(4);
    let theme = gtk::IconTheme::for_display(&WidgetExt::display(parent));
    let there = ICONS.iter().filter(|(.., icon)| theme.has_icon(&format!("{icon}-symbolic")));
    let marks: Vec<_> = [(None, "No Icon", "action-unavailable")]
        .into_iter()
        .chain(there.map(|(i, name, icon)| (Some(*i), *name, *icon)))
        .enumerate()
        .map(|(i, (m, name, icon))| {
            let b = button("folder-icon", name);
            b.add_css_class("flat");
            b.add_css_class("circular");
            b.set_child(Some(&gtk::Image::builder().icon_name(format!("{icon}-symbolic")).pixel_size(20).build()));
            pictures.attach(&b, i as i32 % COLUMNS, i as i32 / COLUMNS, 1, 1);
            (m, b)
        })
        .collect();
    let chooser = gtk::EmojiChooser::new();
    let emoji = gtk::MenuButton::builder().use_underline(true).popover(&chooser).css_classes(["flat"]).build();
    // in sight without scrolling
    let icons = heading("Icon");
    icons.set_hexpand(true);
    let icon_head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    icon_head.append(&icons);
    icon_head.append(&emoji);

    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_bottom(18).margin_start(18).margin_end(18).build();
    let image = gtk::Image::builder().pixel_size(112).build();
    let name = gtk::Label::builder().label(&title).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["title-3"]).build();
    let problem = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["error"]).visible(false).build();
    let reset = gtk::Button::builder().label("_Reset").use_underline(true).tooltip_text("Back to the standard folder").build();
    let parts: [&gtk::Widget; 7] = [image.upcast_ref(), name.upcast_ref(), problem.upcast_ref(), &heading("Color").upcast(), swatches.upcast_ref(), icon_head.upcast_ref(), pictures.upcast_ref()];
    parts.iter().for_each(|w| column.append(*w));
    let head = adw::HeaderBar::new();
    head.pack_start(&reset);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&head);
    view.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(&column).build()));
    let d = adw::Dialog::builder().title("Color and Icon").content_width(400).child(&view).build();

    let c = Rc::new(Choice { folders, icon, image, problem, colors, marks, emoji, reset, showing: Cell::new(false) });
    c.show();
    for (color, b) in &c.colors {
        let (me, color) = (Rc::downgrade(&c), *color);
        b.connect_toggled(move |_| {
            // also when it was chosen already: one always is
            if let Some(c) = me.upgrade().filter(|c| !c.showing.get()) {
                c.change(|l| l.color = color);
            }
        });
    }
    for (mark, b) in &c.marks {
        let (me, mark) = (Rc::downgrade(&c), *mark);
        b.connect_toggled(move |_| {
            if let Some(c) = me.upgrade().filter(|c| !c.showing.get()) {
                c.change(|l| l.mark = mark.map(Mark::Icon));
            }
        });
    }
    let me = Rc::downgrade(&c);
    chooser.connect_emoji_picked(move |_, e| {
        if let Some(c) = me.upgrade() {
            c.change(|l| l.mark = Some(Mark::Emoji(e.into())));
        }
    });
    let me = Rc::downgrade(&c);
    c.reset.connect_clicked(move |_| {
        if let Some(c) = me.upgrade() {
            c.change(|l| *l = Look::default());
        }
    });
    let keep = RefCell::new(Some(c));
    d.connect_closed(move |_| {
        keep.take();
        done();
    });
    d.present(Some(parent));
}
