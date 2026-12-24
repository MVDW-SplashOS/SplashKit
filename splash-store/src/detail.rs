//! The page of one app.

use crate::cards::{color, frame, label, on_local, shelf, sideways, tint, Getter};
use crate::catalog::{App, Block, Details, Kind, Release, Shot};
use crate::fold::Fold;
use crate::front::{self, Review};
use crate::safety::{self, Level};
use crate::shop::{Later, Shop, State};
use crate::video::{self, Play, Video};
use crate::{discover, grid, images};
use adw::prelude::*;
use gtk::{glib, pango};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

pub fn bytes(n: u64) -> String {
    glib::format_size(n).into()
}

pub fn date(t: i64) -> String {
    glib::DateTime::from_unix_local(t).and_then(|d| d.format("%-d %B %Y")).map(String::from).unwrap_or_default()
}

fn column(space: i32) -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(space).build()
}

fn text(blocks: &[Block]) -> gtk::Box {
    let b = column(8);
    for x in blocks {
        let (m, item) = match x {
            Block::Text(t) => (t, false),
            Block::Item(t) => (t, true),
        };
        let l = gtk::Label::builder().label(m).use_markup(true).wrap(true).wrap_mode(pango::WrapMode::WordChar).xalign(0.0).selectable(true).margin_start(if item { 12 } else { 0 }).build();
        // the keyboard goes past text to what can be pressed
        l.set_can_focus(false);
        b.append(&l);
    }
    b
}

/// Long text, folded in until somebody wants all of it.
fn folded(child: &impl IsA<gtk::Widget>, height: i32) -> gtk::Box {
    let b = column(6);
    let fold = Fold::new(child, height);
    let more = gtk::Button::builder().label("Show More").css_classes(["flat"]).halign(gtk::Align::Start).visible(false).build();
    b.append(&fold);
    b.append(&more);
    // whether there is more is only known once it has its width
    let m = more.clone();
    fold.connect_cut(move |cut| {
        let m = m.clone();
        glib::idle_add_local_once(move || m.set_visible(cut || m.label().is_some_and(|l| l == "Show Less")));
    });
    more.connect_clicked(move |m| m.set_label(if fold.toggle() { "Show Less" } else { "Show More" }));
    b
}

fn section(title: &str) -> gtk::Box {
    let b = column(12);
    b.append(&label(title, &["title-2"]));
    b
}

fn head(shop: &Rc<dyn Shop>, a: &Arc<App>) -> gtk::Widget {
    let icon = gtk::Image::builder().valign(gtk::Align::Center).css_classes(["hero-icon", "big"]).build();
    images::icon(&icon, a.icon(128));
    let name = label(&a.name, &["hero-title"]);
    name.set_wrap(true);
    let by = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if !a.developer.is_empty() {
        let d = label(&a.developer, &["body"]);
        d.set_ellipsize(pango::EllipsizeMode::End);
        by.append(&d);
    }
    if a.verified {
        by.append(&gtk::Image::builder().icon_name("object-select-symbolic").tooltip_text("The developer is who they say they are").build());
    }
    let summary = label(&a.summary, &["body"]);
    summary.set_wrap(true);

    let getter = Getter::new(shop);
    getter.button.add_css_class("large");
    getter.widget.set_halign(gtk::Align::Start);
    getter.set(&a.id);
    let open = gtk::Button::builder().label("Open").css_classes(["pill-small", "large"]).valign(gtk::Align::Center).build();
    let trash = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text("Uninstall").css_classes(["circular", "on-color"]).valign(gtk::Align::Center).build();
    let (s, id) = (shop.clone(), a.id.clone());
    open.connect_clicked(move |_| s.open(&id));
    let (s, id) = (shop.clone(), a.id.clone());
    trash.connect_clicked(move |b| s.remove(&id, b.upcast_ref()));
    let buttons = gtk::Box::builder().spacing(10).margin_top(8).build();
    buttons.append(&getter.widget);
    buttons.append(&open);
    buttons.append(&trash);
    let (s, id, o, t) = (shop.clone(), a.id.clone(), open.clone(), trash.clone());
    let show = move || {
        let state = s.state(&id);
        // an app that can be updated can be opened too
        o.set_visible(state == State::Update);
        t.set_visible(matches!(state, State::Update | State::Open | State::Offloaded));
    };
    show();
    shop.watch(&buttons, move |_, _| show());

    let words = column(4);
    words.set_valign(gtk::Align::Center);
    words.set_hexpand(true);
    words.append(&name);
    words.append(&by);
    words.append(&summary);
    words.append(&buttons);
    let h = gtk::Box::builder().spacing(24).css_classes(["detail-head"]).build();
    h.append(&icon);
    h.append(&words);
    if let Some(c) = color(a) {
        tint(&h, &c);
        h.add_css_class("tinted");
    }
    h.upcast()
}

