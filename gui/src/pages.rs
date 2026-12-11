//! The pages, Cubic style:
//!   Home -> Open ISO / From the void / Continue -> (runs) -> Project (chroot
//!   terminal) -> Build -> Done

use adw::prelude::*;
use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use vte::prelude::*;

use crate::runner::{self, elevated, new_terminal, run_task, spawn, terminal_card};
use crate::Ui;

const BASES: [&str; 7] = ["ubuntu", "debian", "arch", "fedora", "opensuse", "freebsd", "empty"];

fn example_release(base: &str) -> &'static str {
    match base {
        "ubuntu" => "resolute",
        "debian" => "trixie",
        "arch" => "rolling",
        "fedora" => "45",
        "opensuse" => "tumbleweed",
        "freebsd" => "15.1-RELEASE",
        _ => "",
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/tmp".into())
}

fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "my-distro".into() } else { s }
}

fn page(title: &str, content: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(content));
    adw::NavigationPage::new(&tv, title)
}

fn big_button(label: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .margin_top(12)
        .build();
    b.add_css_class("suggested-action");
    b.add_css_class("pill");
    b
}

/// A row showing a chosen path, with a "Choose…" button.
fn path_row(title: &str, initial: Option<&Path>) -> (adw::ActionRow, gtk::Button) {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(initial.map(|p| p.display().to_string()).unwrap_or_else(|| "nothing picked yet".into()))
        .subtitle_selectable(true)
        .build();
    let btn = gtk::Button::builder().label("Choose…").valign(gtk::Align::Center).build();
    row.add_suffix(&btn);
    (row, btn)
}

fn row_path(row: &adw::ActionRow) -> Option<PathBuf> {
    let s = row.subtitle()?.to_string();
    if s.starts_with('/') { Some(PathBuf::from(s)) } else { None }
}

// ------------------------------------------------------------------ home

pub fn home(ui: &Ui) -> adw::NavigationPage {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);

    let entries: [(&str, &str, &str); 3] = [
        ("Open an ISO", "Customize an existing distro ISO (Ubuntu, Debian, Arch, Fedora, openSUSE, FreeBSD…)", "media-optical-symbolic"),
        ("Build from the void", "Start a brand new distro from an empty folder 🕳️", "list-add-symbolic"),
        ("Continue a project", "Pick up an ISOlate work folder where you left off", "folder-open-symbolic"),
    ];
    for (i, (t, s, icon)) in entries.iter().enumerate() {
        let row = adw::ActionRow::builder().title(*t).subtitle(*s).activatable(true).build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let ui = ui.clone();
        row.connect_activated(move |_| match i {
            0 => ui.nav.push(&open_iso(&ui)),
            1 => ui.nav.push(&void(&ui)),
            _ => continue_project(&ui),
        });
        list.append(&row);
    }

    let clamp = adw::Clamp::builder().maximum_size(560).child(&list).build();
    let status = adw::StatusPage::builder()
        .icon_name("dev.clrealy.ISOlate")
        .title("ISOlate")
        .description("Get in the ISO. 🧊")
        .child(&clamp)
        .build();
    // the app icon might not be installed when running from a build folder
    if !gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap()).has_icon("dev.clrealy.ISOlate") {
        status.set_icon_name(Some("media-optical-symbolic"));
    }
    // missing tools? say so up front instead of failing halfway through
    let banner = adw::Banner::builder()
        .title("Some tools ISOlate needs aren't installed")
        .button_label("See what's missing")
        .revealed(false)
        .build();
    {
        let ui = ui.clone();
        banner.connect_button_clicked(move |_| {
            run_task(&ui, "Doctor", vec![runner::isolate_bin(), "doctor".into()], |ui| {
                ui.nav.pop();
            });
        });
    }
    {
        let banner = banner.clone();
        let bin = runner::isolate_bin();
        let handle = gio::spawn_blocking(move || std::process::Command::new(bin).arg("doctor").output());
        glib::spawn_future_local(async move {
            let ok = matches!(handle.await, Ok(Ok(out)) if out.status.success());
            banner.set_revealed(!ok);
        });
    }

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.add_top_bar(&banner);
    tv.set_content(Some(&status));
    let p = adw::NavigationPage::new(&tv, "ISOlate");
    p.set_tag(Some("home"));
    p
}

