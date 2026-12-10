use super::{liveos, Ctx, Distro, Layout, Mode, OpenOpts, Probe};
use anyhow::Result;
use std::path::Path;

/// openSUSE Tumbleweed / Leap / Slowroll.
/// - KIWI live ISOs (and the Agama installer ISO, which is a live system too)
///   -> live mode, chroot right in.
/// - Classic DVD/NET installer ISOs -> installer mode: edit the tree
///   (drop an autoinst.xml, tweak boot params) and build.
pub struct OpenSuse;

impl Distro for OpenSuse {
    fn id(&self) -> &'static str {
        "opensuse"
    }
    fn name(&self) -> &'static str {
        "openSUSE 🦎"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live, Mode::Installer]
    }

    fn matches(&self, p: &Probe) -> bool {
        ["opensuse", "tumbleweed", "leap", "slowroll", "agama"]
            .iter()
            .any(|s| p.volid_has(s))
            || p.has_prefix("/boot/x86_64/loader/")
            || p.has_prefix("/media.1/")
    }

    fn layout(&self, tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        liveos::layout(tree)
    }

    fn before_squash(&self, ctx: &Ctx) -> Result<()> {
        liveos::before_squash(ctx, "dracut-kiwi-live")
    }

    fn after_iso(&self, iso: &Path) -> Result<()> {
        liveos::tag_media(iso)
    }
}
