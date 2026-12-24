//! The front page: today's app and the stories large, and between them videos,
//! charts, and apps with a picture of what they look like.

use crate::cards::{self, color, flow, label, shelf, strip, tint};
use crate::catalog::App;
use crate::front::Story;
use crate::{detail, images};
use crate::shop::Shop;
use adw::prelude::*;
use gtk::{glib, pango};
use std::rc::Rc;
use std::sync::Arc;

/// Where the front page leads.
pub struct Hands {
    pub open: Rc<dyn Fn(&str)>,
    pub story: Rc<dyn Fn(&Story)>,
    /// a chart: its title and apps
    pub list: Rc<dyn Fn(&str, Vec<Arc<App>>)>,
    /// a category, by its number
    pub kind: Rc<dyn Fn(usize)>,
}

/// Words over a picture, as large as there is room: the front of a magazine.
fn cover(kicker: &str, title: &str, summary: &str, banner: &str, high: i32) -> gtk::Overlay {
    let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).valign(gtk::Align::End).css_classes(["cover-words"]).build();
    let line = |t: &str, classes: &[&str], lines: i32| {
        let l = label(t, classes);
        l.set_wrap(true);
        l.set_lines(lines);
        // long words must not make the card wide
        l.set_max_width_chars(30);
        l.set_ellipsize(pango::EllipsizeMode::End);
        l.set_visible(!t.is_empty());
        words.append(&l);
    };
    line(&kicker.to_uppercase(), &["caption-heading", "kicker"], 1);
    line(title, &["hero-title"], 2);
    line(summary, &["body"], 2);
    // the size is this one's; the picture fits itself to it
    let o = gtk::Overlay::builder().child(&gtk::Box::builder().height_request(high).hexpand(true).build()).build();
    if !banner.is_empty() {
        let p = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
        let shade = gtk::Box::builder().css_classes(["shade"]).visible(false).build();
        let s = shade.downgrade();
        images::picture(&p, banner, move |ok| {
            if let Some(s) = s.upgrade() {
                s.set_visible(ok);
            }
        });
        o.add_overlay(&p);
        o.add_overlay(&shade);
    }
    o.add_overlay(&words);
    o.set_measure_overlay(&words, true);
    o
}

fn hero(inside: &gtk::Overlay, words: &str, press: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().child(inside).css_classes(["hero"]).overflow(gtk::Overflow::Hidden).hexpand(true).build();
    b.update_property(&[gtk::accessible::Property::Label(words)]);
    b.connect_clicked(move |_| press());
    b
}

fn app_card(shop: &dyn Shop, a: &Arc<App>, open: &Rc<dyn Fn(&str)>, high: i32) -> gtk::Button {
    let o = cover("App of the day", &a.name, &a.summary, "", high);
    let icon = gtk::Image::builder().halign(gtk::Align::Start).valign(gtk::Align::Start).css_classes(["hero-icon", "big"]).build();
    images::icon(&icon, a.icon(128));
    o.add_overlay(&icon);
    // what it looks like, where there is room beside the words
    let (app, langs) = (a.clone(), shop.langs.clone());
    let p = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).build();
    let side = gtk::Overlay::builder().child(&gtk::Box::builder().width_request(500).height_request(high - 50).build()).halign(gtk::Align::End).valign(gtk::Align::End).css_classes(["peek"]).overflow(gtk::Overflow::Hidden).visible(false).can_target(false).build();
    side.add_overlay(&p);
    let s = side.downgrade();
    images::first(&p, async move { app.read(&langs).await.picture(1000).into_iter().collect() }, move |ok| {
        if let Some(s) = s.upgrade() {
            s.set_visible(ok);
        }
    });
    o.add_overlay(&side);
    let (id, open) = (a.id.clone(), open.clone());
    let b = hero(&o, &format!("App of the day: {}. {}", a.name, a.summary), move || open(&id));
    b.add_css_class("app");
    tint(&b, &color(a).unwrap_or("#3d3846".into()));
    b
}

fn story_card(shop: &dyn Shop, s: &Story, open: &Rc<dyn Fn(&Story)>, high: i32) -> gtk::Button {
    let o = cover(&s.kicker, &s.title, &s.summary, &s.banner, high);
    if s.banner.is_empty() {
        o.add_overlay(&icons(shop, s));
    }
    let (me, open) = (s.clone(), open.clone());
    let b = hero(&o, &format!("{}: {}. {}", s.kicker, s.title, s.summary), move || open(&me));
    tint(&b, tone(s));
    b
}

fn tone(s: &Story) -> &str {
    if s.color.is_empty() { "#1c71d8" } else { &s.color }
}