/// A few facts in a row, as on a label.
struct Fact {
    widget: gtk::Box,
    value: gtk::Label,
    below: gtk::Label,
}

fn fact(row: &gtk::FlowBox, title: &str, value: &str, below: &str) -> Fact {
    let widget = column(3);
    let make = |t: &str, c: &[&str]| {
        let l = label(t, c);
        l.set_xalign(0.5);
        l.set_ellipsize(pango::EllipsizeMode::End);
        l.set_max_width_chars(16);
        widget.append(&l);
        l
    };
    make(&title.to_uppercase(), &["caption-heading", "dim-label"]);
    let v = make(value, &["title-3"]);
    let b = make(below, &["caption", "dim-label"]);
    row.insert(&widget, -1);
    if let Some(c) = widget.parent() {
        c.set_focusable(false);
    }
    Fact { widget, value: v, below: b }
}

fn stars(n: f64) -> String {
    let full = n.round().clamp(0.0, 5.0) as usize;
    "★".repeat(full) + &"☆".repeat(5 - full)
}

pub fn page(shop: &Rc<dyn Shop>, a: &Arc<App>, open: &Rc<dyn Fn(&str)>) -> gtk::Widget {
    let b = column(30);
    b.add_css_class("page");
    b.append(&head(shop, a));
    match a.details(&shop.langs) {
        Some(d) => fill(&b, shop, a, open, d),
        None => {
            let wait = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).halign(gtk::Align::Center).build();
            b.append(&wait);
            let (weak, shop, a, open) = (b.downgrade(), shop.clone(), a.clone(), open.clone());
            glib::spawn_future_local(async move {
                let d = a.read(&shop.langs).await;
                if let Some(b) = weak.upgrade() {
                    b.remove(&wait);
                    fill(&b, &shop, &a, &open, d);
                }
            });
        }
    }
    discover::scroller(&b, 940)
}

