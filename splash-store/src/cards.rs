//! What an app looks like in a list: its icon, two lines and its button.

use crate::catalog::{App, Kind};
use crate::images;
use crate::shop::{News, Shelves, Shop, State};
use adw::prelude::*;
use gtk::{gdk, glib, pango};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::f64::consts::PI;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).css_classes(classes.iter().map(|c| c.to_string()).collect::<Vec<_>>()).build()
}

/// The button of one app: Get, a ring while it works, Open.
pub struct Getter {
    pub widget: gtk::Stack,
    pub button: gtk::Button,
    pub stop: gtk::Button,
    ring: gtk::DrawingArea,
    part: Rc<Cell<Option<f64>>>,
    id: RefCell<String>,
    shop: Rc<dyn Shop>,
}

impl Getter {
    pub fn new(shop: &Rc<dyn Shop>) -> Rc<Getter> {
        let button = gtk::Button::builder().css_classes(["pill-small"]).valign(gtk::Align::Center).halign(gtk::Align::End).build();
        let part: Rc<Cell<Option<f64>>> = Rc::default();
        let ring = gtk::DrawingArea::builder().content_width(30).content_height(30).build();
        let p = part.clone();
        ring.set_draw_func(move |w, c, width, height| {
            let (x, y, r) = (width as f64 / 2.0, height as f64 / 2.0, width.min(height) as f64 / 2.0 - 2.0);
            let color = w.color();
            let set = |a: f32| c.set_source_rgba(color.red() as f64, color.green() as f64, color.blue() as f64, (color.alpha() * a) as f64);
            c.set_line_width(3.0);
            set(0.2);
            c.arc(x, y, r, 0.0, 2.0 * PI);
            let _ = c.stroke();
            set(1.0);
            c.arc(x, y, r, -PI / 2.0, -PI / 2.0 + 2.0 * PI * p.get().unwrap_or(0.0));
            let _ = c.stroke();
        });
        let inside = gtk::Overlay::builder().child(&ring).build();
        inside.add_overlay(&gtk::Image::builder().icon_name("media-playback-stop-symbolic").pixel_size(12).halign(gtk::Align::Center).valign(gtk::Align::Center).build());
        let stop = gtk::Button::builder().child(&inside).css_classes(["flat", "circular", "ring"]).tooltip_text("Stop").valign(gtk::Align::Center).halign(gtk::Align::End).build();
        let widget = gtk::Stack::builder().hhomogeneous(false).transition_type(gtk::StackTransitionType::Crossfade).valign(gtk::Align::Center).build();
        widget.add_child(&button);
        widget.add_child(&stop);
        let g = Rc::new(Getter { widget, button, stop, ring, part, id: RefCell::default(), shop: shop.clone() });
        for b in [&g.button, &g.stop] {
            let me = Rc::downgrade(&g);
            b.connect_clicked(move |_| {
                if let Some(g) = me.upgrade() {
                    let id = g.id.borrow().clone();
                    g.shop.press(&id);
                }
            });
        }
        // the widget keeps it, and the shop asks the widget
        let me = g.clone();
        shop.watch(&g.widget, move |_, id| {
            if id.is_empty() || *me.id.borrow() == id {
                me.show();
            }
        });
        g
    }

    pub fn set(&self, id: &str) {
        self.id.replace(id.into());
        self.show();
    }

    fn show(&self) {
        let id = self.id.borrow().clone();
        if id.is_empty() {
            return;
        }
        let state = self.shop.state(&id);
        if let State::Busy(p) = state {
            self.part.set(p);
            self.ring.queue_draw();
            self.stop.set_tooltip_text(Some(&match p {
                Some(p) => format!("{} % – Stop", (p * 100.0) as i32),
                None => "Waiting – Stop".into(),
            }));
            self.widget.set_visible_child(&self.stop);
            return;
        }
        self.button.set_label(match state {
            State::Update => "Update",
            State::Open => "Open",
            State::Offloaded => "Download",
            _ => "Get",
        });
        let name = self.shop.app(&id).map(|a| a.name.clone()).unwrap_or_default();
        self.button.update_property(&[gtk::accessible::Property::Label(&format!("{} {name}", self.button.label().unwrap_or_default()))]);
        self.widget.set_visible_child(&self.button);
    }
}