/// A story without a picture shows what it is about.
fn icons(shop: &dyn Shop, s: &Story) -> gtk::Box {
    let b = gtk::Box::builder().spacing(12).halign(gtk::Align::End).valign(gtk::Align::Start).margin_top(24).margin_end(24).can_target(false).build();
    for a in shop.apps(&s.apps).iter().take(4) {
        let icon = gtk::Image::builder().css_classes(["hero-icon", "small"]).build();
        images::icon(&icon, a.icon(128));
        b.append(&icon);
    }
    b
}

/// The large cards, one at a time.
fn heroes(all: &[gtk::Button]) -> gtk::Box {
    let carousel = adw::Carousel::builder().spacing(12).allow_scroll_wheel(false).css_classes(["heroes"]).build();
    all.iter().for_each(|h| carousel.append(h));
    let n = all.len() as u32;
    let over = gtk::Overlay::builder().child(&carousel).build();
    for (icon, tip, step, side) in [("go-previous-symbolic", "Previous", n - 1, gtk::Align::Start), ("go-next-symbolic", "Next", 1, gtk::Align::End)] {
        let go = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["circular", "osd", "hero-go"]).halign(side).valign(gtk::Align::Center).margin_start(6).margin_end(6).visible(n > 1).build();
        let c = carousel.downgrade();
        go.connect_clicked(move |_| {
            if let Some(c) = c.upgrade() {
                c.scroll_to(&c.nth_page((c.position().round() as u32 + step) % n), true);
            }
        });
        over.add_overlay(&go);
    }
    let top = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    top.append(&over);
    top.append(&adw::CarouselIndicatorDots::builder().carousel(&carousel).visible(n > 1).build());
    top
}

/// A few things of the same size, as many beside each other as fit.
fn beside(things: &[gtk::Button], most: u32) -> gtk::FlowBox {
    let f = gtk::FlowBox::builder().homogeneous(true).min_children_per_line(1).max_children_per_line(most).selection_mode(gtk::SelectionMode::None).row_spacing(18).column_spacing(18).css_classes(["beside"]).build();
    for t in things {
        f.insert(t, -1);
        if let Some(c) = t.parent() {
            // the button in it is what can be pressed
            c.set_focusable(false);
        }
    }
    f
}

/// Every place in the sidebar that has apps of a kind, in its own colour.
pub fn categories(go: &Rc<dyn Fn(usize)>) -> gtk::FlowBox {
    let all: Vec<_> = crate::grid::CATEGORIES
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let b = gtk::Box::builder().spacing(12).build();
            b.append(&gtk::Image::builder().icon_name(c.icon).pixel_size(28).build());
            let t = label(c.title, &["heading"]);
            t.set_ellipsize(pango::EllipsizeMode::End);
            b.append(&t);
            let b = gtk::Button::builder().child(&b).css_classes(["category", c.key]).width_request(150).build();
            let go = go.clone();
            b.connect_clicked(move |_| go(i));
            b
        })
        .collect();
    let f = beside(&all, 3);
    f.set_min_children_per_line(2);
    f.set_row_spacing(12);
    f.set_column_spacing(12);
    f
}