/// Everything under the head.
fn fill(b: &gtk::Box, shop: &Rc<dyn Shop>, a: &Arc<App>, open: &Rc<dyn Fn(&str)>, d: Details) {

    if a.kind != Kind::Upstream {
        let own = a.kind == Kind::Own;
        let row = adw::ActionRow::builder()
            .title(if own { "Made for SplashOS" } else { "Changed by SplashOS" })
            .subtitle(glib::markup_escape_text(if own { "You only find this app here" } else { &a.note }))
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(if own { "starred-symbolic" } else { "document-edit-symbolic" }));
        let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        l.append(&row);
        b.append(&l);
    }

    if a.terminal {
        let (title, words) = shop.command(a);
        let row = adw::ActionRow::builder().title(title).subtitle(glib::markup_escape_text(&words)).subtitle_selectable(true).css_classes(["property", "commands"]).build();
        row.add_prefix(&gtk::Image::from_icon_name("utilities-terminal-symbolic"));
        let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        l.append(&row);
        b.append(&l);
    }

    let facts = gtk::FlowBox::builder().homogeneous(true).selection_mode(gtk::SelectionMode::None).min_children_per_line(2).max_children_per_line(6).row_spacing(12).css_classes(["facts"]).build();
    let rating = shop.front.borrow().ratings.get(&a.id).copied();
    if let Some((avg, n)) = rating {
        fact(&facts, &format!("{n} Ratings"), &format!("{avg:.1}"), &stars(avg));
    }
    let size = fact(&facts, "Download", "–", "");
    match d.age {
        Some(0) => fact(&facts, "Age", "All", "For everyone"),
        Some(n) => fact(&facts, "Age", &format!("{n}+"), "Years old"),
        None => fact(&facts, "Age", "?", "It does not say"),
    };
    let access = fact(&facts, "Access", "–", "");
    fact(&facts, "Licence", if a.free() { "Open" } else { "Closed" }, if a.free() { "Anyone can check it" } else { "Only its maker knows" });
    if !a.version.is_empty() {
        fact(&facts, "Version", &a.version, &if a.released > 0 { date(a.released) } else { String::new() });
    }
    b.append(&facts);

    let films = videos(&**shop, &a.id, &d);
    if !d.shots.is_empty() || !films.is_empty() {
        b.append(&shots(shop, &films, &d.shots));
    }

    if !d.description.is_empty() {
        b.append(&folded(&text(&d.description), 190));
    }

    if let Some(r) = d.releases.first() {
        let s = section("What’s New");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let v = label(&format!("Version {}", r.version), &["dim-label"]);
        v.set_hexpand(true);
        line.append(&v);
        line.append(&label(&if r.date > 0 { date(r.date) } else { String::new() }, &["dim-label"]));
        s.append(&line);
        if !r.notes.is_empty() {
            s.append(&folded(&text(&r.notes), 130));
        }
        if d.releases.len() > 1 {
            let more = gtk::Button::builder().label("Version History").css_classes(["flat"]).halign(gtk::Align::Start).build();
            let all = d.releases.clone();
            more.connect_clicked(move |b| history(&all).present(Some(b)));
            s.append(&more);
        }
        b.append(&s);
    }

    let said = section("Ratings and Reviews");
    said.set_visible(false);
    b.append(&said);
    if let Some(from) = shop.reviews() {
        let (id, version) = (a.id.clone(), a.version.clone());
        let weak = said.downgrade();
        glib::spawn_future_local(async move {
            let r = front::reviews(&from, &id, &version).await;
            if let (Some(said), Ok(r)) = (weak.upgrade(), r) {
                if !r.is_empty() {
                    reviews(&said, rating, &r);
                    said.set_visible(true);
                }
            }
        });
    }

    let rights = adw::PreferencesGroup::builder().title("What It May Do").build();
    rights.set_visible(false);
    b.append(&rights);

    let here = shop.is_computer();
    let addons: Vec<_> = shop.catalog.borrow().addons_of(&a.id).into_iter().cloned().collect();
    if !addons.is_empty() {
        let g = adw::PreferencesGroup::builder().title("Add-Ons").build();
        for x in addons {
            if !here {
                g.add(&adw::ActionRow::builder().title(glib::markup_escape_text(&x.name)).subtitle(glib::markup_escape_text(&x.summary)).build());
                continue;
            }
            let row = adw::SwitchRow::builder().title(glib::markup_escape_text(&x.name)).subtitle(glib::markup_escape_text(&x.summary)).build();
            let quiet = Rc::new(Cell::new(false));
            let (s, r, q, x2, app) = (shop.clone(), row.downgrade(), quiet.clone(), x.clone(), a.id.clone());
            let show = move || {
                if let Some(r) = r.upgrade() {
                    let busy = matches!(s.state(&x2.reference), State::Busy(_));
                    r.set_sensitive(!busy && s.here(&app).is_some());
                    if !busy {
                        q.set(true);
                        r.set_active(s.has_addon(&x2.reference));
                        q.set(false);
                    }
                }
            };
            show();
            shop.watch(&row, move |_, _| show());
            let s = shop.clone();
            row.connect_active_notify(move |r| {
                if !quiet.get() {
                    s.addon(&x, r.is_active());
                }
            });
            g.add(&row);
        }
        b.append(&g);
    }

    let info = adw::PreferencesGroup::builder().title("Information").build();
    let line = |title: &str, value: &str| {
        let r = adw::ActionRow::builder().title(title).subtitle(glib::markup_escape_text(value)).css_classes(["property"]).build();
        r.set_subtitle_selectable(true);
        info.add(&r);
        r
    };
    let disk = line(if here { "Size on This Computer" } else { "Size on a Computer" }, "–");
    line("Licence", if a.license.is_empty() { "Not given" } else { &a.license });
    line("Source", match a.kind {
        Kind::Own => "SplashOS",
        Kind::Changed => "Flathub, changed by SplashOS",
        Kind::Upstream if a.source.remote == "splashos" => "Flathub",
        Kind::Upstream => &a.source.remote,
    });
    line("App ID", &a.id);
    b.append(&info);

    let links = adw::PreferencesGroup::new();
    let mut any = false;
    for (kind, title, icon) in [("homepage", "Website", "web-browser-symbolic"), ("help", "Help", "help-browser-symbolic"), ("bugtracker", "Report a Problem", "dialog-warning-symbolic"), ("donation", "Donate", "emote-love-symbolic"), ("translate", "Translate", "preferences-desktop-locale-symbolic"), ("vcs-browser", "Source Code", "text-x-generic-symbolic")] {
        if let Some(u) = d.urls.get(kind) {
            any = true;
            let r = adw::ActionRow::builder().title(title).subtitle(glib::markup_escape_text(u)).subtitle_lines(1).activatable(true).build();
            r.add_prefix(&gtk::Image::from_icon_name(icon));
            r.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
            let u = u.clone();
            r.connect_activated(move |r| {
                let w = r.root().and_downcast::<gtk::Window>();
                splash_net::open(&u, w.as_ref());
            });
            links.add(&r);
        }
    }
    if any {
        b.append(&links);
    }

    // sizes and rights take a moment to find out
    let (s, app) = (shop.clone(), a.clone());
    let weak = (size.widget.downgrade(), rights.downgrade());
    let (sv, sb, av, ab) = (size.value, size.below, access.value, access.below);
    let filled = Cell::new(false);
    let find = move || {
        let here = s.here(&app.id);
        if let Some(h) = &here {
            disk.set_subtitle(&bytes(h.size));
        }
        if filled.replace(true) {
            return;
        }
        let about: Later<_> = s.about(&app);
        let (weak, sv, sb, av, ab, disk) = (weak.clone(), sv.clone(), sb.clone(), av.clone(), ab.clone(), disk.clone());
        glib::spawn_future_local(async move {
            let (Some(found), Some(_), Some(rights)) = (about.await, weak.0.upgrade(), weak.1.upgrade()) else { return };
            if found.download > 0 {
                sv.set_label(&bytes(found.download));
            }
            if found.disk > 0 {
                sb.set_label(&format!("{} on disk", bytes(found.disk)));
                if here.is_none() {
                    disk.set_subtitle(&bytes(found.disk));
                }
            }
            let all = safety::rights(&found.metadata);
            let (level, word) = safety::verdict(&all);
            let class = |l: Level| match l {
                Level::Fine => "success",
                Level::Note => "accent",
                Level::Wide => "warning",
            };
            av.set_label(word);
            av.add_css_class(class(level));
            ab.set_label("See below");
            for r in all {
                let row = adw::ActionRow::builder().title(&r.title).subtitle(glib::markup_escape_text(&r.detail)).build();
                row.add_prefix(&gtk::Image::builder().icon_name(r.icon).css_classes([class(r.level)]).build());
                rights.add(&row);
            }
            rights.set_visible(true);
        });
    };
    find();
    on_local(shop.shelves(), b, find);

    let mut alike: Vec<_> = grid::CATEGORIES.iter().filter(|c| a.is(c.is)).take(1).flat_map(|_| shop.catalog.borrow().apps.clone()).filter(|x| x.id != a.id).map(|x| (x.categories.iter().filter(|c| a.categories.contains(c)).count(), x)).filter(|x| x.0 > 0).collect();
    alike.sort_by_cached_key(|(n, x)| (std::cmp::Reverse(*n), shop.popularity(&x.id)));
    let alike: Vec<_> = alike.into_iter().take(6).map(|x| x.1).collect();
    if !alike.is_empty() {
        b.append(&shelf(shop, "You Might Also Like", &alike, 6, open.clone(), None));
    }
}

