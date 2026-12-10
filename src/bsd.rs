//! FreeBSD 😈
//!
//! FreeBSD's ISO is the live system itself: no squashfs, the whole base system
//! sits right on the ISO (cd9660) and the kernel mounts the disc as /.
//! A Linux kernel can't run FreeBSD binaries, so on a Linux host everything
//! here works on files from the outside: extract, edit, rebuild. No chroot.

use crate::scratch::Recipe;
use crate::util::{output, run};
use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

fn download(url: &str, dest: &Path) -> Result<()> {
    println!("⬇️  {url}");
    run(Command::new("curl").args(["-fL", "--retry", "3", "-o"]).arg(dest).arg(url))
}

/// Pull base.txz + kernel.txz from FreeBSD's mirror, verify them against the
/// release MANIFEST, unpack into the void.
pub fn bootstrap(r: &Recipe, ws: &Path, root: &Path) -> Result<()> {
    if !r.packages.is_empty() {
        bail!(
            "FreeBSD packages need FreeBSD's `pkg`, which can't run on Linux. \
             Leave `packages` empty and add files with `files`/`script` for now"
        );
    }
    let rel = r
        .release
        .as_deref()
        .filter(|s| !s.is_empty())
        .context("base freebsd needs `release`, like \"15.1-RELEASE\"")?;
    let mirror = r
        .mirror
        .clone()
        .unwrap_or_else(|| format!("https://download.freebsd.org/releases/amd64/{rel}/"));
    let mirror = mirror.trim_end_matches('/');

    let dist = ws.join("dist");
    std::fs::create_dir_all(&dist)?;
    download(&format!("{mirror}/MANIFEST"), &dist.join("MANIFEST")).with_context(|| {
        format!(
            "couldn't get FreeBSD {rel}. Current releases: https://download.freebsd.org/releases/amd64/ \
             (older ones live at http://ftp-archive.freebsd.org/pub/FreeBSD-Archive/old-releases/amd64/{rel}/, \
             set that as `mirror`)"
        )
    })?;
    let manifest = std::fs::read_to_string(dist.join("MANIFEST"))?;

    for set in ["base.txz", "kernel.txz"] {
        let file = dist.join(set);
        download(&format!("{mirror}/{set}"), &file)?;
        let want = manifest
            .lines()
            .find(|l| l.starts_with(&format!("{set}\t")))
            .and_then(|l| l.split('\t').nth(1))
            .with_context(|| format!("{set} isn't in MANIFEST"))?;
        let got = output(Command::new("sha256sum").arg(&file))?;
        if got.split_whitespace().next() != Some(want) {
            bail!("{set} checksum mismatch, not using it 🚫");
        }
        println!("✅ {set} checksum ok, unpacking");
        run(Command::new("tar").args(["-xpJf"]).arg(&file).arg("-C").arg(root))?;
    }
    std::fs::remove_dir_all(dist)?;
    Ok(())
}

/// Make the tree boot as a live system from the disc: root on cd9660 found
/// by its label, /var and /tmp go to memory disks automatically when / is
/// read-only.
fn make_live(tree: &Path, label: &str) -> Result<()> {
    let dev = format!("/dev/iso9660/{label}");
    std::fs::write(tree.join("etc/fstab"), format!("{dev} / cd9660 ro 0 0\n"))?;

    let set_line = |file: &Path, key: &str, line: String| -> Result<()> {
        let old = std::fs::read_to_string(file).unwrap_or_default();
        let mut lines: Vec<String> =
            old.lines().filter(|l| !l.starts_with(key)).map(String::from).collect();
        lines.push(line);
        std::fs::write(file, lines.join("\n") + "\n")?;
        Ok(())
    };
    set_line(
        &tree.join("boot/loader.conf"),
        "vfs.root.mountfrom=",
        format!("vfs.root.mountfrom=\"cd9660:{dev}\""),
    )?;
    set_line(&tree.join("etc/rc.conf"), "root_rw_mount=", "root_rw_mount=\"NO\"".into())?;
    Ok(())
}

pub fn make_iso(r: &Recipe, ws: &Path, tree: &Path, out: &Path) -> Result<()> {
    for f in ["boot/cdboot", "boot/loader.efi"] {
        if !tree.join(f).exists() {
            bail!("{f} is missing, this doesn't look like a FreeBSD system");
        }
    }
    make_live(tree, &r.label)?;

    // UEFI: a small FAT image holding FreeBSD's loader as the default EFI app
    println!("💾 making the EFI boot image");
    let efi = tree.join("boot/efiboot.img");
    let _ = std::fs::remove_file(&efi);
    run(Command::new("mkfs.fat").args(["-C", "-n", "EFISYS"]).arg(&efi).arg("4096"))?;
    run(Command::new("mmd").arg("-i").arg(&efi).args(["::/EFI", "::/EFI/BOOT"]))?;
    run(Command::new("mcopy")
        .arg("-i")
        .arg(&efi)
        .arg(tree.join("boot/loader.efi"))
        .arg("::/EFI/BOOT/BOOTX64.EFI"))?;

    println!("💿 building ISO...");
    if out.exists() {
        std::fs::remove_file(out)?;
    }
    let _ = ws;
    run(Command::new("xorriso")
        .args(["-as", "mkisofs", "-R", "-iso-level", "3", "-V", &r.label])
        .args(["-b", "boot/cdboot", "-no-emul-boot"])
        .args(["-eltorito-alt-boot", "-e", "boot/efiboot.img", "-no-emul-boot"])
        .arg("-o")
        .arg(out)
        .arg(tree))?;
    println!("✅ boots on BIOS + UEFI (as a CD/VM image; USB stick images are a TODO)");
    Ok(())
}