// ------------------------------------------------------------------ open ISO

fn open_iso(ui: &Ui) -> adw::NavigationPage {
    let group = adw::PreferencesGroup::builder()
        .title("Open an ISO")
        .description("ISOlate unpacks it so you can chroot in and change anything.")
        .build();
    let (iso_row, iso_btn) = path_row("ISO file", None);
    let detected = adw::ActionRow::builder().title("Detected").subtitle("—").build();
    let (work_row, work_btn) = path_row("Work folder", None);
    let layer = adw::EntryRow::builder().title("Layer to edit (layered Ubuntu only, optional)").build();
    group.add(&iso_row);
    group.add(&detected);
    group.add(&work_row);
    group.add(&layer);

    let go = big_button("Open ISO");
    go.set_sensitive(false);

    let prefs = adw::PreferencesPage::new();
    prefs.add(&group);
    let gbtn = adw::PreferencesGroup::new();
    gbtn.add(&go);
    prefs.add(&gbtn);

    {
        let ui = ui.clone();
        let (iso_row, work_row, detected, go) = (iso_row.clone(), work_row.clone(), detected.clone(), go.clone());
        iso_btn.connect_clicked(move |_| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("ISO images"));
            filter.add_pattern("*.iso");
            filter.add_pattern("*.ISO");
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dialog = gtk::FileDialog::builder().title("Pick an ISO").modal(true).filters(&filters).build();
            let (iso_row, work_row, detected, go) = (iso_row.clone(), work_row.clone(), detected.clone(), go.clone());
            dialog.open(Some(&ui.win), None::<&gio::Cancellable>, move |res| {
                let Some(path) = res.ok().and_then(|f| f.path()) else { return };
                iso_row.set_subtitle(&path.display().to_string());
                if row_path(&work_row).is_none() {
                    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let w = path.with_file_name(format!("{stem}-isolate"));
                    work_row.set_subtitle(&w.display().to_string());
                }
                go.set_sensitive(true);
                // `isolate detect` doesn't need root, run it in the background
                detected.set_subtitle("looking… 🔍");
                let bin = runner::isolate_bin();
                let handle = gio::spawn_blocking(move || {
                    std::process::Command::new(bin).arg("detect").arg(&path).output()
                });
                let detected = detected.clone();
                glib::spawn_future_local(async move {
                    let msg = match handle.await {
                        Ok(Ok(out)) if out.status.success() => {
                            String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").to_string()
                        }
                        _ => "couldn't tell what this is 💀".into(),
                    };
                    detected.set_subtitle(&msg);
                });
            });
        });
    }
    {
        let ui = ui.clone();
        let work_row = work_row.clone();
        work_btn.connect_clicked(move |_| pick_folder(&ui, &work_row, "Where should ISOlate work?"));
    }
    {
        let ui = ui.clone();
        go.connect_clicked(move |_| {
            let (Some(iso), Some(work)) = (row_path(&iso_row), row_path(&work_row)) else {
                ui.toast("pick an ISO and a work folder first");
                return;
            };
            let iso_s = iso.display().to_string();
            let work_s = work.display().to_string();
            let mut args = vec!["open", iso_s.as_str(), work_s.as_str()];
            let layer_txt = layer.text().to_string();
            if !layer_txt.trim().is_empty() {
                args.push("--layer");
                args.push(layer_txt.trim());
            }
            run_task(&ui, "Opening ISO", elevated(&args), move |ui| {
                ui.nav.push(&project(ui, &work));
            });
        });
    }
    page("Open an ISO", &prefs)
}

fn pick_folder(ui: &Ui, row: &adw::ActionRow, title: &str) {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    let row = row.clone();
    dialog.select_folder(Some(&ui.win), None::<&gio::Cancellable>, move |res| {
        if let Some(p) = res.ok().and_then(|f| f.path()) {
            row.set_subtitle(&p.display().to_string());
        }
    });
}

// ------------------------------------------------------------------ from the void