const HIGH: i32 = 340;

/// Ours and its own, each once.
fn videos(shop: &dyn Shop, id: &str, d: &Details) -> Vec<Video> {
    let mut all = shop.front.borrow().videos.get(id).cloned().unwrap_or_default();
    for v in &d.videos {
        if !all.iter().any(|x| x.url == v.url) {
            all.push(v.clone());
        }
    }
    // a video without a picture of its own looks like the app
    for v in all.iter_mut().filter(|v| v.posters.is_empty()) {
        v.posters.extend(d.picture(1200));
    }
    all
}

fn shots(shop: &Rc<dyn Shop>, films: &[Video], all: &[Shot]) -> gtk::Widget {
    let row = gtk::Box::builder().spacing(12).build();
    for (i, v) in films.iter().enumerate() {
        let urls = v.posters.clone();
        let none = gtk::Image::builder().icon_name("video-x-generic-symbolic").pixel_size(48).build();
        let p = frame((HIGH * 16 / 9, HIGH), async move { urls }, Some(video::badge(36).upcast()), &none);
        let button = gtk::Button::builder().child(&p).css_classes(["flat", "shot-button", "video"]).tooltip_text(if v.caption.is_empty() { "Play Video" } else { &v.caption }).build();
        let (s, films, all) = (shop.clone(), films.to_vec(), all.to_vec());
        button.connect_clicked(move |b| large(&s, &films, &all, i, b));
        row.append(&button);
    }
    for (i, s) in all.iter().enumerate() {
        let want = HIGH * 2;
        let (w, h, url) = s.images.iter().find(|i| i.1 >= want).or(s.images.last()).cloned().unwrap_or_default();
        let shape = if w > 0 && h > 0 { w as f64 / h as f64 } else { 1.6 };
        let p = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).alternative_text(&s.caption).height_request(HIGH).width_request((HIGH as f64 * shape).clamp(120.0, 620.0) as i32).build();
        let wait = gtk::Stack::builder().css_classes(["shot"]).overflow(gtk::Overflow::Hidden).build();
        wait.add_named(&gtk::Spinner::builder().spinning(true).halign(gtk::Align::Center).valign(gtk::Align::Center).width_request(32).height_request(32).build(), Some("wait"));
        wait.add_named(&p, Some("picture"));
        wait.add_named(&gtk::Image::builder().icon_name("image-missing-symbolic").pixel_size(48).build(), Some("none"));
        let st = wait.downgrade();
        images::picture(&p, &url, move |ok| {
            if let Some(s) = st.upgrade() {
                s.set_visible_child_name(if ok { "picture" } else { "none" });
            }
        });
        let button = gtk::Button::builder().child(&wait).css_classes(["flat", "shot-button"]).tooltip_text(if s.caption.is_empty() { "View Large" } else { &s.caption }).build();
        let (s, films, list) = (shop.clone(), films.to_vec(), all.to_vec());
        button.connect_clicked(move |b| large(&s, &films, &list, films.len() + i, b));
        row.append(&button);
    }
    let v = sideways(&row);
    v.add_css_class("shots");
    v.upcast()
}

