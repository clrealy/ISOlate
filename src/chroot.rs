//! The chroot. Bind mounts are tracked by a guard and torn down on Drop,
//! so even if you crash out of the shell, your host's /dev doesn't stay
//! mounted inside the rootfs. (Ask me how I know 💀)

use crate::util::run;
use anyhow::{bail, Context, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CHROOT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

struct Mounts {
    root: PathBuf,
    /// (mountpoint, unmount recursively?)
    points: Vec<(PathBuf, bool)>,
}

impl Mounts {
    /// Make the root a mountpoint of its own, like arch-chroot does.
    /// pacman's disk space check (and some other tools) need this.
    fn bind_self(&mut self) -> Result<()> {
        run(Command::new("mount").arg("--bind").arg(&self.root).arg(&self.root))?;
        // plain umount later: -R would also take down an overlay/loop mount
        // sitting underneath (layered Ubuntu, Fedora rootfs.img)
        self.points.push((self.root.clone(), false));
        Ok(())
    }

    fn bind(&mut self, src: &str) -> Result<()> {
        let target = self.root.join(src.trim_start_matches('/'));
        std::fs::create_dir_all(&target)?;
        run(Command::new("mount").arg("--rbind").arg(src).arg(&target))?;
        // make it a slave so unmounting doesn't propagate back to the host
        let _ = Command::new("mount").arg("--make-rslave").arg(&target).status();
        self.points.push((target, true));
        Ok(())
    }
}

/// Kill anything still running inside the chroot. pacman-key leaves a
/// gpg-agent behind, which keeps /dev busy and blocks unmounting.
fn kill_leftovers(root: &Path) {
    let Ok(root) = std::fs::canonicalize(root) else { return };
    for sig in ["-TERM", "-KILL"] {
        let pids: Vec<String> = std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()))
            .filter(|e| {
                std::fs::read_link(e.path().join("root"))
                    .map(|r| r.starts_with(&root))
                    .unwrap_or(false)
            })
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        if pids.is_empty() {
            return;
        }
        let _ = Command::new("kill").arg(sig).args(&pids).status();
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

impl Drop for Mounts {
    fn drop(&mut self) {
        kill_leftovers(&self.root);
        for (p, recursive) in self.points.iter().rev() {
            let mut c = Command::new("umount");
            if *recursive {
                c.arg("-R");
            }
            let _ = c.arg(p).status();
        }
    }
}

/// Run one command inside the chroot quietly (used by distro hooks).
pub fn run_in(root: &Path, command: &str) -> Result<()> {
    enter(root, Some(command), true)
}

pub fn enter(root: &Path, command: Option<&str>, quiet: bool) -> Result<()> {
    let mut m = Mounts { root: root.to_path_buf(), points: vec![] };
    m.bind_self()?;
    for d in ["/dev", "/proc", "/sys", "/run"] {
        m.bind(d)?;
    }

    // DNS inside the chroot. Live ISOs often symlink resolv.conf to systemd's
    // stub, which doesn't exist in here, so swap in a real file and restore it.
    let resolv = root.join("etc/resolv.conf");
    let backup = root.join("etc/resolv.conf.isolate-bak");
    let had = resolv.symlink_metadata().is_ok();
    std::fs::create_dir_all(root.join("etc"))?;
    if had {
        std::fs::rename(&resolv, &backup)?;
    }
    // no host resolv.conf (or a dangling link) = no DNS in the chroot, not a crash
    if std::fs::copy("/etc/resolv.conf", &resolv).is_err() {
        println!("⚠️  couldn't copy /etc/resolv.conf, the chroot might not have internet");
    }

    // Debian family: stop package installs from starting services in here.
    let policy = root.join("usr/sbin/policy-rc.d");
    let add_policy = root.join("etc/debian_version").exists()
        && root.join("usr/sbin").is_dir()
        && !policy.exists();
    if add_policy {
        std::fs::write(&policy, "#!/bin/sh\nexit 101\n")?;
        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o755))?;
    }

    if !quiet {
        println!("🧊 you're in. type `exit` to leave.");
    }
    let shell = if root.join("bin/bash").exists() { "/bin/bash" } else { "/bin/sh" };
    let mut cmd = Command::new("chroot");
    cmd.arg(root).arg(shell);
    if let Some(c) = command {
        cmd.arg("-c").arg(c);
    }
    // Never leak the host PATH in: on NixOS it's /run/current-system/sw/bin,
    // which doesn't exist inside an Ubuntu/Fedora/whatever rootfs.
    cmd.env("PATH", CHROOT_PATH)
        .env("PS1", "(isolate) \\u@\\h:\\w\\$ ")
        .env("HOME", "/root")
        .env("DEBIAN_FRONTEND", "noninteractive");
    let res = cmd.status().with_context(|| crate::util::start_err(&cmd));

    if add_policy {
        let _ = std::fs::remove_file(&policy);
    }
    let _ = std::fs::remove_file(&resolv);
    if had {
        std::fs::rename(&backup, &resolv)?;
    }
    drop(m);
    let status = res?;
    if command.is_some() && !status.success() {
        bail!("command inside chroot failed with {status}");
    }
    Ok(())
}

/// For systems whose binaries can't run on this kernel (FreeBSD on Linux),
/// or an empty rootfs with no shell yet: a shell on the HOST, sitting in the
/// rootfs, with $ROOTFS pointing at it.
pub fn host_shell(root: &Path, command: Option<&str>, why: &str) -> Result<()> {
    println!("🖥️  {why}");
    let mut cmd = match command {
        Some(c) => {
            let mut c2 = Command::new("sh");
            c2.arg("-c").arg(c);
            c2
        }
        None => {
            println!("   host shell in {} ($ROOTFS). type `exit` when done", root.display());
            Command::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()))
        }
    };
    let status = cmd.current_dir(root).env("ROOTFS", root).status().with_context(|| crate::util::start_err(&cmd))?;
    if command.is_some() && !status.success() {
        bail!("command failed with {status}");
    }
    Ok(())
}
