use crate::util::{output, run};
use anyhow::Result;
use std::path::Path;
use std::process::Command;

/// Unpack a squashfs. xattrs come along (SELinux labels, overlay whiteout
/// markers), which is why ISOlate needs root.
pub fn unsquash(image: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    run(Command::new("unsquashfs")
        .arg("-f")
        .arg("-d")
        .arg(dest)
        .arg(image))
}

/// Which compressor the original image used, so we repack the same way.
pub fn compression(image: &Path) -> Result<String> {
    let info = output(Command::new("unsquashfs").arg("-s").arg(image))?;
    Ok(info
        .lines()
        .find_map(|l| l.strip_prefix("Compression "))
        .map(|c| c.trim().to_string())
        .unwrap_or_else(|| "xz".into()))
}

pub fn squash(src: &Path, image: &Path, comp: &str) -> Result<()> {
    if image.exists() {
        std::fs::remove_file(image)?;
    }
    if let Some(parent) = image.parent() {
        std::fs::create_dir_all(parent)?;
    }
    run(Command::new("mksquashfs")
        .arg(src)
        .arg(image)
        .args(["-noappend", "-comp", comp, "-wildcards"])
        // never bake host junk into the image
        .args(["-e", "proc/*", "sys/*", "dev/*", "run/*", "tmp/*"]))
}