/// The videos and screenshots as large as the window allows. Opened at a
/// video, it plays, or goes to the browser where the pages cannot play one.
pub fn large(shop: &Rc<dyn Shop>, films: &[Video], all: &[Shot], at: usize, over: &impl IsA<gtk::Widget>) {
    let played: Vec<_> = films.iter().filter_map(|v| shop.play(v)).collect();
    if played.len() < films.len() {
        match films.get(at) {
            Some(v) => splash_net::open(&v.url, over.root().and_downcast::<gtk::Window>().as_ref()),
            None => large(shop, &[], all, at - films.len(), over),
        }
        return;
    }
    let c = adw::Carousel::builder().spacing(24).hexpand(true).vexpand(true).build();
    let mut players: Vec<Rc<dyn Play>> = Vec::new();
    for (v, (w, p)) in films.iter().zip(played) {
        players.push(p);
        let b = column(12);
        b.set_hexpand(true);
        b.append(&w);
        b.append(&gtk::Label::builder().label(&v.caption).wrap(true).css_classes(["dim-label"]).margin_bottom(12).visible(!v.caption.is_empty()).build());
        c.append(&b);
    }
    let n = films.len() + all.len();
    for s in all {
        let p = gtk::Picture::builder().content_fit(gtk::ContentFit::ScaleDown).alternative_text(&s.caption).hexpand(true).vexpand(true).build();
        if let Some(i) = s.images.last() {
            images::picture(&p, &i.2, |_| ());
        }
        let b = column(12);
        b.append(&p);
        let l = gtk::Label::builder().label(&s.caption).wrap(true).css_classes(["dim-label"]).margin_bottom(12).visible(!s.caption.is_empty()).build();
        b.append(&l);
        c.append(&b);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    let b = column(6);
    b.append(&c);
    b.append(&adw::CarouselIndicatorDots::builder().carousel(&c).visible(n > 1).build());
    view.set_content(Some(&b));
    let d = adw::Dialog::builder().title(if films.is_empty() { "Screenshots" } else { "Pictures and Videos" }).child(&view).content_width(1100).content_height(760).build();
    let keys = gtk::EventControllerKey::new();
    let me = c.downgrade();
    let ps = players.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(c) = me.upgrade() else { return glib::Propagation::Proceed };
        let (now, n) = (c.position().round() as i32, c.n_pages() as i32);
        if key == gtk::gdk::Key::space {
            if let Some(p) = ps.get(now as usize) {
                p.toggle();
                return glib::Propagation::Stop;
            }
        }
        let to = match key {
            gtk::gdk::Key::Left => now - 1,
            gtk::gdk::Key::Right => now + 1,
            _ => return glib::Propagation::Proceed,
        };
        c.scroll_to(&c.nth_page(to.clamp(0, n - 1) as u32), true);
        glib::Propagation::Stop
    });
    // before the button with the focus takes the space bar
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    d.add_controller(keys);
    let ps = players.clone();
    c.connect_page_changed(move |_, now| {
        // only the one that is looked at makes a sound
        ps.iter().enumerate().filter(|p| p.0 != now as usize).for_each(|p| p.1.pause(true));
    });
    c.connect_map(move |c| {
        let (c, p) = (c.clone(), players.get(at).cloned());
        glib::idle_add_local_once(move || {
            c.scroll_to(&c.nth_page(at as u32), false);
            // it may be closed again already
            if let Some(p) = p.filter(|_| c.is_mapped()) {
                p.start();
            }
        });
    });
    d.present(Some(over));
}

