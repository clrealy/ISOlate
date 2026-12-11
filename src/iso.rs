//! ISO in/out via xorriso.
//!
//! Rebuilding uses `-boot_image any replay`, which copies the ORIGINAL ISO's
//! boot setup (BIOS + UEFI, El Torito, hybrid MBR/GPT) and volume ID onto the
//! new one. So we never have to know how each distro boots. Huge W.

use crate::distro::Probe;
use crate::util::{output, run};
use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};

/// Peek inside an ISO without extracting it (no root needed).
pub fn probe(iso: &Path) -> Result<Probe> {
    let listing = output(
        Command::new("xorriso")
            .arg("-indev")
            .arg(iso)
            .args(["-find", "/", "-type", "f", "--"])
            .stderr(Stdio::null()),
    )?;
    let paths = listing
        .lines()
        .map(|l| l.trim().trim_matches('\'').to_string())
        .filter(|l| l.starts_with('/'))
        .collect();

    Ok(Probe { paths, volid: volid(iso)? })
}

/// The ISO's volume label. Fedora/SUSE find their rootfs by it at boot.
pub fn volid(iso: &Path) -> Result<String> {
    // xorriso prints pvd info on stdout or stderr depending on version, grab both
    let mut c = Command::new("xorriso");
    c.arg("-indev").arg(iso).arg("-pvd_info");
    let out = c.output().with_context(|| crate::util::start_err(&c))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(text
        .lines()
        .find(|l| l.starts_with("Volume Id"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default())
}

pub fn extract(iso: &Path, dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    run(Command::new("xorriso")
        .args(["-osirrox", "on", "-indev"])
        .arg(iso)
        .args(["-extract", "/"])
        .arg(dest))?;
    // xorriso extracts read-only; we need to write into it.
    run(Command::new("chmod").args(["-R", "u+w"]).arg(dest))?;
    Ok(())
}

/// Build a fresh `out` from `tree` with the same boot setup as `original`.
///
/// xorriso can print the exact mkisofs arguments that would recreate an ISO's
/// boot setup (El Torito, EFI partition, hybrid MBR/GPT, volume ID). Boot
/// bits that only live in the original's system area get read straight out
/// of the original file. Since the tree is built fresh, files you deleted
/// stay deleted (patching the old ISO in place would bring them back 💀).
pub fn rebuild(original: &Path, tree: &Path, out: &Path) -> Result<()> {
    if out.exists() {
        std::fs::remove_file(out)?;
    }
    let boot_args = output(
        Command::new("xorriso")
            .arg("-indev")
            .arg(original)
            .args(["-report_el_torito", "as_mkisofs"])
            .stderr(Stdio::null()),
    )?;
    // -R (not -r) keeps the real permissions, setuid bits included (FreeBSD's
    // su/passwd live right on the ISO).
    // xorriso shell-quotes each argument for us, so sh can parse them back.
    // The label goes in explicitly too ("$3"), since xorriso leaves it out
    // for some ISOs and losing it = Fedora/SUSE can't find their rootfs.
    let script = format!(
        "exec xorriso -as mkisofs -R -iso-level 3 -V \"$3\" {} -o \"$1\" \"$2\"",
        boot_args.lines().collect::<Vec<_>>().join(" ")
    );
    run(Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg("isolate")
        .arg(out)
        .arg(tree)
        .arg(volid(original)?))
}