pub fn page(shop: &Rc<dyn Shop>, hands: &Hands) -> gtk::Widget {
    let f = shop.front.borrow().clone();
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(36).css_classes(["page"]).build();
    let stories: Vec<&Story> = f.stories.iter().filter(|s| !shop.apps(&s.apps).is_empty()).collect();

    // today's app and two stories are the front; the others come between
    let front = stories.len().min(2);
    let mut top: Vec<gtk::Button> = shop.app(&f.today).iter().map(|a| app_card(&**shop, a, &hands.open, 340)).collect();
    top.extend(stories[..front].iter().map(|s| story_card(&**shop, s, &hands.story, 340)));
    if !top.is_empty() {
        b.append(&heroes(&top));
    }
    let mut pairs = stories[front..].chunks(2);
    let mut pair = || {
        if let Some(p) = pairs.next() {
            let cards: Vec<_> = p.iter().map(|s| story_card(&**shop, s, &hands.story, 280)).collect();
            cards.iter().for_each(|c| {
                c.add_css_class("half");
                c.set_width_request(320);
            });
            b.append(&beside(&cards, p.len() as u32));
        }
    };
    let all = |title: &'static str, apps: &Vec<Arc<App>>, most: usize| -> cards::All {
        let (list, all) = (hands.list.clone(), apps.clone());
        (apps.len() > most).then(|| Box::new(move || list(title, all.clone())) as Box<dyn Fn()>)
    };
    let looks = |title: &'static str, apps: Vec<Arc<App>>| {
        if !apps.is_empty() {
            let things: Vec<_> = apps.iter().take(12).map(|a| cards::show(shop, a, &hands.open, None)).collect();
            b.append(&strip(title, all(title, &apps, 12), 18, &things));
        }
    };

    let mut films = shop.apps(&f.videos.keys().cloned().collect::<Vec<_>>());
    films.sort_by_cached_key(|a| (shop.popularity(&a.id), a.id.clone()));
    if !films.is_empty() {
        let things: Vec<_> = films
            .iter()
            .take(12)
            .map(|a| {
                let (s, v, langs, app) = (shop.clone(), f.videos[&a.id].clone(), shop.langs.clone(), a.clone());
                let posters = v[0].posters.clone();
                cards::show(shop, a, &hands.open, Some((posters, Box::new(move |b| {
                    let (s, v, langs, app, b) = (s.clone(), v.clone(), langs.clone(), app.clone(), b.clone());
                    glib::spawn_future_local(async move {
                        let shots = app.read(&langs).await.shots;
                        detail::large(&s, &v[..1], &shots, 0, &b);
                    });
                }))))
            })
            .collect();
        b.append(&strip("See Them in Action", all("See Them in Action", &films, 12), 18, &things));
    }
    let popular = shop.apps(&f.popular);
    if !popular.is_empty() {
        b.append(&strip("Most Popular", all("Most Popular", &popular, 18), 24, &cards::chart(shop, &popular[..popular.len().min(18)], &hands.open)));
    }
    pair();
    looks("Trending", shop.apps(&f.trending));
    let kinds = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    let t = label("Categories", &["title-2"]);
    t.set_margin_start(12);
    kinds.append(&t);
    kinds.append(&categories(&hands.kind));
    b.append(&kinds);
    pair();
    let ours = shop.ours();
    if !ours.is_empty() {
        b.append(&shelf(shop, "Made for SplashOS", &ours, 6, hands.open.clone(), all("Made for SplashOS", &ours, 6)));
    }
    looks("New Here", shop.apps(&f.new));
    // there may be more stories than places between
    (4..stories.len().div_ceil(2) + 1).for_each(|_| pair());
    if f.popular.is_empty() && f.trending.is_empty() {
        // without the server there is still a catalogue
        let mut apps = shop.catalog.borrow().apps.clone();
        crate::grid::sort(&**shop, &mut apps, 2);
        b.append(&shelf(shop, "Recently Updated", &apps, 18, hands.open.clone(), all("Recently Updated", &apps, 18)));
    }
    scroller(&b, 1080)
}

pub fn scroller(child: &impl IsA<gtk::Widget>, width: i32) -> gtk::Widget {
    let clamp = adw::Clamp::builder().maximum_size(width).tightening_threshold(width - 200).child(child).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&clamp).vexpand(true).build().upcast()
}

pub fn story(shop: &Rc<dyn Shop>, s: &Story, open: Rc<dyn Fn(&str)>) -> gtk::Widget {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(24).css_classes(["page"]).build();
    let head = cover(&s.kicker, &s.title, &s.summary, &s.banner, 320);
    head.add_css_class("story-head");
    head.set_overflow(gtk::Overflow::Hidden);
    if s.banner.is_empty() {
        head.add_overlay(&icons(&**shop, s));
    }
    tint(&head, tone(s));
    b.append(&head);
    if !s.text.is_empty() {
        b.append(&gtk::Label::builder().label(&s.text).wrap(true).xalign(0.0).css_classes(["story-text"]).build());
    }
    b.append(&flow(shop, &shop.apps(&s.apps), open));
    scroller(&b, 860)
}

/// Before there is a catalogue, or when there cannot be one.
pub fn waiting(shop: &Rc<dyn Shop>) -> gtk::Widget {
    if shop.loading.get() {
        let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Center).vexpand(true).build();
        b.append(&gtk::Spinner::builder().spinning(true).width_request(48).height_request(48).halign(gtk::Align::Center).build());
        b.append(&gtk::Label::builder().label("Getting the list of apps").css_classes(["dim-label"]).build());
        return b.upcast();
    }
    let why = shop.wrong.borrow().clone().unwrap_or("There is no list of apps".into());
    let again = gtk::Button::builder().label("Try Again").css_classes(["pill", "suggested-action"]).halign(gtk::Align::Center).build();
    let s = shop.clone();
    again.connect_clicked(move |_| s.again());
    adw::StatusPage::builder().icon_name("network-offline-symbolic").title("No Apps to Show").description(glib::markup_escape_text(&why)).child(&again).vexpand(true).build().upcast()
}
