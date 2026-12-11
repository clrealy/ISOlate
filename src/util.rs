use anyhow::{bail, Context, Result};
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn require_root() -> Result<()> {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        bail!("ISOlate needs root for mounts + chroot, run it with sudo 🙏");
    }
    Ok(())
}

/// The user who ran sudo/pkexec/doas (name, home), if any.
fn invoking_user() -> Option<(String, PathBuf)> {
    let uid: libc::uid_t = std::env::var("PKEXEC_UID")
        .or_else(|_| std::env::var("SUDO_UID"))
        .or_else(|_| std::env::var("DOAS_UID"))
        .ok()?
        .parse()
        .ok()?;
    // SAFETY: getpwuid returns a pointer to static storage or null; we copy
    // the strings out immediately and don't keep the pointer.
    unsafe {
        let pw = libc::getpwuid(uid);
        if pw.is_null() {
            return None;
        }
        let name = CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned();
        let home = CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned();
        Some((name, PathBuf::from(home)))
    }
}

/// pkexec and sudo throw your PATH away. On most distros the fallback
/// (/usr/bin, /bin...) still has everything, but on NixOS those folders are
/// basically empty and every tool lives in /run/current-system/sw/bin or your
/// user's profile. So add those back (after whatever's already there, so a
/// Nix wrapper's own tools still win). Without this: "os error 2" 💀
pub fn fix_path() {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let mut extra: Vec<PathBuf> = [
        "/run/wrappers/bin",
        "/run/current-system/sw/bin",
        "/run/current-system/sw/sbin",
        "/nix/var/nix/profiles/default/bin",
        "/usr/local/sbin",
        "/usr/local/bin",
        "/usr/sbin",
        "/usr/bin",
        "/sbin",
        "/bin",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some((name, home)) = invoking_user() {
        extra.push(PathBuf::from(format!("/etc/profiles/per-user/{name}/bin")));
        extra.push(home.join(".nix-profile/bin"));
        extra.push(home.join(".local/bin"));
    }
    for d in extra {
        if d.is_dir() && !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    if let Ok(p) = std::env::join_paths(dirs) {
        std::env::set_var("PATH", p);
    }
}

/// Where a program lives on PATH, if anywhere.
pub fn which(prog: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(prog))
        .find(|p| {
            use std::os::unix::fs::PermissionsExt;
            p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
        })
}

/// "couldn't start `xorriso`" + a hint, instead of a bare "os error 2".
pub fn start_err(cmd: &Command) -> String {
    let prog = cmd.get_program().to_string_lossy().into_owned();
    let hint = if Path::new("/etc/NIXOS").exists() {
        " On NixOS: use the Nix package (it has every tool built in) or add it to environment.systemPackages."
    } else {
        ""
    };
    format!("couldn't start `{prog}`: it isn't installed or isn't on PATH. Run `isolate doctor` to see everything that's missing.{hint}")
}

/// Run a command, fail loudly if it fails.
pub fn run(cmd: &mut Command) -> Result<()> {
    let shown = format!("{cmd:?}");
    let status = cmd.status().with_context(|| start_err(cmd))?;
    if !status.success() {
        bail!("{shown} failed with {status}");
    }
    Ok(())
}

/// Run a command and capture stdout.
pub fn output(cmd: &mut Command) -> Result<String> {
    let shown = format!("{cmd:?}");
    let out = cmd.output().with_context(|| start_err(cmd))?;
    if !out.status.success() {
        bail!(
            "{shown} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Most recently modified file in `dir` whose name starts with `prefix`.
/// (mtime, not name, so 6.10 correctly beats 6.9)
pub fn newest_with_prefix(dir: &Path, prefix: &str) -> Option<std::path::PathBuf> {
    let mut hits: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(prefix) && !n.ends_with(".old"))
                .unwrap_or(false)
        })
        .collect();
    hits.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    hits.pop()
}

// ------------------------------------------------------------------ doctor

/// `isolate doctor`: what's installed, what's missing, per feature.
pub fn doctor() -> bool {
    let nixos = Path::new("/etc/NIXOS").exists();
    let groups: &[(&str, &[&[&str]])] = &[
        (
            "open / chroot / build ISOs (needed)",
            &[
                &["xorriso"], &["unsquashfs"], &["mksquashfs"], &["mount"], &["umount"],
                &["chroot"], &["e2fsck"], &["resize2fs"], &["truncate"], &["du"],
                &["md5sum"], &["sha256sum"], &["find"], &["xargs"], &["cp"], &["sh"],
            ],
        ),
        (
            "build from the void",
            &[
                &["curl"], &["tar"], &["xz"], &["zstd"], &["mkfs.fat"], &["mmd"], &["mcopy"],
                &["grub-mkimage", "grub2-mkimage"],
            ],
        ),
        (
            "void bases (only the ones you use)",
            &[&["debootstrap"], &["dnf", "dnf5"], &["zypper"]],
        ),
        (
            "nice to have",
            &[&["pkexec"], &["qemu-system-x86_64"], &["implantisomd5"], &["tagmedia"]],
        ),
    ];

    let mut core_ok = true;
    for (i, (title, tools)) in groups.iter().enumerate() {
        println!("\n{title}");
        for alts in tools.iter() {
            match alts.iter().find_map(|t| which(t)) {
                Some(p) => println!("  ✅ {:<20} {}", alts.join(" / "), p.display()),
                None => {
                    if i == 0 {
                        core_ok = false;
                    }
                    println!("  ❌ {:<20} missing", alts.join(" / "));
                }
            }
        }
    }

    // GRUB's BIOS + UEFI files (the void builder makes its own boot images)
    println!("\nGRUB boot files (build from the void)");
    for plat in ["i386-pc", "x86_64-efi"] {
        let var = format!("ISOLATE_GRUB_{}", plat.to_uppercase().replace('-', "_"));
        let found = std::env::var(&var)
            .ok()
            .map(PathBuf::from)
            .into_iter()
            .chain(
                ["/usr/lib/grub", "/usr/lib64/grub", "/usr/share/grub", "/usr/share/grub2"]
                    .iter()
                    .map(|d| Path::new(d).join(plat)),
            )
            .find(|p| p.join("modinfo.sh").exists());
        match found {
            Some(p) => println!("  ✅ {plat:<20} {}", p.display()),
            None => println!("  ❌ {plat:<20} missing ({})", if plat == "i386-pc" { "no BIOS boot" } else { "no UEFI boot" }),
        }
    }

    println!();
    if core_ok {
        println!("✅ good to go");
    } else {
        println!("❌ some needed tools are missing.");
        if nixos {
            println!(
                "   On NixOS the easy fix is the Nix package, which has every tool built in:\n   \
                 nix run github:clrealy/ISOlate -- doctor"
            );
        }
    }
    core_ok
}
