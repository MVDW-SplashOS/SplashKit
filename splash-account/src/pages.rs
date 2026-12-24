//! The rows of the account, and its dialogs.

use crate::session::{Device, Me, Session, Wrong};
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};

/// For `splash_ui::style`.
pub const STYLE: &str = ".recovery-code { font-family: monospace; font-size: 1.25em; font-weight: bold; padding: 18px; }";

/// The server knows a proof made of it and could try passwords: not too easy.
const SHORTEST: usize = 10;

/// Where the rows are.
pub trait Host {
    /// The address of the server.
    fn server(&self) -> String;
    /// What this device is called.
    fn me(&self) -> Me;
    fn load(&self) -> Option<Session>;
    /// Somebody signed in, or out; or changed something.
    fn save(&self, s: Option<&Session>);
    /// Whether to propose to stay signed in; None: always, without asking.
    fn stays(&self) -> Option<bool> {
        None
    }
    /// What somebody chose, before `save`.
    fn stay(&self, _on: bool) {}
}

type Later<T> = Pin<Box<dyn Future<Output = T>>>;

pub struct Account {
    me: Weak<Account>,
    host: Rc<dyn Host>,
    session: RefCell<Option<Session>>,
    /// who it is, or the way in
    pub who: adw::PreferencesGroup,
    /// only when somebody is signed in
    pub devices: adw::PreferencesGroup,
    pub safety: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::ActionRow>>,
    listed: RefCell<Vec<adw::ActionRow>>,
    /// where the dialogs are when the rows are not on the screen
    over: glib::WeakRef<gtk::Widget>,
    /// when somebody signed in
    then: RefCell<Option<Box<dyn FnOnce()>>>,
}

fn button(label: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
    if !class.is_empty() {
        b.add_css_class(class);
    }
    b
}

fn row(title: &str, about: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(title).subtitle(about).use_markup(false).build()
}

fn toast(near: &impl IsA<gtk::Widget>, text: &str) {
    let over = near.ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>();
    let t = adw::Toast::builder().title(text).use_markup(false).build();
    match over {
        Some(o) => o.add_toast(t),
        None => {
            let d = adw::AlertDialog::new(None, Some(text));
            d.add_response("ok", "OK");
            d.present(Some(near));
        }
    }
}

/// How long ago a device was there, in words.
pub fn ago(seen: i64) -> String {
    let s = (glib::real_time() / 1_000_000 - seen).max(0);
    match (s / 60, s / 3600, s / 86400) {
        (0..=14, ..) => "Active now".into(),
        (_, 0, _) => "Active in the last hour".into(),
        (_, _, 0) => "Active today".into(),
        (_, _, 1) => "Active yesterday".into(),
        (_, _, d @ 2..=59) => format!("Active {d} days ago"),
        (_, _, d) => format!("Active {} months ago", d / 30),
    }
}

/// A dialog with a few things to fill in. `go` gets them; it closes when that
/// is well, and says what is wrong when it is not.
struct Form {
    dialog: adw::Dialog,
    page: gtk::Box,
}

type Go = Rc<dyn Fn(Vec<String>) -> Later<Result<(), String>>>;

