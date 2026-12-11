//! From the void 🕳️: build a system from an empty folder with a recipe,
//! then build its very FIRST ISO (no original ISO to copy boot stuff from,
//! so ISOlate makes the live initrd + GRUB setup itself).
//!
//!   sudo isolate init --base ubuntu ./myos     # writes a starter recipe
//!   sudo isolate new ./myos/isolate.toml ./work
//!   sudo isolate chroot ./work                 # same as always
//!   sudo isolate build ./work myos.iso

use crate::distro::{common, Layout};
use crate::util::{newest_with_prefix, output, run};
use crate::{bsd, chroot, rootfs};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    Ubuntu,
    Debian,
    Arch,
    Fedora,
    Opensuse,
    Freebsd,
    /// Truly empty. Your script puts every file in (LFS style).
    Empty,
}

impl Base {
    pub fn id(self) -> &'static str {
        match self {
            Base::Ubuntu => "ubuntu",
            Base::Debian => "debian",
            Base::Arch => "arch",
            Base::Fedora => "fedora",
            Base::Opensuse => "opensuse",
            Base::Freebsd => "freebsd",
            Base::Empty => "empty",
        }
    }

    /// Script + overlay run on the host (with $ROOTFS) instead of in a chroot.
    fn host_side(self) -> bool {
        matches!(self, Base::Freebsd | Base::Empty)
    }

    fn example_release(self) -> &'static str {
        match self {
            Base::Ubuntu => "resolute",
            Base::Debian => "trixie",
            Base::Arch => "rolling",
            Base::Fedora => "45",
            Base::Opensuse => "tumbleweed",
            Base::Freebsd => "15.1-RELEASE",
            Base::Empty => "",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Recipe {
    pub name: String,
    /// ISO volume label. Max 32 chars, no spaces.
    pub label: String,
    pub base: Base,
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub mirror: Option<String>,
    #[serde(default)]
    pub packages: Vec<String>,
    /// Folder copied over the rootfs.
    #[serde(default)]
    pub files: Option<PathBuf>,
    /// Script run inside the chroot (on the host with $ROOTFS for freebsd/empty).
    #[serde(default)]
    pub script: Option<PathBuf>,
    /// Extra kernel command line args.
    #[serde(default)]
    pub cmdline: String,
    #[serde(default = "default_comp")]
    pub compression: String,
}

fn default_comp() -> String {
    "zstd".into()
}

pub fn load_recipe(path: &Path) -> Result<Recipe> {
    let path = std::fs::canonicalize(path)
        .with_context(|| format!("can't find recipe {}", path.display()))?;
    let dir = path.parent().unwrap().to_path_buf();
    let mut r: Recipe = toml::from_str(&std::fs::read_to_string(&path)?)
        .with_context(|| format!("bad recipe {}", path.display()))?;

    let ok_label = !r.label.is_empty()
        && r.label.len() <= 32
        && r.label.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    if !ok_label {
        bail!("label must be 1-32 chars of A-Z a-z 0-9 _ - . (no spaces), got {:?}", r.label);
    }
    // resolve paths relative to the recipe, so the workdir can live anywhere
    for p in [&mut r.files, &mut r.script].into_iter().flatten() {
        let abs = dir.join(&*p);
        *p = std::fs::canonicalize(&abs)
            .with_context(|| format!("recipe points at {}, which doesn't exist", abs.display()))?;
    }
    for pkg in &r.packages {
        if pkg.is_empty() || pkg.chars().any(|c| c.is_whitespace() || "'\"`$;&|<>\\".contains(c)) {
            bail!("weird package name {pkg:?}");
        }
    }
    Ok(r)
}

/// `isolate init`: drop a starter recipe + build.sh + overlay folder.
pub fn init(dir: &Path, base: Base) -> Result<()> {
    std::fs::create_dir_all(dir.join("overlay/etc"))?;
    let recipe = dir.join("isolate.toml");
    if recipe.exists() {
        bail!("{} already exists, not overwriting it", recipe.display());
    }
    let pkgs = match base {
        Base::Ubuntu | Base::Debian => r#""sudo", "nano", "network-manager""#,
        Base::Arch => r#""sudo", "nano", "networkmanager""#,
        Base::Fedora => r#""sudo", "nano", "NetworkManager""#,
        Base::Opensuse => r#""sudo", "nano", "NetworkManager""#,
        Base::Freebsd | Base::Empty => "",
    };
    let where_script = if base.host_side() {
        "runs on the HOST with $ROOTFS = your new system"
    } else {
        "runs INSIDE your new system (chroot)"
    };
    std::fs::write(
        &recipe,
        format!(
            r#"# ISOlate recipe 🧊
#   sudo isolate new isolate.toml ./work     builds your system from the void
#   sudo isolate chroot ./work               hop in and tweak it
#   sudo isolate build ./work my.iso         makes the ISO

name = "My Distro"
label = "MYDISTRO"          # ISO volume label: max 32 chars, no spaces
base = "{base}"             # ubuntu | debian | arch | fedora | opensuse | freebsd | empty
release = "{release}"
# mirror = "https://..."    # optional, defaults to the official mirror
packages = [{pkgs}]
files = "overlay"           # copied over / of your system
script = "build.sh"         # {where_script}
# cmdline = "quiet splash"  # extra kernel args
# compression = "zstd"      # or xz (smaller, way slower)
"#,
            base = base.id(),
            release = base.example_release(),
        ),
    )?;
    let script = dir.join("build.sh");
    let body = if base.host_side() {
        "#!/bin/sh\n# runs on the HOST during `isolate new`. $ROOTFS = your new system\nset -e\necho \"hello from the void 🕳️ ($ROOTFS)\"\n"
    } else {
        "#!/bin/sh\n# runs INSIDE your new system during `isolate new`\nset -e\necho \"hello from the void 🕳️\"\n# useradd -m -G sudo -s /bin/bash duck && echo duck:duck | chpasswd\n"
    };
    std::fs::write(&script, body)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(dir.join("overlay/etc/isolate-release"), "built from the void with ISOlate 🧊\n")?;
    println!("✅ wrote {} (+ build.sh, overlay/). edit it, then: sudo isolate new {} ./work", recipe.display(), recipe.display());
    Ok(())
}

/// Where each base keeps its rootfs inside the ISO. Matches what the real
/// distro ISOs use, so `isolate open` on your own ISO works later too.
pub fn layout_for(base: Base) -> Layout {
    match base {
        Base::Ubuntu => Layout::Flat { image: "casper/filesystem.squashfs".into() },
        Base::Debian => Layout::Flat { image: "live/filesystem.squashfs".into() },
        Base::Arch => Layout::Flat { image: "arch/x86_64/airootfs.sfs".into() },
        Base::Fedora | Base::Opensuse => Layout::LiveOs { image: "LiveOS/squashfs.img".into() },
        Base::Freebsd | Base::Empty => Layout::Tree,
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn pkg_list(base_pkgs: &[&str], extra: &[String]) -> String {
    base_pkgs
        .iter()
        .map(|s| s.to_string())
        .chain(extra.iter().cloned())
        .map(|p| quote(&p))
        .collect::<Vec<_>>()
        .join(" ")
}

fn need_release(r: &Recipe) -> Result<&str> {
    r.release
        .as_deref()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("base {} needs `release` in the recipe", r.base.id()))
}

fn download(url: &str, dest: &Path) -> Result<()> {
    println!("⬇️  {url}");
    run(Command::new("curl").args(["-fL", "--retry", "3", "-o"]).arg(dest).arg(url))
}

fn sha256(path: &Path) -> Result<String> {
    let out = output(Command::new("sha256sum").arg(path))?;
    Ok(out.split_whitespace().next().unwrap_or_default().to_string())
}

/// Fill the void. Bootstraps the base, adds packages, overlay, then the script.
pub fn create(r: &Recipe, ws: &Path, layout: &Layout) -> Result<()> {
    let root = rootfs::root_dir(layout, ws);
    std::fs::create_dir_all(&root)?;
    println!("🕳️  building {} from the void ({})", r.name, r.base.id());

    match r.base {
        Base::Ubuntu | Base::Debian => bootstrap_debian(r, &root)?,
        Base::Arch => bootstrap_arch(r, ws, &root)?,
        Base::Fedora => bootstrap_fedora(r, &root)?,
        Base::Opensuse => bootstrap_opensuse(r, &root)?,
        Base::Freebsd => bsd::bootstrap(r, ws, &root)?,
        Base::Empty => {
            if !r.packages.is_empty() {
                bail!("base = \"empty\" has no package manager, install stuff from your script");
            }
        }
    }

    if let Some(files) = &r.files {
        println!("📁 copying {} over /", files.display());
        run(Command::new("cp").arg("-a").arg(format!("{}/.", files.display())).arg(&root))?;
    }

    if let Some(script) = &r.script {
        println!("📜 running {}", script.display());
        if r.base.host_side() {
            let status = Command::new(script)
                .current_dir(script.parent().unwrap())
                .env("ROOTFS", &root)
                .status()
                .with_context(|| {
                    format!(
                        "couldn't run {}: check its first line (#!/bin/sh) points at a shell that exists",
                        script.display()
                    )
                })?;
            if !status.success() {
                bail!("build script failed with {status}");
            }
        } else {
            let inside = root.join("tmp/isolate-build.sh");
            std::fs::create_dir_all(root.join("tmp"))?;
            std::fs::copy(script, &inside).with_context(|| format!("couldn't copy {} into the system", script.display()))?;
            let res = chroot::run_in(&root, "chmod +x /tmp/isolate-build.sh && /tmp/isolate-build.sh");
            let _ = std::fs::remove_file(&inside);
            res.context("build script failed")?;
        }
    }
    Ok(())
}

fn bootstrap_debian(r: &Recipe, root: &Path) -> Result<()> {
    let ubuntu = r.base == Base::Ubuntu;
    let rel = need_release(r)?;
    let mirror = r.mirror.clone().unwrap_or_else(|| {
        if ubuntu { "http://archive.ubuntu.com/ubuntu" } else { "http://deb.debian.org/debian" }.into()
    });
    // Every modern release's debootstrap script is a symlink to one of these,
    // so passing it explicitly works even when the host debootstrap is older
    // than the release you're building.
    let (script, comps) = if ubuntu { ("gutsy", "main,universe") } else { ("sid", "main") };
    run(Command::new("debootstrap")
        .args(["--variant=minbase", &format!("--components={comps}"), rel])
        .arg(root)
        .args([&mirror, script]))?;

    let sources = if ubuntu {
        let c = "main restricted universe multiverse";
        format!("deb {mirror} {rel} {c}\ndeb {mirror} {rel}-updates {c}\ndeb {mirror} {rel}-security {c}\n")
    } else {
        format!("deb {mirror} {rel} main non-free-firmware\n")
    };
    std::fs::write(root.join("etc/apt/sources.list"), sources)?;

    let live: &[&str] = if ubuntu {
        &["linux-image-generic", "casper", "systemd-sysv", "zstd"]
    } else {
        &["linux-image-amd64", "live-boot", "live-config", "live-config-systemd", "systemd-sysv", "zstd"]
    };
    chroot::run_in(
        root,
        &format!(
            "apt-get update && apt-get install -y --no-install-recommends {} && apt-get clean",
            pkg_list(live, &r.packages)
        ),
    )
}

fn bootstrap_arch(r: &Recipe, ws: &Path, root: &Path) -> Result<()> {
    let mirror = r.mirror.clone().unwrap_or_else(|| "https://geo.mirror.pkgbuild.com".into());
    let mirror = mirror.trim_end_matches('/');
    let name = "archlinux-bootstrap-x86_64.tar.zst";
    let tarball = ws.join(name);
    let sums = ws.join("arch-sha256sums.txt");
    download(&format!("{mirror}/iso/latest/{name}"), &tarball)?;
    download(&format!("{mirror}/iso/latest/sha256sums.txt"), &sums)?;
    let want = std::fs::read_to_string(&sums)?
        .lines()
        .find(|l| l.ends_with(name))
        .and_then(|l| l.split_whitespace().next())
        .map(String::from)
        .context("bootstrap tarball not in sha256sums.txt")?;
    if sha256(&tarball)? != want {
        bail!("Arch bootstrap tarball checksum mismatch, not using it 🚫");
    }
    println!("✅ checksum ok, unpacking");
    run(Command::new("tar").args(["--zstd", "-xpf"]).arg(&tarball).arg("-C").arg(ws))?;
    std::fs::remove_dir(root)?;
    std::fs::rename(ws.join("root.x86_64"), root)?;
    std::fs::remove_file(tarball)?;
    std::fs::remove_file(sums)?;

    std::fs::write(
        root.join("etc/pacman.d/mirrorlist"),
        format!("Server = {mirror}/$repo/os/$arch\n"),
    )?;
    chroot::run_in(
        root,
        &format!(
            "pacman-key --init && pacman-key --populate archlinux && \
             pacman -Syu --noconfirm --needed {} && pacman -Scc --noconfirm",
            pkg_list(&["base", "linux", "mkinitcpio", "mkinitcpio-archiso"], &r.packages)
        ),
    )
}

fn bootstrap_fedora(r: &Recipe, root: &Path) -> Result<()> {
    let rel = need_release(r)?;
    let mirror = r.mirror.clone().unwrap_or_else(|| {
        format!("https://dl.fedoraproject.org/pub/fedora/linux/releases/{rel}/Everything/x86_64/os/")
    });
    // Host dnf installs just enough Fedora to run Fedora's own dnf, with
    // signatures checked against Fedora's published keys.
    let dnf = if crate::util::which("dnf").is_some() { "dnf" } else { "dnf5" };
    run(Command::new(dnf)
        .arg(format!("--installroot={}", root.display()))
        .arg(format!("--releasever={rel}"))
        .arg(format!("--repofrompath=isolate-fedora,{mirror}"))
        .args(["--repo=isolate-fedora", "--setopt=isolate-fedora.gpgcheck=1"])
        .arg("--setopt=isolate-fedora.gpgkey=https://fedoraproject.org/fedora.gpg")
        .args(["-y", "install", "fedora-release", "fedora-repos", "dnf", "bash"]))
    .context("host dnf failed (Fedora/RHEL/Rocky hosts have it; on NixOS add dnf5)")?;
    chroot::run_in(
        root,
        &format!(
            "dnf -y install {} && dnf clean all",
            pkg_list(&["kernel", "dracut-live", "systemd", "livesys-scripts", "passwd"], &r.packages)
        ),
    )
}

fn bootstrap_opensuse(r: &Recipe, root: &Path) -> Result<()> {
    let rel = need_release(r)?;
    let mirror = r.mirror.clone().unwrap_or_else(|| {
        if rel == "tumbleweed" {
            "https://download.opensuse.org/tumbleweed/repo/oss/".into()
        } else {
            format!("https://download.opensuse.org/distribution/leap/{rel}/repo/oss/")
        }
    });
    let zyp = |args: &[&str]| -> Result<()> {
        run(Command::new("zypper").arg("--root").arg(root).arg("--non-interactive").args(args))
            .context("host zypper failed (openSUSE hosts have it)")
    };
    println!("⚠️  openSUSE: auto-importing the repo's signing key on first use");
    zyp(&["addrepo", "-f", &mirror, "repo-oss"])?;
    zyp(&["--gpg-auto-import-keys", "install", "--no-recommends", "patterns-base-minimal_base", "zypper", "bash"])?;
    chroot::run_in(
        root,
        &format!(
            "zypper --non-interactive install --no-recommends {} && zypper clean -a",
            pkg_list(&["kernel-default", "dracut", "systemd"], &r.packages)
        ),
    )
}

// ---------------------------------------------------------------- building

/// Build the first ISO for a from-scratch workdir.
pub fn build(r: &Recipe, ws: &Path, layout: &Layout, out: &Path) -> Result<()> {
    match r.base {
        Base::Freebsd => return bsd::make_iso(r, ws, &rootfs::root_dir(layout, ws), out),
        Base::Empty => {
            let tree = rootfs::root_dir(layout, ws);
            if !tree.join("boot/grub/grub.cfg").exists() {
                bail!(
                    "base = \"empty\": you're in full control, so write your own \
                     /boot/grub/grub.cfg (plus kernel + initrd) and build again"
                );
            }
            return grub_iso(&tree, out, &r.label);
        }
        _ => {}
    }

    let tree = ws.join("iso");
    if tree.exists() {
        std::fs::remove_dir_all(&tree)?;
    }
    std::fs::create_dir_all(&tree)?;

    let (kernel_iso, initrd_iso, args) = {
        let m = rootfs::mount(layout, ws)?;
        let root = m.path();
        let boot = live_boot(r, root, &tree)?;
        if matches!(r.base, Base::Fedora | Base::Opensuse) {
            common::selinux_relabel(root)?;
        }
        boot
    };

    rootfs::repack(layout, &tree, ws, &r.compression)?;
    if r.base == Base::Arch {
        // archiso can verify this, keep it consistent with real Arch ISOs
        let dir = tree.join("arch/x86_64");
        let sum = output(Command::new("sha512sum").arg("airootfs.sfs").current_dir(&dir))?;
        std::fs::write(dir.join("airootfs.sha512"), sum)?;
    }

    std::fs::create_dir_all(tree.join(".disk"))?;
    std::fs::write(tree.join(".disk/info"), format!("{} (built with ISOlate)\n", r.name))?;
    if matches!(r.base, Base::Ubuntu | Base::Debian) {
        // casper/live-boot's "check disc for defects" reads this
        std::fs::write(tree.join("md5sum.txt"), "")?;
    }

    let cmdline = format!("{args} {}", r.cmdline).trim().to_string();
    std::fs::create_dir_all(tree.join("boot/grub"))?;
    std::fs::write(
        tree.join("boot/grub/grub.cfg"),
        format!(
            r#"# generated by ISOlate 🧊
set timeout=5
set default=0
insmod all_video

menuentry "{name}" {{
    linux {k} {cmdline}
    initrd {i}
}}

menuentry "{name} (safe graphics)" {{
    linux {k} {cmdline} nomodeset
    initrd {i}
}}
"#,
            name = r.name,
            k = kernel_iso,
            i = initrd_iso,
        ),
    )?;
    common::regen_checksums(&tree)?;
    grub_iso(&tree, out, &r.label)
}

/// Make the rootfs bootable as a live system: build a live-capable initrd
/// and copy kernel + initrd into the ISO tree.
/// Returns (kernel path in ISO, initrd path in ISO, kernel args).
fn live_boot(r: &Recipe, root: &Path, tree: &Path) -> Result<(String, String, String)> {
    let copy = |src: &Path, iso_path: &str| -> Result<()> {
        let dst = tree.join(iso_path.trim_start_matches('/'));
        std::fs::create_dir_all(dst.parent().unwrap())?;
        std::fs::copy(src, &dst).with_context(|| format!("copying {}", src.display()))?;
        Ok(())
    };

    match r.base {
        Base::Ubuntu | Base::Debian => {
            // casper / live-boot hooks are already in initramfs-tools
            chroot::run_in(root, "update-initramfs -u -k all")?;
            let k = newest_with_prefix(&root.join("boot"), "vmlinuz-").context("no kernel in /boot")?;
            let i = newest_with_prefix(&root.join("boot"), "initrd.img-").context("no initrd in /boot")?;
            let (dir, kn, inn, args) = if r.base == Base::Ubuntu {
                ("casper", "vmlinuz", "initrd", "boot=casper")
            } else {
                ("live", "vmlinuz", "initrd.img", "boot=live components")
            };
            copy(&k, &format!("/{dir}/{kn}"))?;
            copy(&i, &format!("/{dir}/{inn}"))?;
            Ok((format!("/{dir}/{kn}"), format!("/{dir}/{inn}"), args.into()))
        }
        Base::Arch => {
            live_defaults(root)?;
            std::fs::write(
                root.join("etc/mkinitcpio-isolate.conf"),
                "# ISOlate live initramfs (archiso hooks)\n\
                 HOOKS=(base udev modconf kms archiso archiso_loop_mnt block filesystems keyboard)\n\
                 COMPRESSION=\"zstd\"\n",
            )?;
            chroot::run_in(
                root,
                "mkinitcpio -c /etc/mkinitcpio-isolate.conf -k /boot/vmlinuz-linux -g /boot/isolate-initramfs.img",
            )?;
            let k = "/arch/boot/x86_64/vmlinuz-linux";
            let i = "/arch/boot/x86_64/initramfs-linux.img";
            copy(&root.join("boot/vmlinuz-linux"), k)?;
            copy(&root.join("boot/isolate-initramfs.img"), i)?;
            std::fs::remove_file(root.join("boot/isolate-initramfs.img"))?;
            Ok((
                k.into(),
                i.into(),
                format!("archisobasedir=arch archisolabel={} systemd.firstboot=off", r.label),
            ))
        }
        Base::Fedora | Base::Opensuse => {
            live_defaults(root)?;
            let kver = common::kernels(root).pop().context("no kernel installed")?;
            let has_live = std::fs::read_dir(root.join("usr/lib/dracut/modules.d"))
                .map(|rd| rd.filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().ends_with("dmsquash-live")))
                .unwrap_or(false);
            if !has_live {
                bail!("the `dmsquash-live` dracut module is missing in your system, add it to packages (Fedora: dracut-live)");
            }
            chroot::run_in(
                root,
                &format!("dracut --force --no-hostonly --add dmsquash-live /boot/isolate-initrd {kver}"),
            )?;
            let ksrc = [
                root.join(format!("usr/lib/modules/{kver}/vmlinuz")),
                root.join(format!("boot/vmlinuz-{kver}")),
            ]
            .into_iter()
            .find(|p| p.exists())
            .context("can't find vmlinuz")?;
            let k = "/images/pxeboot/vmlinuz";
            let i = "/images/pxeboot/initrd.img";
            copy(&ksrc, k)?;
            copy(&root.join("boot/isolate-initrd"), i)?;
            std::fs::remove_file(root.join("boot/isolate-initrd"))?;
            Ok((
                k.into(),
                i.into(),
                format!(
                    "root=live:CDLABEL={} rd.live.image rd.live.overlay.overlayfs=1 systemd.firstboot=off",
                    r.label
                ),
            ))
        }
        Base::Freebsd | Base::Empty => unreachable!(),
    }
}

/// A live ISO should never stop at boot to ask for a timezone 💀
/// (systemd-firstboot does that on a fresh Arch). Only fills what's missing,
/// so anything your overlay/script set wins.
fn live_defaults(root: &Path) -> Result<()> {
    let localtime = root.join("etc/localtime");
    if localtime.symlink_metadata().is_err() {
        std::os::unix::fs::symlink("/usr/share/zoneinfo/UTC", &localtime)?;
    }
    let locale = root.join("etc/locale.conf");
    if !locale.exists() {
        std::fs::write(locale, "LANG=C.UTF-8\n")?;
    }
    let vconsole = root.join("etc/vconsole.conf");
    if !vconsole.exists() {
        std::fs::write(vconsole, "KEYMAP=us\n")?;
    }
    Ok(())
}

/// Find GRUB's module dir for a platform (i386-pc / x86_64-efi).
/// $ISOLATE_GRUB_<PLATFORM> wins (the Nix flake sets these, since Nix ships
/// BIOS and UEFI GRUB as separate packages).
fn grub_platform(plat: &str) -> Option<PathBuf> {
    let var = format!("ISOLATE_GRUB_{}", plat.to_uppercase().replace('-', "_"));
    if let Ok(p) = std::env::var(&var) {
        return Some(PathBuf::from(p));
    }
    ["/usr/lib/grub", "/usr/lib64/grub", "/usr/share/grub", "/usr/share/grub2"]
        .iter()
        .map(|d| Path::new(d).join(plat))
        .find(|p| p.join("modinfo.sh").exists())
}

fn grub_mkimage() -> Result<String> {
    if let Ok(p) = std::env::var("ISOLATE_GRUB_MKIMAGE") {
        return Ok(p);
    }
    for b in ["grub-mkimage", "grub2-mkimage"] {
        if crate::util::which(b).is_some() {
            return Ok(b.into());
        }
    }
    bail!("grub-mkimage not found, install GRUB (Debian/Ubuntu: grub-pc-bin + grub-efi-amd64-bin)")
}

/// The same thing grub-mkrescue does, done by hand so BIOS + UEFI work even
/// when they come from different GRUB installs (NixOS).
///   BIOS: El Torito eltorito.img + hybrid MBR (boots from CD and USB)
///   UEFI: FAT image with BOOTX64.EFI, also exposed as a partition for USB
/// Both find the ISO by its label, then load /boot/grub/grub.cfg.
pub fn grub_iso(tree: &Path, out: &Path, label: &str) -> Result<()> {
    let mkimage = grub_mkimage()?;
    let bios = grub_platform("i386-pc");
    let efi = grub_platform("x86_64-efi");
    if bios.is_none() && efi.is_none() {
        bail!("no GRUB platform files found (need i386-pc and/or x86_64-efi)");
    }

    let grub = tree.join("boot/grub");
    std::fs::create_dir_all(&grub)?;
    let early = grub.join("isolate-early.cfg");
    std::fs::write(
        &early,
        format!(
            "search --no-floppy --set=root --label {label}\n\
             set prefix=($root)/boot/grub\n\
             configfile $prefix/grub.cfg\n"
        ),
    )?;
    let common_mods = ["iso9660", "part_msdos", "part_gpt", "search", "search_label", "normal",
        "configfile", "linux", "echo", "test", "all_video", "gfxterm", "ls", "cat"];

    let mut args: Vec<String> = vec![
        "-as".into(), "mkisofs".into(), "-R".into(), "-iso-level".into(), "3".into(),
        "-V".into(), label.into(),
    ];

    if let Some(dir) = &bios {
        println!("🥾 GRUB BIOS image");
        let _ = std::fs::remove_dir_all(grub.join("i386-pc"));
        run(Command::new("cp").arg("-r").arg(dir).arg(&grub))?;
        let img = grub.join("i386-pc/eltorito.img");
        run(Command::new(&mkimage)
            .arg("-d").arg(dir)
            .args(["-O", "i386-pc-eltorito", "-p", "/boot/grub"])
            .arg("-c").arg(&early)
            .arg("-o").arg(&img)
            .arg("biosdisk")
            .args(common_mods))?;
        args.extend(
            ["-b", "boot/grub/i386-pc/eltorito.img", "-no-emul-boot", "-boot-load-size", "4",
             "-boot-info-table", "--grub2-boot-info", "--grub2-mbr"]
                .map(String::from),
        );
        args.push(dir.join("boot_hybrid.img").display().to_string());
    }

    if let Some(dir) = &efi {
        println!("🥾 GRUB UEFI image");
        let _ = std::fs::remove_dir_all(grub.join("x86_64-efi"));
        run(Command::new("cp").arg("-r").arg(dir).arg(&grub))?;
        let efi_bin = grub.join("x86_64-efi/BOOTX64.EFI");
        run(Command::new(&mkimage)
            .arg("-d").arg(dir)
            .args(["-O", "x86_64-efi", "-p", "/boot/grub"])
            .arg("-c").arg(&early)
            .arg("-o").arg(&efi_bin)
            .args(["fat", "efi_gop", "efi_uga"])
            .args(common_mods))?;
        let size_kb = (std::fs::metadata(&efi_bin)?.len() / 1024) * 2 + 1024;
        let img = tree.join("boot/efi.img");
        let _ = std::fs::remove_file(&img);
        run(Command::new("mkfs.fat").args(["-C", "-n", "EFISYS"]).arg(&img).arg(size_kb.to_string()))?;
        run(Command::new("mmd").arg("-i").arg(&img).args(["::/EFI", "::/EFI/BOOT"]))?;
        run(Command::new("mcopy").arg("-i").arg(&img).arg(&efi_bin).arg("::/EFI/BOOT/BOOTX64.EFI"))?;
        // also as a plain file, for USB tools that copy files (Rufus etc.)
        std::fs::create_dir_all(tree.join("EFI/BOOT"))?;
        std::fs::rename(&efi_bin, tree.join("EFI/BOOT/BOOTX64.EFI"))?;
        args.extend(
            ["--efi-boot", "boot/efi.img", "-efi-boot-part", "--efi-boot-image"].map(String::from),
        );
    }
    args.push("--protective-msdos-label".into());

    println!("💿 building ISO...");
    if out.exists() {
        std::fs::remove_file(out)?;
    }
    run(Command::new("xorriso").args(&args).arg("-o").arg(out).arg(tree))?;

    match (bios.is_some(), efi.is_some()) {
        (true, true) => println!("✅ boots on BIOS + UEFI (CD and USB)"),
        (true, false) => println!("⚠️  BIOS only: install GRUB's x86_64-efi files for UEFI"),
        (false, true) => println!("⚠️  UEFI only: install GRUB's i386-pc files for BIOS"),
        _ => unreachable!(),
    }
    Ok(())
}
