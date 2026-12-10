use super::{common, liveos, Ctx, Distro, Layout, Mode, OpenOpts, Probe};
use anyhow::Result;
use std::path::Path;

/// Fedora live ISOs (lorax or KIWI built). Probably also works on other
/// dracut live ISOs with the same layout (Alma/Rocky live etc).
pub struct Fedora;

impl Distro for Fedora {
    fn id(&self) -> &'static str {
        "fedora"
    }
    fn name(&self) -> &'static str {
        "Fedora (+ dracut live ISOs)"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live, Mode::Installer]
    }

    fn matches(&self, p: &Probe) -> bool {
        p.volid_starts("fedora")
            // generic dracut live ISO that isn't SUSE-shaped
            || (p.has("/LiveOS/squashfs.img") && !p.has_prefix("/boot/x86_64/loader/"))
    }

    fn layout(&self, tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        // netinst/DVD (anaconda) ISOs have no LiveOS -> installer mode,
        // drop a kickstart in the tree and add inst.ks= to the boot config
        liveos::layout(tree)
    }

    fn chroot_hint(&self) -> Option<&'static str> {
        Some("SELinux labels get fixed automatically on build, no need to touch them")
    }

    fn before_squash(&self, ctx: &Ctx) -> Result<()> {
        liveos::before_squash(ctx, "dracut-live")
    }

    fn after_squash(&self, tree: &Path) -> Result<()> {
        common::regen_checksums(tree)
    }

    fn after_iso(&self, iso: &Path) -> Result<()> {
        liveos::implant_md5(iso)
    }
}