fn form(title: &str, about: &str, fields: &[(&str, bool, &str)], action: &str, class: &str, go: Go) -> Form {
    let dialog = adw::Dialog::builder().title(title).content_width(420).build();
    let page = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).margin_top(12).margin_bottom(24).margin_start(18).margin_end(18).build();
    let group = adw::PreferencesGroup::builder().description(about).build();
    let entries: Vec<adw::EntryRow> = fields.iter().map(|(t, secret, with)| {
        let e: adw::EntryRow = if *secret { adw::PasswordEntryRow::new().upcast() } else { adw::EntryRow::new() };
        e.set_title(t);
        if *t == "Email Address" {
            e.set_input_purpose(gtk::InputPurpose::Email);
        }
        e.set_text(with);
        group.add(&e);
        e
    }).collect();
    page.append(&group);

    let wrong = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["error"]).visible(false).build();
    let spinner = gtk::Spinner::builder().visible(false).build();
    let press = button(action, "pill");
    press.add_css_class(class);
    press.set_halign(gtk::Align::Center);
    let below = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    below.append(&wrong);
    below.append(&spinner);
    below.append(&press);
    let end = adw::PreferencesGroup::new();
    end.add(&below);
    page.append(&end);

    let full = { let (e, p) = (entries.clone(), press.clone()); move || p.set_sensitive(e.iter().all(|e| !e.text().trim().is_empty())) };
    full();
    let start = {
        let (dialog, entries, press) = (dialog.downgrade(), entries.clone(), press.clone());
        move || {
            if !press.is_sensitive() {
                return;
            }
            let Some(dialog) = dialog.upgrade() else { return };
            let (press, wrong, spinner, entries) = (press.clone(), wrong.clone(), spinner.clone(), entries.clone());
            let work = go(entries.iter().map(|e| e.text().to_string()).collect());
            let busy = move |on: bool| {
                press.set_sensitive(!on);
                entries.iter().for_each(|e| e.set_sensitive(!on));
                spinner.set_visible(on);
                spinner.set_spinning(on);
            };
            wrong.set_visible(false);
            // an entry that is in use does not like to be switched off
            dialog.set_focus(gtk::Widget::NONE);
            busy(true);
            glib::spawn_future_local(async move {
                let r = work.await;
                busy(false);
                match r {
                    Ok(()) => drop(dialog.close()),
                    Err(e) => {
                        wrong.set_label(&e);
                        wrong.set_visible(true);
                    }
                }
            });
        }
    };
    let s = start.clone();
    press.connect_clicked(move |_| s());
    for (i, e) in entries.iter().enumerate() {
        let f = full.clone();
        e.connect_changed(move |_| f());
        let (next, s) = (entries.get(i + 1).cloned(), start.clone());
        e.connect_entry_activated(move |_| match &next {
            Some(n) => drop(n.grab_focus()),
            None => s(),
        });
    }

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    // as high as it is, and it scrolls when that does not fit
    view.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(&page).build()));
    dialog.set_child(Some(&view));
    if let Some(e) = entries.iter().find(|e| e.text().is_empty()) {
        dialog.set_focus(Some(e));
    }
    Form { dialog, page }
}

/// A new password, twice the same.
fn fine(new: &str, again: &str) -> Result<(), String> {
    if new.chars().count() < SHORTEST {
        Err(format!("Use at least {SHORTEST} characters. A few words are easy to remember."))
    } else if new != again {
        Err("The two passwords are not the same.".into())
    } else {
        Ok(())
    }
}

impl Account {
    pub fn new(host: Rc<dyn Host>) -> Rc<Account> {
        let group = |title: &str, about: &str| adw::PreferencesGroup::builder().title(title).description(about).build();
        let a = Rc::new_cyclic(|me| Account {
            me: me.clone(),
            session: RefCell::new(host.load()),
            host,
            who: group("SplashOS Account", ""),
            devices: group("Your Devices", ""),
            safety: group("Security", ""),
            rows: RefCell::default(),
            listed: RefCell::default(),
            over: glib::WeakRef::new(),
            then: RefCell::default(),
        });
        a.make_safety();
        a.show();
        a
    }

    pub fn session(&self) -> Option<Session> {
        self.session.borrow().clone()
    }

    fn set(&self, s: Option<Session>) {
        self.host.save(s.as_ref());
        self.session.replace(s);
        self.show();
    }

    /// Asks the server for what may have changed elsewhere.
    pub fn refresh(self: &Rc<Self>) {
        let Some(mut s) = self.session() else { return };
        let me = self.clone();
        glib::spawn_future_local(async move {
            let r = s.refresh().await;
            // somebody else by now
            if me.session().is_none_or(|n| n.email != s.email) {
                return;
            }
            match r {
                Ok(()) if me.session().as_ref() != Some(&s) => me.set(Some(s)),
                Ok(()) => me.list().await,
                Err(e) => me.wrong(e),
            }
        });
    }

    /// Where the reader is: `safety` may be in a dialog over `who`.
    fn say(&self, text: &str) {
        if self.safety.is_mapped() { toast(&self.safety, text) } else { toast(&self.place(), text) }
    }

    fn place(&self) -> gtk::Widget {
        self.over.upgrade().filter(|_| !self.who.is_mapped()).unwrap_or_else(|| self.who.clone().upcast())
    }

