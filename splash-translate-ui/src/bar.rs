use adw::prelude::*;
use gtk::{gio, glib};
use splash_translate::langs;
use splash_translate::models::Part;
use splash_translate::Translator;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Instead of a language: find out.
pub const AUTO: &str = "auto";

/// From, to, and what still has to be downloaded for it.
pub struct Bar {
    pub widget: gtk::Box,
    pub translator: Arc<Translator>,
    from: gtk::DropDown,
    to: gtk::DropDown,
    pub swap: gtk::Button,
    need: gtk::Box,
    text: gtk::Label,
    button: gtk::Button,
    progress: gtk::ProgressBar,
    codes: RefCell<(Vec<&'static str>, Vec<&'static str>)>,
    chosen: RefCell<(String, String)>,
    settings: RefCell<splash_ui::Settings>,
    /// also for reading pictures
    pictures: Cell<bool>,
    /// what a text turned out to be written in
    detected: Cell<Option<&'static str>>,
    parts: RefCell<Vec<Part>>,
    stop: RefCell<Option<Arc<AtomicBool>>>,
    /// the lists are being filled
    quiet: Cell<bool>,
    changed: RefCell<Vec<Box<dyn Fn()>>>,
}

/// A list of languages that can be searched, those that are here on top.
fn list(translator: &Arc<Translator>, tooltip: &str) -> gtk::DropDown {
    let name = gtk::PropertyExpression::new(gtk::StringObject::static_type(), None::<&gtk::Expression>, "string");
    let d = gtk::DropDown::builder().enable_search(true).expression(&name).tooltip_text(tooltip).search_match_mode(gtk::StringFilterMatchMode::Substring).build();
    let rows = gtk::SignalListItemFactory::new();
    rows.connect_setup(|_, i| {
        let i = i.downcast_ref::<gtk::ListItem>().unwrap();
        let b = gtk::Box::builder().spacing(12).build();
        b.append(&gtk::Label::builder().xalign(0.0).hexpand(true).build());
        b.append(&gtk::Image::builder().icon_name("folder-download-symbolic").css_classes(["dim-label"]).tooltip_text("Not downloaded yet").build());
        i.set_child(Some(&b));
    });
    let t = translator.clone();
    rows.connect_bind(move |_, i| {
        let i = i.downcast_ref::<gtk::ListItem>().unwrap();
        let (Some(b), Some(s)) = (i.child(), i.item().and_downcast::<gtk::StringObject>()) else { return };
        let (Some(l), Some(m)) = (b.first_child().and_downcast::<gtk::Label>(), b.last_child()) else { return };
        l.set_label(&s.string());
        let code = langs::LANGUAGES.iter().find(|l| l.1 == s.string()).map(|l| l.0);
        m.set_visible(code.is_some_and(|c| c != "en" && !t.shelf.here().contains(&c)));
    });
    d.set_list_factory(Some(&rows));
    d
}

