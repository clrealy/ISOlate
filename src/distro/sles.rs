use super::{liveos, Ctx, Distro, Layout, Mode, OpenOpts, Probe};
use anyhow::{bail, Result};
use std::path::Path;

/// SUSE Linux Enterprise. Same KIWI/LiveOS plumbing as openSUSE, plus
/// subscription stuff: zypper needs a registered system to pull packages.
pub struct Sles;

/// Where SUSEConnect stores your registration. Shipping this in an ISO =
/// leaking your subscription to everyone who downloads it 💀
const CREDS: &str = "etc/zypp/credentials.d/SCCcredentials";

impl Distro for Sles {
    fn id(&self) -> &'static str {
        "sles"
    }
    fn name(&self) -> &'static str {
        "SUSE Linux Enterprise 🏢"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live, Mode::Installer]
    }

    fn matches(&self, p: &Probe) -> bool {
        p.volid_starts("sle") || p.volid_has("suse linux enterprise")
    }

    fn layout(&self, tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        liveos::layout(tree)
    }

    fn chroot_hint(&self) -> Option<&'static str> {
        Some(
            "zypper needs a registered system here. run `SUSEConnect -r <YOUR_REGCODE>` first, \
             and `SUSEConnect --cleanup` before you exit so your registration doesn't ship in the ISO",
        )
    }

    fn before_squash(&self, ctx: &Ctx) -> Result<()> {
        if ctx.rootfs.join(CREDS).exists() {
            bail!(
                "your SUSE registration is still in the image! run \
                 `sudo isolate chroot <workdir> -c 'SUSEConnect --cleanup'` then build again"
            );
        }
        liveos::before_squash(ctx, "dracut-kiwi-live")
    }

    fn after_iso(&self, iso: &Path) -> Result<()> {
        liveos::tag_media(iso)
    }
}