    /// Signing in from another page: the dialogs come over `over`, and `then`
    /// goes on when somebody signed in.
    pub fn sign_in_over(self: &Rc<Self>, over: &impl IsA<gtk::Widget>, new: bool, then: impl FnOnce() + 'static) {
        self.over.set(Some(over.upcast_ref()));
        self.then.replace(Some(Box::new(then)));
        if new { self.ask_create() } else { self.ask_sign_in() }
    }

    /// When the dialog is away.
    fn go_on(&self) {
        if let Some(f) = self.then.take() {
            glib::timeout_add_local_once(std::time::Duration::from_millis(300), f);
        }
    }

    /// Whether to stay signed in, above the button.
    fn ask_to_stay(&self, f: &Form) {
        let Some(on) = self.host.stays() else { return };
        self.host.stay(on);
        let r = adw::SwitchRow::builder().title("Stay Signed In").subtitle("Not on a device of somebody else").active(on).build();
        let host = self.host.clone();
        r.connect_active_notify(move |r| host.stay(r.is_active()));
        let g = adw::PreferencesGroup::new();
        g.add(&r);
        f.page.insert_child_after(&g, f.page.first_child().as_ref());
    }

    fn wrong(&self, e: Wrong) {
        if e == Wrong::SignedOut {
            self.set(None);
        }
        self.say(&e.to_string());
    }

    fn show(&self) {
        for r in self.rows.take() {
            self.who.remove(&r);
        }
        let s = self.session();
        self.devices.set_visible(s.is_some());
        self.safety.set_visible(s.is_some());
        let add = |r: adw::ActionRow| {
            self.who.add(&r);
            self.rows.borrow_mut().push(r);
        };
        let press = |b: &gtk::Button, f: fn(&Rc<Account>)| {
            let me = self.me.clone();
            b.connect_clicked(move |_| if let Some(a) = me.upgrade() { f(&a) });
        };
        match s {
            None => {
                self.who.set_description(Some("One account for all your devices and the website. SplashOS works just as well without one."));
                let (new, old) = (row("New Here?", "Your email address and a password are enough"), row("Already Have an Account?", ""));
                let (b1, b2) = (button("Create Account…", "suggested-action"), button("Sign In…", ""));
                press(&b1, Account::ask_create);
                press(&b2, |a| a.ask_sign_in());
                new.add_suffix(&b1);
                old.add_suffix(&b2);
                add(new);
                add(old);
            }
            Some(s) => {
                self.who.set_description(None);
                let name = if s.name.is_empty() { s.email.clone() } else { s.name.clone() };
                let r = row(&name, &s.email);
                r.add_prefix(&adw::Avatar::new(48, Some(&name), true));
                let (edit, out) = (gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text("Change Your Name").valign(gtk::Align::Center).css_classes(["flat"]).build(), button("Sign Out", ""));
                press(&edit, Account::ask_name);
                press(&out, Account::sign_out);
                r.add_suffix(&edit);
                r.add_suffix(&out);
                add(r);
                if let Some(me) = self.me.upgrade() {
                    glib::spawn_future_local(async move { me.list().await });
                }
            }
        }
    }

    async fn list(self: &Rc<Self>) {
        let Some(s) = self.session() else { return };
        let all = match s.devices().await {
            Ok(all) => all,
            Err(Wrong::SignedOut) => return self.wrong(Wrong::SignedOut),
            Err(e) => {
                self.devices.set_description(Some(&e.to_string()));
                return;
            }
        };
        self.devices.set_description(None);
        for r in self.listed.take() {
            self.devices.remove(&r);
        }
        for d in all {
            let r = row(&d.name, &if d.this { "This device".to_string() } else { ago(d.seen) });
            r.add_prefix(&gtk::Image::from_icon_name(if d.browser { "web-browser-symbolic" } else { "computer-symbolic" }));
            if !d.this {
                let b = button("Sign Out", "flat");
                let (me, d) = (self.me.clone(), d.clone());
                b.connect_clicked(move |_| if let Some(a) = me.upgrade() { a.ask_put_out(&d) });
                r.add_suffix(&b);
            }
            self.devices.add(&r);
            self.listed.borrow_mut().push(r);
        }
    }