impl Bar {
    pub fn new(translator: Arc<Translator>, pictures: bool) -> Rc<Bar> {
        let (from, to) = (list(&translator, "Translate From"), list(&translator, "Translate To"));
        let swap = splash_ui::icon_button("object-flip-horizontal-symbolic", "Swap the Languages");
        swap.add_css_class("circular");
        swap.add_css_class("flat");
        let row = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).build();
        row.append(&from);
        row.append(&swap);
        row.append(&to);
        let text = gtk::Label::builder().wrap(true).xalign(0.0).hexpand(true).build();
        let button = gtk::Button::builder().valign(gtk::Align::Center).css_classes(["pill"]).build();
        let progress = gtk::ProgressBar::builder().visible(false).hexpand(true).build();
        let left = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).valign(gtk::Align::Center).build();
        left.append(&text);
        left.append(&progress);
        let need = gtk::Box::builder().spacing(12).css_classes(["language-need"]).visible(false).build();
        need.append(&left);
        need.append(&button);
        let widget = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).css_classes(["language-bar"]).build();
        widget.append(&row);
        widget.append(&adw::Clamp::builder().maximum_size(560).child(&need).build());

        let settings = splash_ui::Settings::open("splash-translate");
        let known = |c: &String| langs::LANGUAGES.iter().any(|l| l.0 == c);
        let to_code = settings.string("to").filter(known).unwrap_or_else(|| glib::language_names().iter().find_map(|l| langs::of_locale(l)).unwrap_or("en").into());
        let from_code = settings.string("from").filter(|c| known(c) && *c != to_code).unwrap_or(AUTO.into());
        let b = Rc::new(Bar {
            widget, translator, from, to, swap, need, text, button, progress,
            codes: RefCell::default(), chosen: RefCell::new((from_code, to_code)), settings: RefCell::new(settings), pictures: Cell::new(pictures),
            detected: Cell::new(None), parts: RefCell::default(), stop: RefCell::default(), quiet: Cell::new(false), changed: RefCell::default(),
        });
        b.fill();
        for (d, first) in [(&b.from, true), (&b.to, false)] {
            let weak = Rc::downgrade(&b);
            d.connect_selected_notify(move |d| {
                let Some(b) = weak.upgrade().filter(|b| !b.quiet.get()) else { return };
                let codes = b.codes.borrow();
                let Some(code) = (if first { &codes.0 } else { &codes.1 }).get(d.selected() as usize).copied() else { return };
                drop(codes);
                let (f, t) = b.languages();
                match (first, code == if first { &t } else { &f }) {
                    // the same on both sides: the other way round
                    (true, true) => b.choose(&t, if f == AUTO { if t == "en" { "nl" } else { "en" } } else { &f }),
                    (false, true) => b.choose(&t, &f),
                    (true, false) => b.choose(code, &t),
                    (false, false) => b.choose(&f, code),
                }
            });
        }
        let weak = Rc::downgrade(&b);
        b.swap.connect_clicked(move |_| {
            if let Some(b) = weak.upgrade() {
                let (f, t) = b.languages();
                let f = if f == AUTO { b.detected.get().map(String::from) } else { Some(f) };
                if let Some(f) = f {
                    b.choose(&t, &f);
                }
            }
        });
        let weak = Rc::downgrade(&b);
        b.button.connect_clicked(move |_| {
            if let Some(b) = weak.upgrade() {
                match b.stop.borrow().as_ref() {
                    Some(s) => return s.store(true, Ordering::Relaxed),
                    None => {}
                }
                b.download();
            }
        });
        // which languages there are; the list of the last time is good until then
        let weak = Rc::downgrade(&b);
        let t = b.translator.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || t.shelf.refresh(false)).await;
            if let (Some(b), Ok(Ok(()))) = (weak.upgrade(), r) {
                b.fill();
                b.look();
            }
        });
        b.look();
        b
    }

    /// `auto` or a code, and a code.
    pub fn languages(&self) -> (String, String) {
        self.chosen.borrow().clone()
    }

    pub fn choose(self: &Rc<Self>, from: &str, to: &str) {
        self.chosen.replace((from.into(), to.into()));
        {
            let s = self.settings.borrow_mut();
            s.set_string("from", from);
            s.set_string("to", to);
        }
        self.show_chosen();
        self.look();
        self.tell();
    }

    /// Called when other languages are chosen, and when they are downloaded.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.changed.borrow_mut().push(Box::new(f));
    }

    fn tell(&self) {
        self.changed.borrow().iter().for_each(|f| f());
    }

    /// Whether everything for it is here.
    pub fn ready(&self) -> bool {
        !self.need.is_visible()
    }

    /// Whether the models that read pictures are wanted too.
    pub fn set_pictures(self: &Rc<Self>, on: bool) {
        if self.pictures.replace(on) != on {
            self.look();
        }
    }

    /// What the text is written in, when that has to be found out: it may not
    /// be here yet.
    pub fn set_detected(&self, code: Option<&'static str>) {
        if self.detected.replace(code) != code && self.languages().0 == AUTO {
            self.look();
            self.swap.set_sensitive(code.is_some());
        }
    }

    fn fill(&self) {
        let s = &self.translator.shelf;
        let mut all = s.languages();
        if all.len() < 2 {
            all = langs::LANGUAGES.iter().map(|l| l.0).collect();
        }
        let here = s.here();
        all.sort_by_key(|c| (!(here.contains(c) || *c == "en"), langs::name(c)));
        let names: Vec<&str> = all.iter().map(|c| langs::name(c)).collect();
        self.quiet.set(true);
        self.to.set_model(Some(&gtk::StringList::new(&names)));
        self.from.set_model(Some(&gtk::StringList::new(&[vec!["Detect Language"], names].concat())));
        self.codes.replace(([vec![AUTO], all.clone()].concat(), all));
        self.quiet.set(false);
        self.show_chosen();
    }

    fn show_chosen(&self) {
        let (from, to) = self.languages();
        let codes = self.codes.borrow();
        self.quiet.set(true);
        for (d, all, c) in [(&self.from, &codes.0, &from), (&self.to, &codes.1, &to)] {
            d.set_selected(all.iter().position(|x| x == c).map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
        }
        self.quiet.set(false);
        self.swap.set_sensitive(from != AUTO || self.detected.get().is_some());
    }

    /// See what is missing for it, and say so.
    pub fn look(&self) {
        if self.stop.borrow().is_some() {
            return;
        }
        let (from, to) = self.languages();
        let s = &self.translator.shelf;
        let (auto, from) = match self.detected.get().filter(|_| from == AUTO && !self.pictures.get()) {
            Some(d) => (false, d.to_string()),
            None => (from == AUTO, from),
        };
        let mut parts = s.missing(if auto { "en" } else { &from }, &to);
        if self.pictures.get() {
            parts.extend(s.missing_to_read(if auto { "en" } else { &from }));
        }
        self.progress.set_visible(false);
        self.button.remove_css_class("suggested-action");
        self.button.set_visible(true);
        let alone = auto && self.pictures.get() && !s.here().iter().any(|c| *c != to);
        let unreadable = self.pictures.get() && !auto && !langs::letters(&from).can_be_read();
        if unreadable {
            self.text.set_label(&format!("{} cannot be read from pictures yet", langs::name(&from)));
            self.button.set_visible(false);
        } else if alone {
            self.text.set_label("Choose the language to translate from, to download it");
            self.button.set_visible(false);
        } else if !parts.is_empty() {
            let what: Vec<&str> = [from.as_str(), to.as_str()].into_iter().filter(|c| *c != AUTO && *c != "en" && parts.iter().any(|p| matches!(p, Part::Way(a, b) if a == c || b == c))).map(langs::name).collect();
            let what = if what.is_empty() { "Reading pictures".into() } else { what.join(" and ") };
            let mb = (s.size(&parts) as f64 / 1e6).ceil();
            let size = if mb > 0.0 { format!("{mb} MB") } else { "some megabytes".into() };
            self.text.set_label(&format!("{what}: {size} to download, once. After that it works without internet."));
            self.button.set_label("Download");
            self.button.add_css_class("suggested-action");
        }
        self.need.set_visible(unreadable || alone || !parts.is_empty());
        self.parts.replace(parts);
    }

    pub fn download(self: &Rc<Self>) {
        let parts = self.parts.borrow().clone();
        if parts.is_empty() || self.stop.borrow().is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.stop.replace(Some(stop.clone()));
        self.text.set_label("Downloading…");
        self.button.set_label("Cancel");
        self.button.remove_css_class("suggested-action");
        self.progress.set_fraction(0.0);
        self.progress.set_visible(true);
        let (tx, rx) = async_channel::bounded::<f64>(4);
        let (t, s) = (self.translator.clone(), stop.clone());
        let work = gio::spawn_blocking(move || t.shelf.get(&parts, &mut |p| { let _ = tx.try_send(p); }, &s));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(p) = rx.recv().await {
                match weak.upgrade() {
                    Some(b) => b.progress.set_fraction(p.min(1.0)),
                    // nobody waits for it any more
                    None => stop.store(true, Ordering::Relaxed),
                }
            }
            let r = work.await.unwrap_or_else(|_| Err("stopped".into()));
            let Some(b) = weak.upgrade() else { return };
            b.stop.replace(None);
            b.translator.forget();
            b.fill();
            b.look();
            match r {
                Ok(()) => b.tell(),
                Err(_) if stop.load(Ordering::Relaxed) => {}
                Err(e) => {
                    b.need.set_visible(true);
                    b.text.set_label(&format!("The download did not work: {e}"));
                    b.button.set_label("Try Again");
                }
            }
        });
    }

    /// Languages came or went elsewhere.
    pub fn again(self: &Rc<Self>) {
        self.translator.forget();
        self.fill();
        self.look();
        self.tell();
    }
}
