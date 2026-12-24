//! Many apps: a category, a chart, or what was searched for.

use crate::cards::{label, Tile};
use crate::catalog::{self, App};
use crate::shop::Shop;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;
use std::sync::Arc;

pub struct Grid {
    pub widget: gtk::ScrolledWindow,
    pub view: gtk::GridView,
    pub model: gio::ListStore,
}

impl Grid {
    pub fn new(shop: &Rc<dyn Shop>, open: Rc<dyn Fn(&str)>) -> Rc<Grid> {
        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let factory = gtk::SignalListItemFactory::new();
        let s = shop.clone();
        factory.connect_setup(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let t = Tile::new(&s);
            item.set_child(Some(&t.widget));
            // for as long as the row lives
            unsafe { item.set_data("tile", t) };
        });
        factory.connect_bind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(o) = item.item().and_downcast::<glib::BoxedAnyObject>() else { return };
            let app = o.borrow::<Arc<App>>();
            item.set_accessible_label(&format!("{}: {}", app.name, app.summary));
            if let Some(t) = unsafe { item.data::<Rc<Tile>>("tile") } {
                unsafe { t.as_ref() }.show(&app);
            }
        });
        let view = gtk::GridView::builder().model(&gtk::NoSelection::new(Some(model.clone()))).factory(&factory).min_columns(1).max_columns(3).single_click_activate(true).css_classes(["apps"]).build();
        let m = model.clone();
        view.connect_activate(move |_, i| {
            if let Some(o) = m.item(i).and_downcast::<glib::BoxedAnyObject>() {
                let id = o.borrow::<Arc<App>>().id.clone();
                open(&id);
            }
        });
        let widget = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&view).build();
        // as many columns as there is room for
        let v = view.downgrade();
        widget.hadjustment().connect_page_size_notify(move |a| {
            let n = (a.page_size() as u32 / 300).clamp(1, 4);
            if let Some(v) = v.upgrade().filter(|v| v.max_columns() != n) {
                glib::idle_add_local_once(move || {
                    v.set_max_columns(n);
                    v.set_min_columns(n);
                });
            }
        });
        Rc::new(Grid { widget, view, model })
    }

    pub fn show(&self, apps: &[Arc<App>]) {
        let items: Vec<_> = apps.iter().map(|a| glib::BoxedAnyObject::new(a.clone())).collect();
        self.model.splice(0, self.model.n_items(), &items);
        if !apps.is_empty() {
            self.view.scroll_to(0, gtk::ListScrollFlags::NONE, None);
        }
    }
}

pub struct Category {
    pub key: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    /// any of these
    pub is: &'static [&'static str],
    /// narrower ones
    pub parts: &'static [(&'static str, &'static [&'static str])],
}

pub const CATEGORIES: &[Category] = &[
    Category { key: "create", title: "Create", icon: "applications-graphics-symbolic", is: &["Graphics", "AudioVideoEditing", "Recorder", "Sequencer", "Midi", "Mixer", "Publishing"], parts: &[("Drawing", &["2DGraphics", "RasterGraphics", "VectorGraphics"]), ("3D", &["3DGraphics", "Engineering"]), ("Photos", &["Photography"]), ("Sound and Film", &["AudioVideoEditing", "Recorder", "Sequencer", "Midi", "Mixer"])] },
    Category { key: "listen", title: "Listen & Watch", icon: "multimedia-player-symbolic", is: &["AudioVideo", "Audio", "Video"], parts: &[("Music", &["Music", "Audio"]), ("Video", &["Video", "TV"]), ("Players", &["Player"])] },
    Category { key: "play", title: "Play", icon: "applications-games-symbolic", is: &["Game"], parts: &[("Action", &["ActionGame", "Shooter"]), ("Adventure", &["AdventureGame", "RolePlaying"]), ("Board and Cards", &["BoardGame", "CardGame"]), ("Puzzles", &["LogicGame", "BlocksGame"]), ("Strategy", &["StrategyGame", "Simulation"]), ("Emulators", &["Emulator"])] },
    Category { key: "work", title: "Work", icon: "x-office-document-symbolic", is: &["Office", "Finance", "ProjectManagement"], parts: &[("Writing", &["WordProcessor", "TextEditor", "Publishing"]), ("Calendar and Contacts", &["Calendar", "ContactManagement"]), ("Money", &["Finance", "Spreadsheet"]), ("Reading", &["Viewer"])] },
    Category { key: "socialise", title: "Talk", icon: "system-users-symbolic", is: &["Chat", "InstantMessaging", "Email", "IRCClient", "VideoConference", "Telephony", "News", "Feed"], parts: &[("Messages", &["Chat", "InstantMessaging", "IRCClient"]), ("Mail", &["Email"]), ("Calls", &["VideoConference", "Telephony"]), ("News", &["News", "Feed"])] },
    Category { key: "learn", title: "Learn", icon: "accessories-dictionary-symbolic", is: &["Education", "Science"], parts: &[("Languages", &["Languages", "Dictionary"]), ("Mathematics", &["Math", "NumericalAnalysis"]), ("Science", &["Science", "Physics", "Chemistry", "Biology"]), ("Stars", &["Astronomy"]), ("The World", &["Geography", "Geoscience", "Maps"])] },
    Category { key: "develop", title: "Develop", icon: "applications-engineering-symbolic", is: &["Development"], parts: &[("Editors", &["IDE", "TextEditor", "GUIDesigner"]), ("Databases", &["Database"]), ("Web", &["WebDevelopment"]), ("Versions", &["RevisionControl"])] },
    Category { key: "terminal", title: "Terminal", icon: "utilities-terminal-symbolic", is: &[catalog::TERMINAL], parts: &[("For Developers", &["Development"]), ("Files and Text", &["Utility"]), ("Internet", &["Network"]), ("This Computer", &["System"]), ("Documents and Media", &["Office", "Graphics", "AudioVideo"])] },
    Category { key: "tools", title: "Utilities", icon: "applications-utilities-symbolic", is: &["Utility", "System", "Settings", "Network"], parts: &[("Files", &["FileTools", "FileManager", "FileTransfer", "Archiving"]), ("System", &["System", "Monitor", "Settings"]), ("Web Browsers", &["WebBrowser"]), ("Safety", &["Security"])] },
];