    fn make_safety(self: &Rc<Self>) {
        for (title, about, f) in [
            ("Change Password", "Your other devices have to sign in again", Account::ask_password as fn(&Rc<Account>)),
            ("New Recovery Code", "When you lost the old one, or somebody saw it", Account::ask_code),
            ("Delete Account", "With everything your devices keep in it", Account::ask_delete),
        ] {
            let r = row(title, about);
            r.set_activatable(true);
            r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let me = self.me.clone();
            r.connect_activated(move |_| if let Some(a) = me.upgrade() { f(&a) });
            self.safety.add(&r);
        }
    }

    /// Runs `f` with what was filled in, for as long as there is somebody.
    fn go<F>(self: &Rc<Self>, f: impl Fn(Rc<Account>, Vec<String>) -> F + 'static) -> Go
    where
        F: Future<Output = Result<(), String>> + 'static,
    {
        let me = self.clone();
        Rc::new(move |v| Box::pin(f(me.clone(), v)))
    }

    pub fn ask_create(self: &Rc<Self>) {
        let go = self.go(|a, v| async move {
            fine(&v[2], &v[3])?;
            let (s, code) = Session::create(&a.host.server(), &v[0], &v[1], &v[2], &a.host.me()).await.map_err(|e| e.to_string())?;
            a.set(Some(s));
            a.show_code(&code);
            Ok(())
        });
        let about = "The password never leaves this device. The server keeps what is in your account without being able to read it.";
        let f = form("Create Account", about, &[("Email Address", false, ""), ("Your Name", false, ""), ("Password", true, ""), ("Password Again", true, "")], "Create Account", "suggested-action", go);
        self.ask_to_stay(&f);
        f.dialog.present(Some(&self.place()));
    }

    pub fn ask_sign_in(self: &Rc<Self>) {
        let go = self.go(|a, v| async move {
            let s = Session::sign_in(&a.host.server(), &v[0], &v[1], &a.host.me()).await.map_err(|e| e.to_string())?;
            a.set(Some(s));
            a.go_on();
            Ok(())
        });
        let f = form("Sign In", "", &[("Email Address", false, ""), ("Password", true, "")], "Sign In", "suggested-action", go);
        self.ask_to_stay(&f);
        let forgot = button("Forgot Your Password?", "flat");
        forgot.set_halign(gtk::Align::Center);
        let (me, d) = (self.me.clone(), f.dialog.downgrade());
        forgot.connect_clicked(move |_| {
            if let (Some(a), Some(d)) = (me.upgrade(), d.upgrade()) {
                d.close();
                a.ask_rescue();
            }
        });
        let g = adw::PreferencesGroup::new();
        g.add(&forgot);
        f.page.append(&g);
        f.dialog.present(Some(&self.place()));
    }

    fn ask_rescue(self: &Rc<Self>) {
        let go = self.go(|a, v| async move {
            fine(&v[2], &v[3])?;
            let s = Session::rescue(&a.host.server(), &v[0], &v[1], &v[2], &a.host.me()).await.map_err(|e| e.to_string())?;
            a.set(Some(s));
            a.go_on();
            Ok(())
        });
        let about = "With the recovery code you got when you made the account. Without it nobody can open the account, and we cannot either. On a device that is still signed in you can see everything that is in it.";
        let f = form("Forgot Password", about, &[("Email Address", false, ""), ("Recovery Code", false, ""), ("New Password", true, ""), ("New Password Again", true, "")], "Set New Password", "suggested-action", go);
        self.ask_to_stay(&f);
        f.dialog.present(Some(&self.place()));
    }

    fn ask_name(self: &Rc<Self>) {
        let Some(s) = self.session() else { return };
        let go = self.go(|a, v| async move {
            let mut s = a.session().ok_or("")?;
            s.rename(&v[0]).await.map_err(|e| e.to_string())?;
            a.set(Some(s));
            Ok(())
        });
        form("Your Name", "", &[("Name", false, &s.name)], "Save", "suggested-action", go).dialog.present(Some(&self.place()));
    }

    fn ask_password(self: &Rc<Self>) {
        let go = self.go(|a, v| async move {
            fine(&v[1], &v[2])?;
            let s = a.session().ok_or("")?;
            s.change_password(&v[0], &v[1]).await.map_err(own)?;
            a.list().await;
            a.say("The password is changed");
            Ok(())
        });
        form("Change Password", "Your other devices have to sign in again.", &[("Password", true, ""), ("New Password", true, ""), ("New Password Again", true, "")], "Change Password", "suggested-action", go).dialog.present(Some(&self.place()));
    }

    fn ask_code(self: &Rc<Self>) {
        let go = self.go(|a, v| async move {
            let code = a.session().ok_or("")?.new_code(&v[0]).await.map_err(own)?;
            a.show_code(&code);
            Ok(())
        });
        form("New Recovery Code", "The old one no longer works after this.", &[("Password", true, "")], "Make a New Code", "suggested-action", go).dialog.present(Some(&self.place()));
    }

    fn ask_delete(self: &Rc<Self>) {
        let go = self.go(|a, v| async move {
            a.session().ok_or("")?.delete(&v[0]).await.map_err(own)?;
            a.set(None);
            a.say("The account is deleted");
            Ok(())
        });
        form("Delete Account", "The account and everything in it goes away for good. What is on your devices stays there.", &[("Password", true, "")], "Delete Account", "destructive-action", go).dialog.present(Some(&self.place()));
    }

    fn ask_put_out(self: &Rc<Self>, d: &Device) {
        let q = adw::AlertDialog::new(Some(&format!("Sign Out {}?", d.name)), Some("It keeps what is on it, but no longer gets anything new. If it was stolen, change your password too."));
        q.add_responses(&[("cancel", "Cancel"), ("out", "Sign Out")]);
        q.set_response_appearance("out", adw::ResponseAppearance::Destructive);
        q.set_close_response("cancel");
        let (me, id) = (self.clone(), d.id);
        q.connect_response(Some("out"), move |_, _| {
            let me = me.clone();
            glib::spawn_future_local(async move {
                let Some(s) = me.session() else { return };
                match s.sign_out_device(id).await {
                    Ok(()) => me.list().await,
                    Err(e) => me.wrong(e),
                }
            });
        });
        q.present(Some(&self.place()));
    }

    fn sign_out(self: &Rc<Self>) {
        let Some(s) = self.session() else { return };
        let me = self.clone();
        glib::spawn_future_local(async move {
            let r = s.sign_out().await;
            // also without a connection: it goes from here in any case
            me.set(None);
            if r.is_err() {
                me.say("Signed out here. The server will notice later.");
            }
        });
    }

    /// The only time it is shown.
    fn show_code(&self, code: &str) {
        let d = adw::AlertDialog::new(Some("Your Recovery Code"), Some("Write this down and keep it in a safe place. It opens your account when you forget your password. Nobody can give it to you again."));
        // in two lines that fit on a phone
        let (a, b) = code.split_at(code.len() / 2 + 3);
        let shown = gtk::Label::builder().label(format!("{}\n{b}", a.trim_end_matches('-'))).justify(gtk::Justification::Center).css_classes(["card", "recovery-code"]).build();
        let copy = button("Copy", "flat");
        let c = code.to_string();
        copy.connect_clicked(move |b| {
            b.clipboard().set_text(&c);
            b.set_label("Copied");
        });
        copy.set_halign(gtk::Align::Center);
        let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        all.append(&shown);
        all.append(&copy);
        d.set_extra_child(Some(&all));
        d.add_response("ok", "I Wrote It Down");
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        // not by accident
        d.set_can_close(false);
        let me = self.me.clone();
        d.connect_response(None, move |_, _| if let Some(a) = me.upgrade() { a.go_on() });
        d.present(Some(&self.place()));
    }
}

/// Somebody who is signed in gets only the password wrong.
fn own(e: Wrong) -> String {
    if e == Wrong::Password { "The password is not right.".into() } else { e.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert!(fine("short", "short").is_err() && fine("long enough", "long enougH").is_err() && fine("long enough", "long enough").is_ok());
        let now = glib::real_time() / 1_000_000;
        assert_eq!([0, 3000, 7200, 90_000, 86400 * 5, 86400 * 90].map(|s| ago(now - s)), ["Active now", "Active in the last hour", "Active today", "Active yesterday", "Active 5 days ago", "Active 3 months ago"]);
    }
}
