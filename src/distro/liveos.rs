//! Shared backend for dracut-style live ISOs: Fedora (lorax or KIWI built),
//! openSUSE and SLES (KIWI). They all keep the rootfs in `LiveOS/squashfs.img`,
//! either directly or as an ext4 `LiveOS/rootfs.img` inside it. rootfs.rs
//! handles both.

use super::{common, Ctx, Layout};
use crate::util::run;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn layout(tree: &Path) -> Result<Layout> {
    if tree.join("LiveOS/squashfs.img").exists() {
        Ok(Layout::LiveOs { image: "LiveOS/squashfs.img".into() })
    } else {
        Ok(Layout::Installer)
    }
}

/// Where the ISO's boot kernel + initrd live, and which dracut module makes a
/// live-capable initrd for that layout.
fn boot_files(tree: &Path) -> Option<(PathBuf, PathBuf, &'static str)> {
    let kiwi = tree.join("boot/x86_64/loader");
    if kiwi.join("linux").exists() {
        return Some((kiwi.join("linux"), kiwi.join("initrd"), "kiwi-live"));
    }
    let lorax = tree.join("images/pxeboot");
    if lorax.join("vmlinuz").exists() {
        return Some((lorax.join("vmlinuz"), lorax.join("initrd.img"), "dmsquash-live"));
    }
    None
}

pub fn before_squash(ctx: &Ctx, dracut_pkg_hint: &str) -> Result<()> {
    common::selinux_relabel(ctx.rootfs)?;

    let Some(kver) = common::new_kernel(ctx) else { return Ok(()) };
    println!("🐧 new kernel {kver}, building a live initrd for it");
    let Some((kernel_dst, initrd_dst, module)) = boot_files(ctx.tree) else {
        println!("⚠️  couldn't find the ISO's kernel, it'll keep booting the old one");
        return Ok(());
    };

    let has_module = std::fs::read_dir(ctx.rootfs.join("usr/lib/dracut/modules.d"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().ends_with(module))
        })
        .unwrap_or(false);
    if !has_module {
        bail!(
            "kernel {kver} is new, but the chroot doesn't have the `{module}` dracut \
             module, so it can't build a bootable live initrd. Install `{dracut_pkg_hint}` \
             inside the chroot and build again"
        );
    }

    let kernel_src = [
        ctx.rootfs.join(format!("usr/lib/modules/{kver}/vmlinuz")),
        ctx.rootfs.join(format!("boot/vmlinuz-{kver}")),
    ]
    .into_iter()
    .find(|p| p.exists());
    let Some(kernel_src) = kernel_src else {
        bail!("can't find the vmlinuz for {kver} in the chroot");
    };

    crate::chroot::run_in(
        ctx.rootfs,
        &format!("dracut --force --no-hostonly --add {module} /tmp/isolate-initrd {kver}"),
    )?;
    let tmp = ctx.rootfs.join("tmp/isolate-initrd");
    std::fs::copy(&tmp, &initrd_dst).with_context(|| format!("couldn't copy the new initrd to {}", initrd_dst.display()))?;
    std::fs::remove_file(tmp)?;
    std::fs::copy(&kernel_src, &kernel_dst).with_context(|| format!("couldn't copy {} to {}", kernel_src.display(), kernel_dst.display()))?;
    println!("🐧 swapped in {kver}");
    Ok(())
}

fn have(tool: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {tool} >/dev/null"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Fedora/RHEL ISOs carry an implanted md5 for the "Test this media" boot
/// option (rd.live.check). Rebuilding breaks it, so re-implant if we can.
pub fn implant_md5(iso: &Path) -> Result<()> {
    if have("implantisomd5") {
        println!("🔏 re-implanting media checksum");
        run(Command::new("implantisomd5").arg("--force").arg(iso))?;
    } else {
        println!("ℹ️  `implantisomd5` (isomd5sum) not installed, so the \"Test this media\" boot option will fail. Booting normally is fine");
    }
    Ok(())
}

/// KIWI/SUSE version of the same thing (checkmedia).
pub fn tag_media(iso: &Path) -> Result<()> {
    if have("tagmedia") {
        println!("🔏 re-tagging media checksum");
        if let Err(e) = run(Command::new("tagmedia").args(["--md5", "--check", "--pad", "150"]).arg(iso)) {
            println!("⚠️  tagmedia failed ({e}), media check will fail. Booting normally is fine");
        }
    } else {
        println!("ℹ️  `tagmedia` (checkmedia) not installed, so the media check boot option will fail. Booting normally is fine");
    }
    Ok(())
}
