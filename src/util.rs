use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

pub fn require_root() -> Result<()> {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        bail!("ISOlate needs root for mounts + chroot, run it with sudo 🙏");
    }
    Ok(())
}

/// Run a command, fail loudly if it fails.
pub fn run(cmd: &mut Command) -> Result<()> {
    let shown = format!("{cmd:?}");
    let status = cmd
        .status()
        .with_context(|| format!("couldn't start {shown} (is it installed?)"))?;
    if !status.success() {
        bail!("{shown} failed with {status}");
    }
    Ok(())
}

/// Run a command and capture stdout.
pub fn output(cmd: &mut Command) -> Result<String> {
    let shown = format!("{cmd:?}");
    let out = cmd
        .output()
        .with_context(|| format!("couldn't start {shown} (is it installed?)"))?;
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