/// An app in a grid. The grid uses it again for another one.
pub struct Tile {
    pub widget: gtk::Box,
    icon: gtk::Image,
    name: gtk::Label,
    sign: gtk::Image,
    summary: gtk::Label,
    rating: gtk::Label,
    getter: Rc<Getter>,
    shop: Rc<dyn Shop>,
    small: bool,
}

impl Tile {
    pub fn new(shop: &Rc<dyn Shop>) -> Rc<Tile> {
        Tile::sized(shop, false)
    }

    /// `small`: under a picture, or in a chart.
    pub fn sized(shop: &Rc<dyn Shop>, small: bool) -> Rc<Tile> {
        let icon = gtk::Image::builder().pixel_size(if small { 48 } else { 64 }).build();
        let name = label("", &["heading"]);
        name.set_ellipsize(pango::EllipsizeMode::End);
        let sign = gtk::Image::builder().pixel_size(14).visible(false).build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&name);
        top.append(&sign);
        let summary = label("", &["dim-label", "caption"]);
        summary.set_ellipsize(pango::EllipsizeMode::End);
        summary.set_lines(if small { 1 } else { 2 });
        summary.set_wrap(true);
        let rating = label("", &["dim-label", "caption", "numeric"]);
        let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).valign(gtk::Align::Center).build();
        words.append(&top);
        words.append(&summary);
        words.append(&rating);
        let getter = Getter::new(shop);
        let widget = gtk::Box::builder().spacing(12).css_classes(["tile"]).height_request(if small { 60 } else { 88 }).build();
        widget.append(&icon);
        widget.append(&words);
        widget.append(&getter.widget);
        Rc::new(Tile { widget, icon, name, sign, summary, rating, getter, shop: shop.clone(), small })
    }

    pub fn show(&self, a: &App) {
        images::icon(&self.icon, a.icon(64 * self.icon.scale_factor()));
        self.name.set_label(&a.name);
        self.summary.set_label(&a.summary);
        let (icon, tip) = sign(a);
        self.sign.set_visible(icon.is_some());
        self.sign.set_icon_name(icon);
        self.sign.set_tooltip_text(tip.as_deref());
        let r = self.shop.front.borrow().ratings.get(&a.id).copied();
        self.rating.set_visible(r.is_some() && !self.small);
        if let Some((stars, _)) = r {
            self.rating.set_label(&format!("★ {stars:.1}"));
        }
        self.getter.set(&a.id);
    }
}

/// What is said next to the name.
pub fn sign(a: &App) -> (Option<&'static str>, Option<String>) {
    match a.kind {
        Kind::Own => (Some("starred-symbolic"), Some("Made for SplashOS".into())),
        Kind::Changed => (Some("document-edit-symbolic"), Some(format!("Changed by SplashOS: {}", a.note))),
        Kind::Upstream if a.verified => (Some("object-select-symbolic"), Some("From its own developer".into())),
        _ => (None, None),
    }
}

pub type All = Option<Box<dyn Fn()>>;

fn titled(title: &str, all: All) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let t = label(title, &["title-2"]);
    t.set_hexpand(true);
    t.set_margin_start(12);
    head.append(&t);
    if let Some(all) = all {
        let more = gtk::Button::builder().label("See All").css_classes(["flat"]).build();
        more.update_property(&[gtk::accessible::Property::Label(&format!("See all of {title}"))]);
        more.connect_clicked(move |_| all());
        head.append(&more);
    }
    b.append(&head);
    b
}

/// Things side by side under a title, further than the window goes: two
/// buttons, a finger or the wheel bring the rest.
pub fn strip(title: &str, all: All, space: i32, things: &[gtk::Widget]) -> gtk::Box {
    let b = titled(title, all);
    let row = gtk::Box::builder().spacing(space).css_classes(["strip"]).build();
    things.iter().for_each(|t| row.append(t));
    b.append(&sideways(&row));
    b
}

