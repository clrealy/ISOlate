use super::{Ctx, Distro, Layout, Mode, OpenOpts, Probe};
use crate::util::output;
use anyhow::Result;
use std::path::Path;
use std::process::Command;

pub struct Arch;

impl Distro for Arch {
    fn id(&self) -> &'static str {
        "arch"
    }
    fn name(&self) -> &'static str {
        "Arch Linux (archiso) [experimental]"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live]
    }

    fn matches(&self, p: &Probe) -> bool {
        p.has("/arch/x86_64/airootfs.sfs")
    }

    fn layout(&self, _tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        Ok(Layout::Flat { image: "arch/x86_64/airootfs.sfs".into() })
    }

    fn chroot_hint(&self) -> Option<&'static str> {
        Some("run `pacman-key --init && pacman-key --populate` before installing stuff")
    }

    fn before_squash(&self, ctx: &Ctx) -> Result<()> {
        // archiso keeps the kernel at arch/boot/x86_64/{vmlinuz-linux,initramfs-linux.img}
        let iso_boot = ctx.tree.join("arch/boot/x86_64");
        for f in ["vmlinuz-linux", "initramfs-linux.img"] {
            let src = ctx.rootfs.join("boot").join(f);
            if src.exists() && iso_boot.join(f).exists() {
                println!("🐧 refreshing {f}");
                std::fs::copy(&src, iso_boot.join(f))?;
            }
        }
        Ok(())
    }

    fn after_squash(&self, tree: &Path) -> Result<()> {
        // archiso checks this hash at boot, a stale one = boot fail.
        // (the stale .sig already got removed by rootfs::repack)
        let dir = tree.join("arch/x86_64");
        let sum = output(Command::new("sha512sum").arg("airootfs.sfs").current_dir(&dir))?;
        std::fs::write(dir.join("airootfs.sha512"), sum)?;
        Ok(())
    }
}