fn default_script(base: &str) -> String {
    if base == "freebsd" || base == "empty" {
        "#!/bin/sh\n# runs on the HOST during `isolate new`. $ROOTFS = your new system\nset -e\necho \"hello from the void 🕳️ ($ROOTFS)\"\n".into()
    } else {
        "#!/bin/sh\n# runs INSIDE your new system during `isolate new`\nset -e\necho \"hello from the void 🕳️\"\n# useradd -m -G sudo -s /bin/bash duck && echo duck:duck | chpasswd\n".into()
    }
}

fn void(ui: &Ui) -> adw::NavigationPage {
    let about = adw::PreferencesGroup::builder()
        .title("Your distro")
        .description("ISOlate builds it from an empty folder, then makes its first ISO.")
        .build();
    let name = adw::EntryRow::builder().title("Name").text("My Distro").build();
    let label = adw::EntryRow::builder().title("ISO label (no spaces, max 32)").text("MYDISTRO").build();
    let base = adw::ComboRow::builder()
        .title("Base")
        .model(&gtk::StringList::new(&BASES))
        .build();
    let release = adw::EntryRow::builder().title("Release").text(example_release("ubuntu")).build();
    let packages = adw::EntryRow::builder().title("Packages (space separated)").text("sudo nano network-manager").build();
    let cmdline = adw::EntryRow::builder().title("Extra kernel args (optional)").build();
    about.add(&name);
    about.add(&label);
    about.add(&base);
    about.add(&release);
    about.add(&packages);
    about.add(&cmdline);

    let script_group = adw::PreferencesGroup::builder()
        .title("Build script")
        .description("Runs inside your new system while it's being built.")
        .build();
    let buffer = gtk::TextBuffer::new(None);
    buffer.set_text(&default_script("ubuntu"));
    let view = gtk::TextView::builder()
        .buffer(&buffer)
        .monospace(true)
        .top_margin(10)
        .bottom_margin(10)
        .left_margin(10)
        .right_margin(10)
        .build();
    let scroll = gtk::ScrolledWindow::builder().child(&view).min_content_height(160).build();
    let frame = gtk::Frame::new(None);
    frame.set_child(Some(&scroll));
    frame.add_css_class("view");
    script_group.add(&frame);

    let folders = adw::PreferencesGroup::builder().title("Folders").build();
    let project_dir = home_dir().join("ISOlate").join("my-distro");
    let (proj_row, proj_btn) = path_row("Project folder (recipe + script)", Some(&project_dir));
    let (work_row, work_btn) = path_row("Work folder (the system gets built here)", Some(&project_dir.join("work")));
    folders.add(&proj_row);
    folders.add(&work_row);

    let go = big_button("Build from the void 🕳️");
    let gbtn = adw::PreferencesGroup::new();
    gbtn.add(&go);

    let prefs = adw::PreferencesPage::new();
    prefs.add(&about);
    prefs.add(&script_group);
    prefs.add(&folders);
    prefs.add(&gbtn);

    // base changed: new example release, packages, script, description
    {
        let (release, packages, buffer, script_group) =
            (release.clone(), packages.clone(), buffer.clone(), script_group.clone());
        base.connect_selected_notify(move |b| {
            let id = BASES[b.selected() as usize];
            release.set_text(example_release(id));
            packages.set_text(match id {
                "ubuntu" | "debian" => "sudo nano network-manager",
                "arch" => "sudo nano networkmanager",
                "fedora" | "opensuse" => "sudo nano NetworkManager",
                _ => "",
            });
            buffer.set_text(&default_script(id));
            script_group.set_description(Some(if id == "freebsd" || id == "empty" {
                "Runs on your computer with $ROOTFS pointing at the new system."
            } else {
                "Runs inside your new system while it's being built."
            }));
        });
    }
    // name changed: keep the folders following it (until you pick your own)
    {
        let (proj_row, work_row) = (proj_row.clone(), work_row.clone());
        name.connect_changed(move |e| {
            let p = home_dir().join("ISOlate").join(slug(&e.text()));
            proj_row.set_subtitle(&p.display().to_string());
            work_row.set_subtitle(&p.join("work").display().to_string());
        });
    }
    {
        let ui = ui.clone();
        let proj_row = proj_row.clone();
        proj_btn.connect_clicked(move |_| pick_folder(&ui, &proj_row, "Where should the recipe live?"));
    }
    {
        let ui = ui.clone();
        let work_row = work_row.clone();
        work_btn.connect_clicked(move |_| pick_folder(&ui, &work_row, "Where should the system get built?"));
    }
    {
        let ui = ui.clone();
        go.connect_clicked(move |_| {
            let lbl = label.text().to_string();
            let ok = !lbl.is_empty()
                && lbl.len() <= 32
                && lbl.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
            if !ok {
                ui.toast("label: 1-32 chars, letters/numbers/_-. only, no spaces");
                return;
            }
            let (Some(proj), Some(work)) = (row_path(&proj_row), row_path(&work_row)) else {
                ui.toast("pick the folders first");
                return;
            };
            let base_id = BASES[base.selected() as usize];
            let script = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
            let recipe = match write_recipe(
                &proj,
                &name.text(),
                &lbl,
                base_id,
                &release.text(),
                &packages.text(),
                &cmdline.text(),
                &script,
            ) {
                Ok(r) => r,
                Err(e) => {
                    ui.toast(&format!("couldn't write the recipe: {e}"));
                    return;
                }
            };
            let recipe_s = recipe.display().to_string();
            let work_s = work.display().to_string();
            run_task(&ui, "Building from the void", elevated(&["new", &recipe_s, &work_s]), move |ui| {
                ui.nav.push(&project(ui, &work));
            });
        });
    }
    page("From the void", &prefs)
}

