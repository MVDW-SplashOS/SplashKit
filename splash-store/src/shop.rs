//! What every page looks at: the catalogue and the front page, and what can be
//! done with an app where the pages are shown.

use crate::catalog::{Addon, App, Catalog, Kind};
use crate::front::Front;
use crate::video::{Play, Video};
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Get,
    /// 0 to 1; before that it waits
    Busy(Option<f64>),
    Update,
    Open,
    /// its icon and data are here, it is not
    Offloaded,
}

/// What changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// the catalogue or the front page: build again
    Catalog,
    /// what is here, or newer
    Local,
    /// how far one thing is
    Progress,
}

/// An app that is here.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    pub name: String,
    pub size: u64,
}

/// What is known of an app that takes a moment to find out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    /// bytes; 0 when it is not known
    pub download: u64,
    pub disk: u64,
    /// flatpak's file with its permissions
    pub metadata: String,
}

impl About {
    /// From the server of the website, whose address is `base`.
    pub async fn web(base: &str, id: &str) -> Option<About> {
        let v: serde_json::Value = serde_json::from_slice(&splash_net::get(&format!("{base}/about/{id}")).await.ok()?).ok()?;
        Some(About { download: v["download"].as_u64()?, disk: v["disk"].as_u64()?, metadata: v["metadata"].as_str()?.into() })
    }
}

pub type Later<T> = Pin<Box<dyn Future<Output = T>>>;

/// Where the pages are shown.
pub trait Shop {
    fn shelves(&self) -> &Shelves;
    fn state(&self, id: &str) -> State;
    /// The button of an app: get it, stop, open it.
    fn press(&self, id: &str);
    fn open(&self, id: &str);
    /// Looks for the catalogue again.
    fn again(&self);
    /// The app when it is on this computer.
    fn here(&self, id: &str) -> Option<Here>;
    /// Asks before an app goes.
    fn remove(&self, id: &str, over: &gtk::Widget);
    fn has_addon(&self, reference: &str) -> bool;
    fn addon(&self, a: &Addon, on: bool);
    fn about(&self, a: &Arc<App>) -> Later<Option<About>>;
    /// What shows a video; None opens it in the browser.
    fn play(&self, v: &Video) -> Option<(gtk::Widget, Rc<dyn Play>)>;
    /// For an app without a window: a title, and what to type.
    fn command(&self, a: &App) -> (String, String);
    /// The address of ODRS, or of what stands in for it. None: no reviews.
    fn reviews(&self) -> Option<String> {
        Some(crate::front::REVIEWS.into())
    }
    /// Apps are installed where the pages are. Not so on the website.
    fn is_computer(&self) -> bool {
        true
    }
}

impl Deref for dyn Shop + '_ {
    type Target = Shelves;
    fn deref(&self) -> &Shelves {
        self.shelves()
    }
}

type Watcher = (glib::WeakRef<gtk::Widget>, Box<dyn Fn(News, &str)>);

/// What there is, and who wants to know when that changes.
pub struct Shelves {
    pub catalog: RefCell<Rc<Catalog>>,
    pub front: RefCell<Rc<Front>>,
    pub langs: Vec<String>,
    rank: RefCell<HashMap<String, usize>>,
    watchers: RefCell<Vec<Watcher>>,
    pub loading: Cell<bool>,
    /// why there is no catalogue
    pub wrong: RefCell<Option<String>>,
}

impl Shelves {
    pub fn new(langs: Vec<String>) -> Shelves {
        Shelves { catalog: Default::default(), front: Default::default(), langs, rank: Default::default(), watchers: Default::default(), loading: Cell::new(true), wrong: Default::default() }
    }

    pub fn set_catalog(&self, c: Catalog) {
        self.catalog.replace(Rc::new(c));
        self.tell(News::Catalog, "");
    }

    pub fn set_front(&self, f: Front) {
        self.rank.replace(f.popular.iter().enumerate().map(|(i, a)| (a.clone(), i)).collect());
        self.front.replace(Rc::new(f));
        self.tell(News::Catalog, "");
    }

    /// Calls `f` for as long as the widget lives.
    pub fn watch(&self, w: &impl IsA<gtk::Widget>, f: impl Fn(News, &str) + 'static) {
        self.watchers.borrow_mut().push((w.as_ref().downgrade(), Box::new(f)));
    }

    pub fn tell(&self, news: News, id: &str) {
        // a watcher may make widgets that watch
        let all = self.watchers.take();
        for (w, f) in &all {
            if w.upgrade().is_some() {
                f(news, id);
            }
        }
        let mut now = self.watchers.borrow_mut();
        let new = std::mem::take(&mut *now);
        now.extend(all.into_iter().filter(|(w, _)| w.upgrade().is_some()));
        now.extend(new);
    }

    /// The smaller the more popular: the chart, then how many rated it.
    pub fn popularity(&self, id: &str) -> usize {
        let rated = || self.front.borrow().ratings.get(id).map_or(0, |r| r.1 as usize);
        self.rank.borrow().get(id).copied().unwrap_or_else(|| 1_000_000 - rated().min(900_000))
    }

    pub fn app(&self, id: &str) -> Option<Arc<App>> {
        self.catalog.borrow().get(id).cloned()
    }

    pub fn apps(&self, ids: &[String]) -> Vec<Arc<App>> {
        let c = self.catalog.borrow();
        ids.iter().filter_map(|i| c.get(i).cloned()).collect()
    }

    /// Ours, those only here first.
    pub fn ours(&self) -> Vec<Arc<App>> {
        let mut a: Vec<_> = self.catalog.borrow().apps.iter().filter(|a| a.kind != Kind::Upstream).cloned().collect();
        a.sort_by_key(|a| (a.kind != Kind::Own, a.name.to_lowercase()));
        a
    }

    /// The best matches first.
    pub fn search(&self, query: &str) -> Vec<Arc<App>> {
        self.catalog.borrow().search(query, |id| self.popularity(id))
    }
}