/// A page over the others with a grid: the order, and for a category its parts.
pub fn page(shop: &Rc<dyn Shop>, open: Rc<dyn Fn(&str)>, title: &str, apps: Vec<Arc<App>>, category: Option<&'static Category>, ordered: bool) -> gtk::Box {
    let grid = Grid::new(shop, open);
    let bar = gtk::Box::builder().spacing(6).css_classes(["filters"]).build();
    let t = label(title, &["title-1"]);
    t.set_hexpand(true);
    t.set_ellipsize(gtk::pango::EllipsizeMode::End);
    bar.append(&t);
    let parts = category.map(|c| c.parts).unwrap_or_default();
    let names: Vec<&str> = std::iter::once("Everything").chain(parts.iter().map(|p| p.0)).collect();
    let part = gtk::DropDown::builder().model(&gtk::StringList::new(&names)).visible(!parts.is_empty()).tooltip_text("Kind").valign(gtk::Align::Center).build();
    let order = gtk::DropDown::builder().model(&gtk::StringList::new(&["Most Popular", "Best Rated", "Newest Version", "Name"])).visible(!ordered).tooltip_text("Order").valign(gtk::Align::Center).build();
    bar.append(&part);
    bar.append(&order);
    let none = adw::StatusPage::builder().icon_name("edit-find-symbolic").title("No Apps").vexpand(true).visible(false).build();
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.append(&bar);
    b.append(&grid.widget);
    b.append(&none);
    let (s, p, o) = (shop.clone(), part.clone(), order.clone());
    let fill = move || {
        let mut now: Vec<Arc<App>> = apps.iter().filter(|a| p.selected() == 0 || parts.get(p.selected() as usize - 1).is_some_and(|x| a.is(x.1))).cloned().collect();
        if !ordered {
            sort(&*s, &mut now, o.selected());
        }
        none.set_visible(now.is_empty());
        grid.widget.set_visible(!now.is_empty());
        grid.show(&now);
    };
    fill();
    let fill = Rc::new(fill);
    for d in [&part, &order] {
        let f = fill.clone();
        d.connect_selected_notify(move |_| f());
    }
    b
}

pub fn sort(shop: &dyn Shop, apps: &mut [Arc<App>], order: u32) {
    match order {
        0 => apps.sort_by_cached_key(|a| (shop.popularity(&a.id), a.name.to_lowercase())),
        1 => {
            // a few friends' five stars do not beat a thousand fours
            let f = shop.front.borrow().clone();
            let weight = |a: &App| f.ratings.get(&a.id).map_or(0.0, |(avg, n)| (avg * *n as f64 + 3.5 * 20.0) / (*n as f64 + 20.0));
            apps.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then_with(|| a.name.cmp(&b.name)));
        }
        2 => apps.sort_by_key(|a| std::cmp::Reverse(a.released)),
        _ => apps.sort_by_cached_key(|a| a.name.to_lowercase()),
    }
}
