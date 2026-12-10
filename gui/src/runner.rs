//! Running the `isolate` CLI. Everything that needs root goes through
//! pkexec (the GUI password popup), falling back to sudo/doas inside the
//! embedded terminal. Output goes to a real terminal (VTE), so progress bars,
//! colors and password prompts all just work.

use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::path::{Path, PathBuf};
use vte::prelude::*;

use crate::Ui;

fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?
        .to_str()?
        .split(':')
        .map(|d| Path::new(d).join(cmd))
        .find(|p| p.is_file())
}

/// Absolute path to the `isolate` CLI (pkexec insists on absolute paths).
pub fn isolate_bin() -> String {
    if let Ok(p) = std::env::var("ISOLATE_BIN") {
        return p;
    }
    if let Some(p) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("isolate")))
        .filter(|p| p.is_file())
    {
        return p.display().to_string();
    }
    which("isolate").map(|p| p.display().to_string()).unwrap_or_else(|| "isolate".into())
}

/// argv for running `isolate <args>` as root.
pub fn elevated(args: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        if let Some(p) = which("pkexec") {
            v.push(p.display().to_string());
        } else if let Some(p) = which("sudo") {
            v.push(p.display().to_string());
        } else if let Some(p) = which("doas") {
            v.push(p.display().to_string());
        }
    }
    v.push(isolate_bin());
    v.extend(args.iter().map(|s| s.to_string()));
    v
}

pub fn new_terminal() -> vte::Terminal {
    let t = vte::Terminal::new();
    t.set_vexpand(true);
    t.set_hexpand(true);
    t.set_scrollback_lines(20_000);
    t.set_font(Some(&pango::FontDescription::from_string("Monospace 11")));
    t.set_size_request(-1, 300);
    t
}

/// Wrap a terminal so it looks like a rounded card with some padding.
pub fn terminal_card(t: &vte::Terminal) -> gtk::Frame {
    let frame = gtk::Frame::new(None);
    frame.add_css_class("terminal-card");
    frame.set_child(Some(t));
    frame
}

/// Spawn argv in the terminal. `on_exit(success)` runs when it finishes.
pub fn spawn(t: &vte::Terminal, argv: &[String], on_exit: impl Fn(bool) + 'static) {
    let shown = argv.join(" ");
    t.feed(format!("\x1b[2m$ {shown}\x1b[0m\r\n").as_bytes());
    let argv_refs: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();

    // one-shot exit handler (the signal is per terminal, so swap it each spawn)
    let on_exit = std::rc::Rc::new(on_exit);
    let handler: std::rc::Rc<std::cell::RefCell<Option<glib::SignalHandlerId>>> = Default::default();
    {
        let handler2 = handler.clone();
        let on_exit = on_exit.clone();
        let id = t.connect_child_exited(move |t, status| {
            let ok = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
            if let Some(id) = handler2.borrow_mut().take() {
                t.disconnect(id);
            }
            on_exit(ok);
        });
        *handler.borrow_mut() = Some(id);
    }

    let t2 = t.clone();
    t.spawn_async(
        vte::PtyFlags::DEFAULT,
        None,
        &argv_refs,
        &[],
        glib::SpawnFlags::DEFAULT,
        || {},
        -1,
        None::<&gio::Cancellable>,
        move |res| {
            if let Err(e) = res {
                t2.feed(format!("\r\n\x1b[31mcouldn't start it: {e}\x1b[0m\r\n").as_bytes());
                if let Some(id) = handler.borrow_mut().take() {
                    t2.disconnect(id);
                }
                on_exit(false);
            }
        },
    );
}

/// A page that runs one root step and shows its output, then offers
/// "Continue" on success or "Back" on failure.
pub fn run_task(ui: &Ui, title: &str, argv: Vec<String>, on_continue: impl Fn(&Ui) + 'static) {
    let term = new_terminal();

    let spinner = gtk::Spinner::new();
    spinner.start();
    let status = gtk::Label::builder()
        .label("Working on it… (you might get a password popup)")
        .xalign(0.0)
        .hexpand(true)
        .build();
    status.add_css_class("heading");
    let cont = gtk::Button::builder().label("Continue").visible(false).build();
    cont.add_css_class("suggested-action");
    cont.add_css_class("pill");
    let back = gtk::Button::builder().label("Back").visible(false).build();
    back.add_css_class("pill");

    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    top.append(&spinner);
    top.append(&status);
    top.append(&back);
    top.append(&cont);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(12);
    body.set_margin_bottom(18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.append(&top);
    body.append(&terminal_card(&term));

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&body));
    let page = adw::NavigationPage::new(&tv, title);
    ui.nav.push(&page);

    {
        let ui = ui.clone();
        cont.connect_clicked(move |_| on_continue(&ui));
    }
    {
        let ui = ui.clone();
        back.connect_clicked(move |_| {
            ui.nav.pop();
        });
    }

    spawn(&term, &argv, move |ok| {
        spinner.stop();
        spinner.set_visible(false);
        if ok {
            status.set_label("Done ✅");
            cont.set_visible(true);
            cont.grab_focus();
        } else {
            status.set_label("That didn't work ❌ check the output below");
            back.set_visible(true);
        }
    });
}