#[allow(clippy::too_many_arguments)]
fn write_recipe(
    dir: &Path,
    name: &str,
    label: &str,
    base: &str,
    release: &str,
    packages: &str,
    cmdline: &str,
    script: &str,
) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir.join("overlay/etc"))?;
    let mut t = toml::Table::new();
    t.insert("name".into(), name.into());
    t.insert("label".into(), label.into());
    t.insert("base".into(), base.into());
    if !release.trim().is_empty() {
        t.insert("release".into(), release.trim().into());
    }
    let pkgs: Vec<toml::Value> = packages.split_whitespace().map(|p| p.into()).collect();
    t.insert("packages".into(), toml::Value::Array(pkgs));
    t.insert("files".into(), "overlay".into());
    t.insert("script".into(), "build.sh".into());
    if !cmdline.trim().is_empty() {
        t.insert("cmdline".into(), cmdline.trim().into());
    }
    let recipe = dir.join("isolate.toml");
    std::fs::write(
        &recipe,
        format!("# ISOlate recipe 🧊 (made with the GUI)\n{}", toml::to_string(&t).unwrap_or_default()),
    )?;
    let sh = dir.join("build.sh");
    std::fs::write(&sh, script)?;
    std::fs::set_permissions(&sh, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(dir.join("overlay/etc/isolate-release"), format!("{name}, built from the void with ISOlate 🧊\n"))?;
    Ok(recipe)
}

// ------------------------------------------------------------------ continue

fn continue_project(ui: &Ui) {
    let dialog = gtk::FileDialog::builder().title("Pick an ISOlate work folder").modal(true).build();
    let ui = ui.clone();
    dialog.select_folder(Some(&ui.win.clone()), None::<&gio::Cancellable>, move |res| {
        let Some(p) = res.ok().and_then(|f| f.path()) else { return };
        if state_of(&p).is_none() {
            ui.toast("that's not an ISOlate work folder 🤔");
            return;
        }
        ui.nav.push(&project(&ui, &p));
    });
}

struct ProjInfo {
    title: String,
    subtitle: String,
}

fn state_of(work: &Path) -> Option<ProjInfo> {
    let raw = std::fs::read_to_string(work.join("isolate-state.toml"))
        .or_else(|_| std::fs::read_to_string(work.join("isolate.toml")))
        .ok()?;
    let v: toml::Table = raw.parse().ok()?;
    let distro = v.get("distro")?.as_str()?.to_string();
    let title = v
        .get("recipe")
        .and_then(|r| r.get("name"))
        .and_then(|n| n.as_str())
        .map(String::from)
        .or_else(|| {
            v.get("original_iso")
                .and_then(|i| i.as_str())
                .and_then(|i| Path::new(i).file_name().map(|f| f.to_string_lossy().into_owned()))
        })
        .unwrap_or_else(|| "Project".into());
    Some(ProjInfo { title, subtitle: format!("{distro} · {}", work.display()) })
}

