//! The Store itself: a sidebar with the places, and the pages beside it. The
//! app has it in a window with places of its own, the website in a page.

use crate::catalog::App;
use crate::discover::{self, Hands};
use crate::front::Story;
use crate::grid::{self, Category, Grid, CATEGORIES};
use crate::shop::{News, Shop};
use crate::detail;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, OnceCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Discover,
    Search,
    Category(usize),
    Installed,
    Updates,
}

/// A place under the categories that is not one of the pages here.
pub struct Own {
    pub place: Place,
    pub icon: &'static str,
    pub title: &'static str,
    /// at the end of its row
    pub badge: Option<gtk::Widget>,
}

/// What the Store is shown with.
pub struct Around {
    pub own: Vec<Own>,
    /// the heading over those
    pub heading: &'static str,
    /// makes their pages, which keep themselves up to date
    #[allow(clippy::type_complexity)]
    pub page: Box<dyn Fn(Place, &Hands) -> gtk::Widget>,
    /// at the end of the bar over the sidebar
    pub menu: Option<gtk::Widget>,
}

pub struct Browse {
    pub shop: Rc<dyn Shop>,
    /// all of it
    pub split: adw::NavigationSplitView,
    pub sidebar: gtk::ListBox,
    /// the place, and what was opened over it
    pub nav: adw::NavigationView,
    /// what the place shows
    pub root: adw::Bin,
    pub entry: gtk::SearchEntry,
    pub found: Rc<Grid>,
    pub place: Cell<Place>,
    pub toasts: adw::ToastOverlay,
    places: Vec<Place>,
    around: Around,
    title: adw::NavigationPage,
    hands: OnceCell<Hands>,
    search: gtk::Stack,
}

fn row(icon: &str, title: &str) -> (gtk::ListBoxRow, gtk::Box) {
    let b = gtk::Box::builder().spacing(12).build();
    b.append(&gtk::Image::from_icon_name(icon));
    b.append(&gtk::Label::builder().label(title).xalign(0.0).hexpand(true).build());
    (gtk::ListBoxRow::builder().child(&b).build(), b)
}

impl Browse {
    pub fn new(shop: &Rc<dyn Shop>, around: Around) -> Rc<Browse> {
        let sidebar = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).css_classes(["navigation-sidebar"]).build();
        let mut places = Vec::new();
        let mut add = |place, icon: &str, title: &str, badge: Option<&gtk::Widget>| {
            let (r, b) = row(icon, title);
            if let Some(w) = badge {
                b.append(w);
            }
            sidebar.append(&r);
            places.push(place);
        };
        add(Place::Discover, "starred-symbolic", "Discover", None);
        add(Place::Search, "system-search-symbolic", "Search", None);
        for (i, c) in CATEGORIES.iter().enumerate() {
            add(Place::Category(i), c.icon, c.title, None);
        }
        for o in &around.own {
            add(o.place, o.icon, o.title, o.badge.as_ref());
        }
        let heads = [(2, "Categories"), (2 + CATEGORIES.len() as i32, around.heading)];
        sidebar.set_header_func(move |r, _| {
            let h = heads.iter().find(|h| h.0 == r.index()).map(|h| gtk::Label::builder().label(h.1).xalign(0.0).css_classes(["section", "heading", "dim-label"]).build());
            r.set_header(h.as_ref());
        });