/// What is wider than the window, with a button at each side that has more.
pub fn sideways(row: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let view = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).child(row).build();
    // up and down is for the page it is on
    for c in view.observe_controllers().iter::<glib::Object>().flatten().filter_map(|c| c.downcast::<gtk::EventControllerScroll>().ok()) {
        c.set_flags(gtk::EventControllerScrollFlags::HORIZONTAL | gtk::EventControllerScrollFlags::KINETIC);
    }
    let over = gtk::Overlay::builder().child(&view).build();
    let at = view.hadjustment();
    for (icon, tip, way, side) in [("go-previous-symbolic", "Back", -1.0, gtk::Align::Start), ("go-next-symbolic", "More", 1.0, gtk::Align::End)] {
        let go = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["circular", "osd", "strip-go"]).halign(side).valign(gtk::Align::Center).margin_start(6).margin_end(6).visible(false).build();
        let w = go.downgrade();
        let show = move |a: &gtk::Adjustment| {
            let more = if way < 0.0 { a.value() > a.lower() + 1.0 } else { a.value() + a.page_size() < a.upper() - 1.0 };
            if let Some(w) = w.upgrade().filter(|w| w.is_visible() != more) {
                // not while the row is being laid out
                glib::idle_add_local_once(move || w.set_visible(more));
            }
        };
        at.connect_changed(show.clone());
        at.connect_value_changed(show);
        let v = view.downgrade();
        go.connect_clicked(move |_| {
            let Some(v) = v.upgrade() else { return };
            let a = v.hadjustment();
            let to = (a.value() + way * a.page_size() * 0.85).clamp(a.lower(), (a.upper() - a.page_size()).max(a.lower()));
            let a2 = a.clone();
            adw::TimedAnimation::new(&v, a.value(), to, 350, adw::CallbackAnimationTarget::new(move |x| a2.set_value(x))).play();
        });
        over.add_overlay(&go);
    }
    over
}

/// A picture that comes from the web, at a fixed size. `inside` is over it.
pub fn frame(size: (i32, i32), urls: impl Future<Output = Vec<String>> + 'static, inside: Option<gtk::Widget>, otherwise: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let p = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).build();
    let stack = gtk::Stack::builder().css_classes(["shot"]).overflow(gtk::Overflow::Hidden).transition_type(gtk::StackTransitionType::Crossfade).width_request(size.0).height_request(size.1).build();
    stack.add_named(otherwise, Some("none"));
    stack.add_named(&p, Some("picture"));
    let s = stack.downgrade();
    images::first(&p, urls, move |ok| {
        if let Some(s) = s.upgrade().filter(|_| ok) {
            s.set_visible_child_name("picture");
        }
    });
    let o = gtk::Overlay::builder().child(&stack).build();
    if let Some(i) = inside {
        o.add_overlay(&i);
    }
    o
}

/// An app with a picture of it: what it looks like says more than its icon.
/// `film`: the picture is that of a video, and pressing it does this.
pub fn show(shop: &Rc<dyn Shop>, a: &Arc<App>, open: &Rc<dyn Fn(&str)>, film: Option<(Vec<String>, Box<dyn Fn(&gtk::Button)>)>) -> gtk::Widget {
    let (w, h) = (300, 188);
    let icon = gtk::Image::builder().pixel_size(96).build();
    images::icon(&icon, a.icon(128));
    let none = adw::Bin::builder().child(&icon).build();
    tint(&none, &color(a).unwrap_or("#77767b".into()));
    let (posters, press) = film.unzip();
    let sign = press.is_some().then(|| crate::video::badge(24).upcast());
    let (app, langs) = (a.clone(), shop.langs.clone());
    let picture = frame((w, h), async move {
        match posters.filter(|p| !p.is_empty()) {
            Some(p) => p,
            None => app.read(&langs).await.picture(2 * w).into_iter().collect(),
        }
    }, sign, &none);
    let words = if press.is_some() { format!("Watch {}", a.name) } else { format!("{}: {}", a.name, a.summary) };
    let b = gtk::Button::builder().child(&picture).css_classes(["flat", "shot-button"]).build();
    b.update_property(&[gtk::accessible::Property::Label(&words)]);
    let t = Tile::sized(shop, true);
    t.show(a);
    let (id, o) = (a.id.clone(), open.clone());
    b.connect_clicked(move |b| match &press {
        Some(p) => p(b),
        None => o(&id),
    });
    let click = gtk::GestureClick::new();
    let (id, o) = (a.id.clone(), open.clone());
    click.connect_released(move |_, _, _, _| o(&id));
    t.widget.add_controller(click);
    let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).width_request(w).hexpand(false).build();
    all.append(&b);
    all.append(&t.widget);
    all.upcast()
}