fn history(all: &[Release]) -> adw::Dialog {
    let b = column(18);
    b.add_css_class("page");
    for r in all.iter().take(40) {
        let one = column(6);
        one.append(&label(&format!("Version {}", r.version), &["heading"]));
        if r.date > 0 {
            one.append(&label(&date(r.date), &["dim-label", "caption"]));
        }
        one.append(&text(&r.notes));
        b.append(&one);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&discover::scroller(&b, 560)));
    adw::Dialog::builder().title("Version History").child(&view).content_width(560).content_height(600).build()
}

fn reviews(to: &gtk::Box, rating: Option<(f64, u32)>, all: &[Review]) {
    if let Some((avg, n)) = rating {
        let row = gtk::Box::builder().spacing(24).build();
        let big = column(0);
        big.set_valign(gtk::Align::Center);
        let number = label(&format!("{avg:.1}"), &["rating-number"]);
        number.set_xalign(0.5);
        big.append(&number);
        big.append(&label(&format!("{n} ratings"), &["dim-label", "caption"]));
        row.append(&big);
        let bars = column(2);
        bars.set_hexpand(true);
        bars.set_valign(gtk::Align::Center);
        for s in (1..=5u32).rev() {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let l = label(&"★".repeat(s as usize), &["caption", "dim-label"]);
            l.set_width_chars(8);
            l.set_xalign(1.0);
            line.append(&l);
            let part = all.iter().filter(|r| r.stars == s).count() as f64 / all.len() as f64;
            line.append(&gtk::ProgressBar::builder().fraction(part).hexpand(true).valign(gtk::Align::Center).build());
            bars.append(&line);
        }
        bars.set_tooltip_text(Some("Of the reviews below"));
        row.append(&bars);
        to.append(&row);
    }
    let make = |r: &Review| {
        let c = column(6);
        c.add_css_class("card");
        c.add_css_class("review");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let t = label(&r.title, &["heading"]);
        t.set_hexpand(true);
        t.set_ellipsize(pango::EllipsizeMode::End);
        top.append(&t);
        top.append(&label(&stars(r.stars as f64), &["caption", "accent"]));
        c.append(&top);
        let by: Vec<String> = [r.who.clone(), if r.when > 0 { date(r.when) } else { String::new() }, if r.version.is_empty() { String::new() } else { format!("version {}", r.version) }].into_iter().filter(|x| !x.is_empty()).collect();
        c.append(&label(&by.join(" · "), &["caption", "dim-label"]));
        let l = gtk::Label::builder().label(&r.text).wrap(true).wrap_mode(pango::WrapMode::WordChar).xalign(0.0).build();
        c.append(&folded(&l, 110));
        c
    };
    let list = column(12);
    all.iter().take(3).for_each(|r| list.append(&make(r)));
    to.append(&list);
    if all.len() > 3 {
        let more = gtk::Button::builder().label(format!("Show {} More", all.len() - 3)).css_classes(["flat"]).halign(gtk::Align::Start).build();
        let rest: Vec<_> = all[3..].iter().map(make).collect();
        more.connect_clicked(move |m| {
            rest.iter().for_each(|r| list.append(r));
            m.set_visible(false);
        });
        to.append(&more);
    }
}

/// An app that is here but in no catalogue: only what is known there.
pub fn unknown(shop: &Rc<dyn Shop>, id: &str) -> gtk::Widget {
    let name = shop.here(id).map(|a| a.name).unwrap_or(id.into());
    let getter = Getter::new(shop);
    getter.set(id);
    getter.widget.set_halign(gtk::Align::Center);
    let here = shop.here(id).is_some();
    let p = adw::StatusPage::builder().icon_name("application-x-executable").title(glib::markup_escape_text(&name)).description(if here { "This app is not from a source the Store knows." } else { "The Store does not have this app." }).build();
    if here {
        p.set_child(Some(&getter.widget));
    }
    p.upcast()
}
