use super::{Distro, Layout, Mode, OpenOpts, Probe};
use anyhow::Result;
use std::path::Path;

/// FreeBSD release ISOs (and other FreeBSD-shaped ones). The ISO tree is the
/// whole system, so you edit it straight in work/iso. Rebuilding keeps the
/// original boot setup + label (FreeBSD mounts / by that label).
pub struct FreeBsd;

impl Distro for FreeBsd {
    fn id(&self) -> &'static str {
        "freebsd"
    }
    fn name(&self) -> &'static str {
        "FreeBSD 😈"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live]
    }

    fn matches(&self, p: &Probe) -> bool {
        p.has("/bin/freebsd-version") || (p.has("/boot/kernel/kernel") && p.has("/boot/loader"))
    }

    fn layout(&self, _tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        Ok(Layout::Tree)
    }

    fn foreign(&self) -> bool {
        true
    }

    fn chroot_hint(&self) -> Option<&'static str> {
        Some(
            "FreeBSD binaries can't run on a Linux kernel, so no real chroot. \
             Edit files from the host instead (rc.conf, installerconfig, loader.conf...)",
        )
    }
}