/// The best of a chart with their numbers, three under each other.
pub fn chart(shop: &Rc<dyn Shop>, apps: &[Arc<App>], open: &Rc<dyn Fn(&str)>) -> Vec<gtk::Widget> {
    let column = |(n, part): (usize, &[Arc<App>])| {
        let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["chart"]).width_request(320).valign(gtk::Align::Start).build();
        for (i, a) in part.iter().enumerate() {
            let t = Tile::sized(shop, true);
            t.show(a);
            t.widget.set_hexpand(true);
            let number = gtk::Label::builder().label(format!("{}", n * 3 + i + 1)).css_classes(["chart-number", "numeric"]).width_chars(2).build();
            let row = gtk::Box::builder().spacing(12).build();
            row.append(&number);
            row.append(&t.widget);
            let r = gtk::ListBoxRow::builder().child(&row).build();
            r.update_property(&[gtk::accessible::Property::Label(&format!("{}: {}: {}", n * 3 + i + 1, a.name, a.summary))]);
            l.append(&r);
        }
        let ids: Vec<String> = part.iter().map(|a| a.id.clone()).collect();
        let open = open.clone();
        l.connect_row_activated(move |_, r| {
            if let Some(id) = ids.get(r.index() as usize) {
                open(id);
            }
        });
        l.upcast()
    };
    apps.chunks(3).enumerate().map(column).collect()
}

/// A few apps under a title. "See All" when there are more.
pub fn shelf(shop: &Rc<dyn Shop>, title: &str, apps: &[Arc<App>], most: usize, open: Rc<dyn Fn(&str)>, all: All) -> gtk::Box {
    let b = titled(title, all.filter(|_| apps.len() > most));
    b.append(&flow(shop, &apps[..apps.len().min(most)], open));
    b
}

/// Apps side by side, as many as fit. For a few; many are a grid.
pub fn flow(shop: &Rc<dyn Shop>, apps: &[Arc<App>], open: Rc<dyn Fn(&str)>) -> gtk::FlowBox {
    let f = gtk::FlowBox::builder().homogeneous(true).min_children_per_line(1).max_children_per_line(3).selection_mode(gtk::SelectionMode::None).row_spacing(0).column_spacing(6).css_classes(["shelf"]).build();
    let ids: Vec<String> = apps.iter().map(|a| a.id.clone()).collect();
    for a in apps {
        let t = Tile::new(shop);
        t.widget.set_width_request(250);
        t.show(a);
        f.insert(&t.widget, -1);
        if let Some(c) = t.widget.parent() {
            c.update_property(&[gtk::accessible::Property::Label(&format!("{}: {}", a.name, a.summary))]);
        }
    }
    f.connect_child_activated(move |_, c| {
        if let Some(id) = ids.get(c.index() as usize) {
            open(id);
        }
    });
    f
}

thread_local! {
    static TINTS: RefCell<HashSet<String>> = RefCell::default();
}

/// Paints a widget in a colour of the app's, with words that can be read on it.
pub fn tint(w: &impl IsA<gtk::Widget>, color: &str) {
    let Ok(c) = gdk::RGBA::parse(color) else { return };
    let class = format!("tint-{}", color.trim_start_matches('#').to_lowercase());
    if !class[5..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    if TINTS.with_borrow_mut(|t| t.insert(class.clone())) {
        let text = if light(&c) { "rgb(0 0 0 / 0.85)" } else { "white" };
        splash_ui::style(&format!(".{class} {{ background: {color}; color: {text}; }}"));
    }
    w.as_ref().add_css_class(&class);
}

fn light(c: &gdk::RGBA) -> bool {
    let l = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(c.red()) + 0.7152 * l(c.green()) + 0.0722 * l(c.blue()) > 0.36
}

/// The app's colour for how the desktop looks now.
pub fn color(a: &App) -> Option<String> {
    let dark = adw::StyleManager::default().is_dark();
    let [l, d] = &a.colors;
    if dark { d.clone().or(l.clone()) } else { l.clone().or(d.clone()) }
}

/// Runs when what is here changes, not at every percent.
pub fn on_local(shop: &Shelves, w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    shop.watch(w, move |n, _| {
        if n != News::Progress {
            f();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable() {
        for (c, l) in [("#ffffff", true), ("#ffcc00", true), ("#1c71d8", false), ("#000000", false)] {
            assert_eq!(light(&gdk::RGBA::parse(c).unwrap()), l, "{c}");
        }
    }
}
