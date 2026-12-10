use super::{common, Ctx, Distro, Layout, Mode, OpenOpts, Probe};
use anyhow::Result;
use std::path::Path;

pub struct Debian;

impl Distro for Debian {
    fn id(&self) -> &'static str {
        "debian"
    }
    fn name(&self) -> &'static str {
        "Debian Live"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live]
    }

    fn matches(&self, p: &Probe) -> bool {
        p.has("/live/filesystem.squashfs")
    }

    fn layout(&self, _tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        Ok(Layout::Flat { image: "live/filesystem.squashfs".into() })
    }

    fn before_squash(&self, ctx: &Ctx) -> Result<()> {
        let live = ctx.tree.join("live");
        common::refresh_kernel(ctx.rootfs, &live, "vmlinuz-", "initrd.img-")?;
        let pkgs = live.join("filesystem.packages");
        if pkgs.exists() {
            common::dpkg_manifest(ctx.rootfs, &pkgs)?;
        }
        let size = live.join("filesystem.size");
        if size.exists() {
            common::write_size(ctx.rootfs, &size)?;
        }
        Ok(())
    }

    fn after_squash(&self, tree: &Path) -> Result<()> {
        common::regen_checksums(tree)
    }
}