// ------------------------------------------------------------------ project

fn project(ui: &Ui, work: &Path) -> adw::NavigationPage {
    let info = state_of(work).unwrap_or(ProjInfo { title: "Project".into(), subtitle: work.display().to_string() });

    let term = new_terminal();
    let hint = gtk::Label::builder()
        .label("This terminal is inside your system. Install stuff, edit files, go wild. Type <b>exit</b> when you're done, then build.")
        .use_markup(true)
        .wrap(true)
        .xalign(0.0)
        .build();
    hint.add_css_class("dim-label");

    let enter = gtk::Button::builder().label("Re-enter chroot").sensitive(false).build();
    enter.add_css_class("pill");
    let open_dir = gtk::Button::builder().label("Open work folder").build();
    open_dir.add_css_class("pill");
    let build = gtk::Button::builder()
        .label("Build ISO 💿")
        .sensitive(false)
        .tooltip_text("exit the chroot first")
        .build();
    build.add_css_class("suggested-action");
    build.add_css_class("pill");

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    actions.set_halign(gtk::Align::End);
    actions.append(&open_dir);
    actions.append(&enter);
    actions.append(&build);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(12);
    body.set_margin_bottom(18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.append(&hint);
    body.append(&terminal_card(&term));
    body.append(&actions);

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(&info.title, &info.subtitle)));
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&body));
    let page = adw::NavigationPage::new(&tv, &info.title);

    let work = work.to_path_buf();
    let work_s = work.display().to_string();

    // start (or restart) the chroot in the terminal
    let start: std::rc::Rc<dyn Fn()> = {
        let (term, enter, build, work_s) = (term.clone(), enter.clone(), build.clone(), work_s.clone());
        std::rc::Rc::new(move || {
            enter.set_sensitive(false);
            build.set_sensitive(false);
            build.set_tooltip_text(Some("exit the chroot first"));
            let (term2, enter2, build2) = (term.clone(), enter.clone(), build.clone());
            spawn(&term, &elevated(&["chroot", &work_s]), move |_| {
                term2.feed(b"\r\n\x1b[1;36m[chroot closed. build your ISO or hop back in]\x1b[0m\r\n");
                enter2.set_sensitive(true);
                build2.set_sensitive(true);
                build2.set_tooltip_text(None);
            });
        })
    };
    {
        let start = start.clone();
        enter.connect_clicked(move |_| start());
    }
    {
        let ui = ui.clone();
        let work = work.clone();
        open_dir.connect_clicked(move |_| {
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&work)));
            launcher.launch(Some(&ui.win), None::<&gio::Cancellable>, |_| {});
        });
    }
    {
        let ui = ui.clone();
        let (work, title) = (work.clone(), info.title.clone());
        build.connect_clicked(move |_| ui.nav.push(&build_page(&ui, &work, &title)));
    }
    // kick off the chroot the first time the page is on screen
    let started = std::cell::Cell::new(false);
    page.connect_shown(move |_| {
        if !started.replace(true) {
            start();
        }
    });
    page
}

// ------------------------------------------------------------------ build