        let side = adw::ToolbarView::new();
        let bar = adw::HeaderBar::new();
        if let Some(m) = &around.menu {
            bar.pack_end(m);
        }
        side.add_top_bar(&bar);
        side.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&sidebar).build()));

        let entry = gtk::SearchEntry::builder().placeholder_text("Apps, games, and what you want to do").search_delay(150).hexpand(true).build();
        let root = adw::Bin::new();
        let title = adw::NavigationPage::builder().title("Discover").child(&view(&root)).build();
        let nav = adw::NavigationView::new();
        nav.add(&title);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let split = adw::NavigationSplitView::builder()
            .min_sidebar_width(200.0)
            .max_sidebar_width(240.0)
            .show_content(true)
            .sidebar(&adw::NavigationPage::builder().title("Store").tag("sidebar").child(&side).build())
            .content(&adw::NavigationPage::builder().title("Apps").tag("content").child(&toasts).build())
            .build();

        let b = Rc::new_cyclic(|me: &Weak<Browse>| {
            let m = me.clone();
            let open: Rc<dyn Fn(&str)> = Rc::new(move |id| with(&m, |b| b.open_app(id)));
            let (m1, m2, m3) = (me.clone(), me.clone(), me.clone());
            let hands = Hands {
                open: open.clone(),
                story: Rc::new(move |s| with(&m1, |b| b.open_story(s))),
                list: Rc::new(move |t, apps| with(&m2, |b| b.open_list(t, apps))),
                kind: Rc::new(move |i| with(&m3, |b| b.go(Place::Category(i)))),
            };
            Browse { shop: shop.clone(), split, sidebar, nav, root, entry, found: Grid::new(shop, open), place: Cell::new(Place::Discover), toasts, places, around, title, hands: OnceCell::from(hands), search: gtk::Stack::new() }
        });
        b.make_search();
        let me = Rc::downgrade(&b);
        b.sidebar.connect_row_activated(move |_, r| with(&me, |b| b.go(b.places[r.index() as usize])));
        let me = Rc::downgrade(&b);
        shop.watch(&b.split, move |n, _| {
            with(&me, |b| match b.place.get() {
                _ if n != News::Catalog => {}
                Place::Search => b.search(),
                // it fills itself
                p if b.around.own.iter().any(|o| o.place == p) => {}
                _ => b.show(),
            })
        });
        // colours of the apps for light and dark differ
        let me = Rc::downgrade(&b);
        adw::StyleManager::default().connect_dark_notify(move |_| with(&me, |b| if b.place.get() == Place::Discover { b.show() }));
        b.show();
        b
    }

    /// One pane at a time, for as long as `narrow` applies.
    pub fn fold_at(&self, narrow: &adw::Breakpoint) {
        narrow.add_setter(&self.split, "collapsed", Some(&true.to_value()));
        for (signal, on) in [("apply", true), ("unapply", false)] {
            let split = self.split.downgrade();
            narrow.connect_local(signal, false, move |_| {
                if let Some(s) = split.upgrade() {
                    if on { s.add_css_class("narrow") } else { s.remove_css_class("narrow") }
                }
                None
            });
        }
    }

    pub fn hands(&self) -> &Hands {
        self.hands.get().expect("made with it")
    }

    /// To one of the places in the sidebar.
    pub fn go(&self, place: Place) {
        let again = self.place.replace(place) == place;
        self.nav.pop_to_page(&self.title);
        if let Some(i) = self.places.iter().position(|p| *p == place) {
            self.sidebar.select_row(self.sidebar.row_at_index(i as i32).as_ref());
        }
        self.split.set_show_content(true);
        if !again {
            self.show();
        }
        if place == Place::Search {
            self.entry.grab_focus();
        }
    }

    fn show(&self) {
        let place = self.place.get();
        let own = self.around.own.iter().find(|o| o.place == place);
        self.title.set_title(match (place, own) {
            (_, Some(o)) => o.title,
            (Place::Search, _) => "Search",
            (Place::Category(i), _) => CATEGORIES[i].title,
            _ => "Discover",
        });
        let empty = self.shop.catalog.borrow().apps.is_empty();
        let page: gtk::Widget = match place {
            _ if own.is_some() => (self.around.page)(place, self.hands()),
            Place::Search => {
                self.search();
                self.search.clone().upcast()
            }
            _ if empty => discover::waiting(&self.shop),
            Place::Category(i) => self.category(&CATEGORIES[i]),
            _ => discover::page(&self.shop, self.hands()),
        };
        // the same page again, after news: stay where the reader was
        let at = self.root.child().and_then(|c| c.downcast::<gtk::ScrolledWindow>().ok()).map(|s| s.vadjustment().value()).filter(|v| *v > 0.0);
        self.root.set_child(Some(&page));
        if let (Some(at), Ok(s)) = (at.filter(|_| self.root.widget_name() == format!("{place:?}")), page.downcast::<gtk::ScrolledWindow>()) {
            glib::idle_add_local_once(move || s.vadjustment().set_value(at));
        }
        self.root.set_widget_name(&format!("{place:?}"));
    }

    fn category(&self, c: &'static Category) -> gtk::Widget {
        let apps = self.shop.catalog.borrow().apps.iter().filter(|a| a.is(c.is)).cloned().collect();
        grid::page(&self.shop, self.hands().open.clone(), c.title, apps, Some(c), false).upcast()
    }

    fn make_search(self: &Rc<Self>) {
        let tiles = discover::categories(&self.hands().kind);
        tiles.set_valign(gtk::Align::Start);
        tiles.add_css_class("page");
        let none = adw::StatusPage::builder().icon_name("edit-find-symbolic").title("Nothing Found").description("Try other words").build();
        self.search.add_named(&discover::scroller(&tiles, 900), Some("start"));
        self.search.add_named(&self.found.widget, Some("found"));
        self.search.add_named(&none, Some("none"));
        let clamp = adw::Clamp::builder().maximum_size(520).child(&self.entry).margin_start(12).margin_end(12).margin_top(6).margin_bottom(12).visible(false).build();
        if let Some(v) = self.title.child().and_downcast::<adw::ToolbarView>() {
            v.add_top_bar(&clamp);
        }
        let c = clamp.downgrade();
        self.title.connect_title_notify(move |t| {
            if let Some(c) = c.upgrade() {
                c.set_visible(t.title() == "Search");
            }
        });
        let me = Rc::downgrade(self);
        self.entry.connect_search_changed(move |_| with(&me, |b| b.search()));
        let me = Rc::downgrade(self);
        self.entry.connect_activate(move |_| {
            // Enter opens the first one
            with(&me, |b| {
                b.search();
                if let Some(o) = b.found.model.item(0).and_downcast::<glib::BoxedAnyObject>() {
                    let id = o.borrow::<Arc<App>>().id.clone();
                    b.open_app(&id);
                }
            })
        });
        let me = Rc::downgrade(self);
        self.entry.connect_stop_search(move |e| {
            e.set_text("");
            with(&me, |b| b.search());
        });
    }

    fn search(&self) {
        let q = self.entry.text();
        let apps = self.shop.search(&q);
        self.found.show(&apps);
        self.search.set_visible_child_name(if q.trim().is_empty() { "start" } else if apps.is_empty() { "none" } else { "found" });
    }

    /// Opens a page over the place. The tag says which it is.
    pub fn push(&self, title: &str, tag: &str, child: &impl IsA<gtk::Widget>) {
        // not the same page twice
        if self.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == tag) {
            return;
        }
        let bin = adw::Bin::builder().child(child).build();
        let p = adw::NavigationPage::builder().title(if title.is_empty() { "App" } else { title }).tag(tag).child(&view(&bin)).build();
        // further down with the same tag: go on without it
        if self.nav.find_page(tag).is_some() {
            p.set_tag(None);
        }
        self.nav.push(&p);
        self.split.set_show_content(true);
    }

    pub fn open_app(self: &Rc<Self>, id: &str) {
        if self.shop.catalog.borrow().apps.is_empty() && self.shop.loading.get() {
            // started with a link: the catalogue is still being read
            let (me, id) = (Rc::downgrade(self), id.to_string());
            glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || with(&me, |b| b.open_app(&id)));
            return;
        }
        match self.shop.app(id) {
            Some(a) => self.push(&a.name, id, &detail::page(&self.shop, &a, &self.hands().open)),
            None => self.push(id, id, &detail::unknown(&self.shop, id)),
        }
    }

    pub fn open_story(&self, s: &Story) {
        self.push(&s.title, &format!("story {}", s.title), &discover::story(&self.shop, s, self.hands().open.clone()));
    }

    pub fn open_list(&self, title: &str, apps: Vec<Arc<App>>) {
        self.push(title, &format!("list {title}"), &grid::page(&self.shop, self.hands().open.clone(), title, apps, None, true));
    }
}

fn with(me: &Weak<Browse>, f: impl FnOnce(&Rc<Browse>)) {
    if let Some(b) = me.upgrade() {
        f(&b);
    }
}

fn view(child: &impl IsA<gtk::Widget>) -> adw::ToolbarView {
    let v = adw::ToolbarView::new();
    v.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    v.set_content(Some(child));
    v
}
