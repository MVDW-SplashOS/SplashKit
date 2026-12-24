//! Small pieces every SplashOS app needs: starting the application, its
//! stylesheet, actions, the about dialog, and a file with its settings.

use adw::prelude::*;
use gtk::{gdk, gio, glib};

/// An application whose activation builds one window, with a clean exit on
/// SIGTERM (the session ends apps that way).
pub fn application(id: &str, flags: gio::ApplicationFlags) -> adw::Application {
    let app = adw::Application::builder().application_id(id).flags(flags).build();
    let a = app.clone();
    glib::unix_signal_add_local(15, move || {
        a.quit();
        glib::ControlFlow::Break
    });
    app
}

/// The app's stylesheet, on top of SplashAdwaita.
pub fn style(css: &str) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(css);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

/// `app.about`, the same in every SplashOS app: `about!(app, ID, "Weather")`.
/// The version and the addresses are those of the crate that calls it.
#[macro_export]
macro_rules! about {
    ($app:expr, $id:expr, $name:expr) => {
        $crate::add_about($app, $id, $name, env!("CARGO_PKG_VERSION"), env!("CARGO_PKG_REPOSITORY"))
    };
}

/// What [`about!`] does; `source` is the address of the repository.
pub fn add_about(app: &adw::Application, id: &'static str, name: &'static str, version: &'static str, source: &'static str) {
    let a = app.clone();
    action(app, app, "app", "about", &[], move || {
        let dialog = adw::AboutDialog::builder()
            .application_icon(id)
            .application_name(name)
            .developer_name("SplashOS")
            .version(version)
            .website(source)
            .issue_url(format!("{source}/issues"))
            .license_type(gtk::License::Gpl30)
            .build();
        dialog.present(a.active_window().as_ref());
    });
}

/// An action without a parameter on `map`, with its shortcuts.
pub fn action(app: &adw::Application, map: &impl IsA<gio::ActionMap>, scope: &str, name: &str, keys: &[&str], f: impl Fn() + 'static) -> gio::SimpleAction {
    let action = gio::SimpleAction::new(name, None);
    action.connect_activate(move |_, _| f());
    map.add_action(&action);
    if !keys.is_empty() {
        app.set_accels_for_action(&format!("{scope}.{name}"), keys);
    }
    action
}

/// A flat icon button for header bars.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).build()
}

/// Renders `widget` into a PNG (the README pictures and the GUI tests).
pub fn screenshot(widget: &impl IsA<gtk::Widget>, path: &std::path::Path) -> bool {
    let widget = widget.upcast_ref::<gtk::Widget>();
    let (w, h) = (widget.width(), widget.height());
    let Some(renderer) = widget.native().and_then(|n| n.renderer()) else { return false };
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(widget)).snapshot(&snapshot, w as f64, h as f64);
    let Some(node) = snapshot.to_node() else { return false };
    renderer.render_texture(&node, None).save_to_png(path).is_ok()
}

/// Remembered settings: `~/.config/<app>/settings.ini`. The values live in
/// one group; a missing or damaged file just means defaults.
pub struct Settings {
    file: glib::KeyFile,
    path: std::path::PathBuf,
}

const GROUP: &str = "Settings";

impl Settings {
    pub fn open(app: &str) -> Settings {
        let path = glib::user_config_dir().join(app).join("settings.ini");
        let file = glib::KeyFile::new();
        let _ = file.load_from_file(&path, glib::KeyFileFlags::NONE);
        Settings { file, path }
    }

    pub fn string(&self, key: &str) -> Option<String> {
        self.file.string(GROUP, key).ok().map(Into::into)
    }

    pub fn int(&self, key: &str, default: i32) -> i32 {
        self.file.integer(GROUP, key).unwrap_or(default)
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.file.boolean(GROUP, key).unwrap_or(default)
    }

    pub fn set_string(&self, key: &str, value: &str) {
        self.file.set_string(GROUP, key, value);
        self.save();
    }

    pub fn set_int(&self, key: &str, value: i32) {
        self.file.set_integer(GROUP, key, value);
        self.save();
    }

    pub fn set_bool(&self, key: &str, value: bool) {
        self.file.set_boolean(GROUP, key, value);
        self.save();
    }

    fn save(&self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = self.file.save_to_file(&self.path) {
            glib::g_warning!("splash", "cannot save {}: {e}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_stay() {
        let name = format!("splash-ui-test-{}", std::process::id());
        let s = Settings::open(&name);
        assert_eq!((s.int("width", 7), s.bool("dark", true), s.string("name")), (7, true, None));
        s.set_int("width", 9);
        s.set_bool("dark", false);
        s.set_string("name", "a;b");
        let s = Settings::open(&name);
        assert_eq!((s.int("width", 7), s.bool("dark", true), s.string("name").as_deref()), (9, false, Some("a;b")));
        std::fs::remove_dir_all(s.path.parent().unwrap()).unwrap();
    }
}
