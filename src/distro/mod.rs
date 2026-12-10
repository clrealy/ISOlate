//! Every distro is one module implementing `Distro`.
//! Adding a new distro = new file + one line in `all()`. That's it fr.

mod arch;
pub mod common;
mod debian;
mod empty;
mod fedora;
mod freebsd;
mod liveos;
mod opensuse;
mod sles;
mod ubuntu;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// There's a full rootfs we can chroot into.
    Live,
    /// No rootfs. You edit the ISO tree directly (autoinstall files, boot params...).
    Installer,
}

/// What we know about an ISO before extracting it.
pub struct Probe {
    pub paths: Vec<String>,
    pub volid: String,
}

impl Probe {
    pub fn has(&self, path: &str) -> bool {
        self.paths.iter().any(|p| p == path)
    }
    pub fn has_prefix(&self, prefix: &str) -> bool {
        self.paths.iter().any(|p| p.starts_with(prefix))
    }
    pub fn volid_starts(&self, s: &str) -> bool {
        self.volid.to_lowercase().starts_with(&s.to_lowercase())
    }
    pub fn volid_has(&self, s: &str) -> bool {
        self.volid.to_lowercase().contains(&s.to_lowercase())
    }
}

/// How the root filesystem is stored inside the ISO.
/// Paths are relative to the ISO root.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Layout {
    /// One squashfs = the whole rootfs (Debian, Arch, old Ubuntu).
    Flat { image: PathBuf },
    /// Stacked overlay layers, bottom -> top. The LAST one is the layer you edit
    /// (Ubuntu 23.10+ desktop).
    Layered { chain: Vec<PathBuf> },
    /// dracut/KIWI `LiveOS/squashfs.img`. Either the rootfs directly, or an
    /// ext4 `LiveOS/rootfs.img` hiding inside it (Fedora, openSUSE, SLES).
    LiveOs { image: PathBuf },
    /// Installer ISO, no rootfs.
    Installer,
    /// The ISO tree IS the system (FreeBSD, or a from-scratch "empty" build).
    Tree,
}

impl Layout {
    pub fn image(&self) -> Option<&Path> {
        match self {
            Layout::Flat { image } | Layout::LiveOs { image } => Some(image),
            Layout::Layered { chain } => chain.last().map(|p| p.as_path()),
            Layout::Installer | Layout::Tree => None,
        }
    }
}

#[derive(Default)]
pub struct OpenOpts {
    /// Ubuntu layered ISOs: which layer to edit (e.g. "minimal.standard").
    pub layer: Option<String>,
}

/// Handed to `before_squash`. `rootfs` is mounted (merged view for layered ISOs).
pub struct Ctx<'a> {
    pub rootfs: &'a Path,
    pub tree: &'a Path,
    pub layout: &'a Layout,
    pub kernels_at_open: &'a [String],
}

pub trait Distro {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn modes(&self) -> &'static [Mode];

    /// Is this ISO ours?
    fn matches(&self, probe: &Probe) -> bool;

    /// Look at the extracted tree and say where the rootfs lives.
    fn layout(&self, tree: &Path, opts: &OpenOpts) -> Result<Layout>;

    /// After chrooting, before squashing. Rootfs is mounted.
    /// Kernel refresh, package manifests, SELinux labels...
    fn before_squash(&self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    /// After squashing, before the ISO is rebuilt. Checksums, hashes.
    fn after_squash(&self, _tree: &Path) -> Result<()> {
        Ok(())
    }

    /// After the new ISO exists. Implanted media checksums etc.
    fn after_iso(&self, _iso: &Path) -> Result<()> {
        Ok(())
    }

    /// Binaries can't run on a Linux kernel (FreeBSD), so `chroot` gives a
    /// host shell in the rootfs instead.
    fn foreign(&self) -> bool {
        false
    }

    /// Printed when you enter the chroot.
    fn chroot_hint(&self) -> Option<&'static str> {
        None
    }
}

pub fn all() -> Vec<Box<dyn Distro>> {
    // Order matters: more specific checks go first.
    vec![
        Box::new(ubuntu::Ubuntu),
        Box::new(debian::Debian),
        Box::new(arch::Arch),
        Box::new(sles::Sles),
        Box::new(fedora::Fedora),
        Box::new(opensuse::OpenSuse),
        Box::new(freebsd::FreeBsd),
        Box::new(empty::Empty),
    ]
}

pub fn detect(probe: &Probe) -> Option<Box<dyn Distro>> {
    all().into_iter().find(|d| d.matches(probe))
}

pub fn by_id(id: &str) -> Option<Box<dyn Distro>> {
    all().into_iter().find(|d| d.id() == id)
}
