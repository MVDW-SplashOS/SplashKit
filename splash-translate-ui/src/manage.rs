use crate::Bar;
use adw::prelude::*;
use gtk::{gio, glib};
use splash_translate::langs;
use splash_translate::models::Part;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The dialog with all languages: to download one before a trip, and to take
/// one away.
pub fn manage(bar: &Rc<Bar>, over: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    let search = gtk::SearchEntry::builder().placeholder_text("Search Languages").build();
    let top = adw::PreferencesGroup::builder().description("Translations are made on this computer. Nothing you type or show to the camera is sent anywhere.").build();
    top.add(&search);
    page.add(&top);
    let group = adw::PreferencesGroup::new();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    group.add(&list);
    page.add(&group);
    let shelf = &bar.translator.shelf;
    let here = shelf.here();
    let mut all: Vec<&'static str> = shelf.languages().into_iter().filter(|c| *c != "en").collect();
    all.sort_by_key(|c| (!here.contains(c), langs::name(c)));
    for code in all {
        list.append(&row(bar, code));
    }
    list.set_placeholder(Some(&gtk::Label::builder().label("Not Found").margin_top(18).margin_bottom(18).css_classes(["dim-label"]).build()));
    let s = search.clone();
    list.set_filter_func(move |r| r.downcast_ref::<adw::ActionRow>().is_none_or(|r| r.title().to_lowercase().contains(&s.text().trim().to_lowercase())));
    search.connect_search_changed(move |_| list.invalidate_filter());
    let view = adw::ToolbarView::builder().content(&page).build();
    view.add_top_bar(&adw::HeaderBar::new());
    let d = adw::Dialog::builder().title("Languages").content_width(460).content_height(620).child(&view).build();
    d.present(Some(over));
    d
}

fn row(bar: &Rc<Bar>, code: &'static str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(langs::name(code)).build();
    let bar_of = gtk::ProgressBar::builder().valign(gtk::Align::Center).width_request(80).visible(false).build();
    let button = gtk::Button::builder().valign(gtk::Align::Center).css_classes(["flat", "circular"]).build();
    r.add_suffix(&bar_of);
    r.add_suffix(&button);
    let show = {
        let (bar, r, button) = (Rc::downgrade(bar), r.clone(), button.clone());
        move || {
            let Some(bar) = bar.upgrade() else { return };
            let s = &bar.translator.shelf;
            let parts = parts(&bar, code);
            let mb = |n: u64| format!("{} MB", (n as f64 / 1e6).ceil());
            let read = if langs::letters(code).can_be_read() { "" } else { " · not from pictures" };
            if parts.is_empty() {
                r.set_subtitle(&format!("{} on this computer{read}", mb(s.taken(code))));
                button.set_icon_name("user-trash-symbolic");
                button.set_tooltip_text(Some("Remove"));
            } else {
                r.set_subtitle(&format!("{}{read}", mb(s.size(&parts))));
                button.set_icon_name("folder-download-symbolic");
                button.set_tooltip_text(Some("Download"));
            }
        }
    };
    show();
    let stop: Rc<RefCell<Option<Arc<AtomicBool>>>> = Rc::default();
    let (weak, r2) = (Rc::downgrade(bar), r.downgrade());
    button.connect_clicked(move |b| {
        let Some(bar) = weak.upgrade() else { return };
        if let Some(s) = stop.borrow().as_ref() {
            return s.store(true, Ordering::Relaxed);
        }
        let parts = parts(&bar, code);
        if parts.is_empty() {
            bar.translator.shelf.remove(code);
            bar.again();
            return show();
        }
        let end = Arc::new(AtomicBool::new(false));
        stop.replace(Some(end.clone()));
        bar_of.set_fraction(0.0);
        bar_of.set_visible(true);
        b.set_icon_name("process-stop-symbolic");
        b.set_tooltip_text(Some("Cancel"));
        let (tx, rx) = async_channel::bounded::<f64>(4);
        let (t, e) = (bar.translator.clone(), end.clone());
        let work = gio::spawn_blocking(move || t.shelf.get(&parts, &mut |p| { let _ = tx.try_send(p); }, &e));
        let (weak, bar_of, stop, show, r2) = (Rc::downgrade(&bar), bar_of.clone(), stop.clone(), show.clone(), r2.clone());
        glib::spawn_future_local(async move {
            while let Ok(p) = rx.recv().await {
                bar_of.set_fraction(p.min(1.0));
            }
            let done = work.await.unwrap_or_else(|_| Err("stopped".into()));
            stop.replace(None);
            bar_of.set_visible(false);
            show();
            if let (Err(e), Some(r), false) = (&done, r2.upgrade(), end.load(Ordering::Relaxed)) {
                r.set_subtitle(&format!("That did not work: {}", glib::markup_escape_text(e)));
            }
            if let (Ok(()), Some(b)) = (done, weak.upgrade()) {
                b.again();
            }
        });
    });
    r
}

/// Both ways, as far as they exist, and what reads it.
fn parts(bar: &Rc<Bar>, code: &str) -> Vec<Part> {
    let s = &bar.translator.shelf;
    let mut all: Vec<Part> = [(code, "en"), ("en", code)].into_iter().filter(|(a, b)| s.can(a, b)).flat_map(|(a, b)| s.missing(a, b)).collect();
    if !all.is_empty() && langs::letters(code).can_be_read() {
        all.extend(s.missing_to_read(code));
    }
    all
}
