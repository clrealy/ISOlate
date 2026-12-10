//! ISOlate GUI 🧊 — get in the ISO, but with buttons.
//!
//! Runs as you. Anything that needs root (open/new/chroot/build) runs the
//! `isolate` CLI through pkexec in an embedded terminal.

mod pages;
mod runner;

use adw::prelude::*;

pub const APP_ID: &str = "dev.clrealy.ISOlate";

const CSS: &str = "
.terminal-card {
    border-radius: 12px;
    padding: 8px;
    background: #1e1e1e;
}
.terminal-card > vte-terminal { background: transparent; }
";

/// Handles every page needs.
#[derive(Clone)]
pub struct Ui {
    pub win: adw::ApplicationWindow,
    pub nav: adw::NavigationView,
    pub toasts: adw::ToastOverlay,
}

impl Ui {
    pub fn toast(&self, msg: &str) {
        self.toasts.add_toast(adw::Toast::new(msg));
    }
}

fn main() -> gtk::glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_startup(|_| {
        let provider = gtk::CssProvider::new();
        #[allow(deprecated)] // load_from_string needs GTK 4.12
        provider.load_from_data(CSS);
        let display = gtk::gdk::Display::default().expect("no display");
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        // installed: <prefix>/share/icons is already in the theme path.
        // running from a build/source folder: find our icon next to the source.
        let theme = gtk::IconTheme::for_display(&display);
        if let Some(prefix) = std::env::current_exe().ok().and_then(|e| e.parent()?.parent().map(|p| p.to_path_buf())) {
            theme.add_search_path(prefix.join("share/icons"));
        }
        theme.add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
        gtk::Window::set_default_icon_name(APP_ID);
    });

    app.connect_activate(|app| {
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder()
            .application(app)
            .title("ISOlate")
            .default_width(960)
            .default_height(720)
            .content(&toasts)
            .build();
        let ui = Ui { win: win.clone(), nav: nav.clone(), toasts };
        nav.add(&pages::home(&ui));
        win.present();
        if let Ok(spec) = std::env::var("ISOLATE_GUI_PAGE") {
            pages::jump(&ui, &spec);
        }
    });

    app.run()
}