fn build_page(ui: &Ui, work: &Path, title: &str) -> adw::NavigationPage {
    let group = adw::PreferencesGroup::builder()
        .title("Build your ISO")
        .description("Packs your system back up and makes it bootable (BIOS + UEFI).")
        .build();
    let default_out = work
        .parent()
        .unwrap_or(Path::new("/tmp"))
        .join(format!("{}.iso", slug(title)));
    let (out_row, out_btn) = path_row("Save ISO as", Some(&default_out));
    group.add(&out_row);
    let go = big_button("Build ISO 💿");
    let gbtn = adw::PreferencesGroup::new();
    gbtn.add(&go);
    let prefs = adw::PreferencesPage::new();
    prefs.add(&group);
    prefs.add(&gbtn);

    {
        let ui = ui.clone();
        let out_row = out_row.clone();
        out_btn.connect_clicked(move |_| {
            let dialog = gtk::FileDialog::builder().title("Save ISO as").modal(true).initial_name("my-distro.iso").build();
            let out_row = out_row.clone();
            dialog.save(Some(&ui.win), None::<&gio::Cancellable>, move |res| {
                if let Some(p) = res.ok().and_then(|f| f.path()) {
                    out_row.set_subtitle(&p.display().to_string());
                }
            });
        });
    }
    {
        let ui = ui.clone();
        let work = work.to_path_buf();
        go.connect_clicked(move |_| {
            let Some(out) = row_path(&out_row) else {
                ui.toast("pick where to save it");
                return;
            };
            let (w, o) = (work.display().to_string(), out.display().to_string());
            run_task(&ui, "Building ISO", elevated(&["build", &w, &o]), move |ui| {
                ui.nav.push(&done(ui, &out));
            });
        });
    }
    page("Build", &prefs)
}

// ------------------------------------------------------------------ done

fn qemu_args(iso: &Path) -> Vec<String> {
    let mut v: Vec<String> = ["qemu-system-x86_64", "-m", "4096", "-smp", "2", "-boot", "d", "-cdrom"]
        .map(String::from)
        .to_vec();
    v.push(iso.display().to_string());
    // KVM makes it actually usable, if we're allowed to use it
    if std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok() {
        v.push("-enable-kvm".into());
    }
    v
}

fn done(ui: &Ui, iso: &Path) -> adw::NavigationPage {
    let buttons = gtk::Box::new(gtk::Orientation::Vertical, 12);
    buttons.set_halign(gtk::Align::Center);
    let show = gtk::Button::builder().label("Show in Files").build();
    show.add_css_class("pill");
    let vm = gtk::Button::builder().label("Test it in a VM 🖥️").build();
    vm.add_css_class("suggested-action");
    vm.add_css_class("pill");
    let home = gtk::Button::builder().label("Back to start").build();
    home.add_css_class("pill");
    home.add_css_class("flat");
    buttons.append(&vm);
    buttons.append(&show);
    buttons.append(&home);

    let size = std::fs::metadata(iso).map(|m| m.len() as f64 / 1e9).unwrap_or(0.0);
    let status = adw::StatusPage::builder()
        .icon_name("emblem-ok-symbolic")
        .title("Your ISO is ready 🎉")
        .description(format!("{}\n{size:.2} GB", iso.display()))
        .child(&buttons)
        .build();

    {
        let ui = ui.clone();
        let iso = iso.to_path_buf();
        show.connect_clicked(move |_| {
            gtk::FileLauncher::new(Some(&gio::File::for_path(&iso)))
                .open_containing_folder(Some(&ui.win), None::<&gio::Cancellable>, |_| {});
        });
    }
    {
        let ui = ui.clone();
        let iso = iso.to_path_buf();
        vm.connect_clicked(move |_| {
            let args = qemu_args(&iso);
            match std::process::Command::new(&args[0]).args(&args[1..]).spawn() {
                Ok(_) => ui.toast("VM starting… 🖥️"),
                Err(_) => ui.toast("QEMU isn't installed (qemu-system-x86_64)"),
            }
        });
    }
    {
        let ui = ui.clone();
        home.connect_clicked(move |_| {
            ui.nav.pop_to_tag("home");
        });
    }
    page("Done", &status)
}

// ------------------------------------------------------------------ dev helper

/// `ISOLATE_GUI_PAGE=void|open|project:<work>|build:<work>|done:<iso>` jumps
/// straight to a page. For screenshots/testing, not for normal use.
pub fn jump(ui: &Ui, spec: &str) {
    let (what, arg) = spec.split_once(':').unwrap_or((spec, ""));
    let arg = Path::new(arg);
    match what {
        "open" => ui.nav.push(&open_iso(ui)),
        "void" => ui.nav.push(&void(ui)),
        "project" => ui.nav.push(&project(ui, arg)),
        "build" => ui.nav.push(&build_page(ui, arg, "QuackOS")),
        "done" => ui.nav.push(&done(ui, arg)),
        _ => {}
    }
}
