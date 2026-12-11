//! Helpers shared between distro modules.

use super::Ctx;
use crate::util::{newest_with_prefix, output, run};
use anyhow::{Context, Result};
use std::path::Path;
use std::process::Command;

/// Debian-family kernel refresh. If you updated the kernel inside the chroot,
/// the ISO would still boot the OLD kernel with the NEW modules = instant L.
/// initramfs-tools already rebuilt the initrd (with casper/live hooks) when
/// the kernel got installed, so we just copy both out, keeping the ISO's
/// filenames so the bootloader configs still point at the right files.
pub fn refresh_kernel(rootfs: &Path, boot_dir: &Path, kernel_prefix: &str, initrd_prefix: &str) -> Result<()> {
    let rboot = rootfs.join("boot");
    let new_k = newest_with_prefix(&rboot, kernel_prefix);
    let new_i = newest_with_prefix(&rboot, initrd_prefix);

    for entry in std::fs::read_dir(boot_dir)? {
        let p = entry?.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let src = if name.starts_with("vmlinuz") {
            &new_k
        } else if name.starts_with("initrd") || name.starts_with("initramfs") {
            &new_i
        } else {
            continue;
        };
        if let Some(src) = src {
            println!("🐧 {} -> {}", src.display(), p.display());
            std::fs::copy(src, &p).with_context(|| format!("couldn't copy {} to {}", src.display(), p.display()))?;
        }
    }
    Ok(())
}

/// Kernel versions installed in a rootfs (from /usr/lib/modules + /lib/modules).
pub fn kernels(rootfs: &Path) -> Vec<String> {
    let mut v: Vec<String> = ["usr/lib/modules", "lib/modules"]
        .iter()
        .filter_map(|d| std::fs::read_dir(rootfs.join(d)).ok())
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// A kernel that showed up since `isolate open`, if any (newest wins).
pub fn new_kernel(ctx: &Ctx) -> Option<String> {
    kernels(ctx.rootfs)
        .into_iter()
        .filter(|k| !ctx.kernels_at_open.contains(k))
        .max_by_key(|k| {
            ["usr/lib/modules", "lib/modules"]
                .iter()
                .filter_map(|d| std::fs::metadata(ctx.rootfs.join(d).join(k)).ok())
                .filter_map(|m| m.modified().ok())
                .max()
        })
}

/// `dpkg-query` package list, the format casper/live-build use for manifests.
pub fn dpkg_manifest(rootfs: &Path, dest: &Path) -> Result<()> {
    let list = output(
        Command::new("chroot")
            .arg(rootfs)
            .args(["dpkg-query", "-W", "--showformat=${Package}\t${Version}\\n"]),
    )?;
    std::fs::write(dest, list)?;
    Ok(())
}

/// Uncompressed size in bytes.
pub fn dir_size(path: &Path) -> Result<u64> {
    let out = output(Command::new("du").args(["-sx", "--block-size=1"]).arg(path))?;
    Ok(out.split_whitespace().next().unwrap_or("0").parse().unwrap_or(0))
}

pub fn write_size(rootfs: &Path, dest: &Path) -> Result<()> {
    std::fs::write(dest, format!("{}\n", dir_size(rootfs)?))?;
    Ok(())
}

/// Regenerate md5sum.txt / sha256sum.txt at the ISO root if they exist.
pub fn regen_checksums(tree: &Path) -> Result<()> {
    for (file, tool) in [("md5sum.txt", "md5sum"), ("sha256sum.txt", "sha256sum")] {
        if !tree.join(file).exists() {
            continue;
        }
        println!("🔢 regenerating {file}");
        let script = format!(
            "find . -type f ! -name md5sum.txt ! -name sha256sum.txt \
             ! -path './isolinux/*' ! -name boot.cat ! -name boot.catalog \
             -print0 | sort -z | xargs -0 {tool} > {file}"
        );
        run(Command::new("sh").arg("-c").arg(script).current_dir(tree))?;
    }
    Ok(())
}

/// Files created in the chroot have no SELinux labels. Fedora boots enforcing,
/// and openSUSE Tumbleweed does too now, so unlabeled files = denials = broken
/// stuff. Relabel the whole rootfs with the image's own policy. Best effort.
pub fn selinux_relabel(rootfs: &Path) -> Result<()> {
    let Ok(cfg) = std::fs::read_to_string(rootfs.join("etc/selinux/config")) else {
        return Ok(());
    };
    let get = |key: &str| {
        cfg.lines()
            .find_map(|l| l.trim().strip_prefix(key))
            .map(|v| v.trim().to_string())
    };
    if get("SELINUX=").as_deref() == Some("disabled") {
        return Ok(());
    }
    let policy = get("SELINUXTYPE=").unwrap_or_else(|| "targeted".into());
    let fc = format!("/etc/selinux/{policy}/contexts/files/file_contexts");
    if !rootfs.join(fc.trim_start_matches('/')).exists() {
        return Ok(());
    }
    println!("🏷️  relabeling SELinux contexts ({policy})");
    let cmd = format!("setfiles -F -e /proc -e /sys -e /dev -e /run {fc} /");
    if let Err(e) = crate::chroot::run_in(rootfs, &cmd) {
        println!("⚠️  SELinux relabel failed ({e}). The ISO may hit denials on boot.");
    }
    Ok(())
}

/// Ubuntu's install-sources.yaml tells the installer how big each source is.
/// Find the entry with `path: <squashfs_name>` and update its `size:`.
pub fn set_install_source_size(yaml: &Path, squashfs_name: &str, size: u64) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(yaml) else { return Ok(()) };
    let lines: Vec<&str> = text.lines().collect();

    // split into list items: each starts with a line beginning with "- "
    let mut starts: Vec<usize> =
        (0..lines.len()).filter(|&i| lines[i].starts_with("- ")).collect();
    starts.push(lines.len());

    let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    let field = |l: &str| l.trim_start_matches("- ").trim().to_string();
    for w in starts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ours = (a..b).any(|i| field(lines[i]) == format!("path: {squashfs_name}"));
        if !ours {
            continue;
        }
        for i in a..b {
            if field(lines[i]).starts_with("size:") {
                let idx = lines[i].find("size:").unwrap();
                out[i] = format!("{}size: {size}", &lines[i][..idx]);
                println!("📏 install-sources.yaml: {squashfs_name} size -> {size}");
            }
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    std::fs::write(yaml, joined)?;
    Ok(())
}
