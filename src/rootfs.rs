//! Turns any `Layout` into "a directory you can chroot into", and back.
//!
//!   workdir/rootfs/      <- always the thing you chroot into
//!   workdir/layers/<n>/  <- layered: each unsquashed layer
//!   workdir/ovl-work/    <- layered: overlayfs scratch dir
//!   workdir/squash/      <- LiveOS nested: unsquashed outer image (holds LiveOS/rootfs.img)

use crate::distro::Layout;
use crate::squash;
use crate::util::run;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extra room added to nested ext4 images so you can actually install stuff.
/// Sparse, so it costs nothing until used.
const GROW: &str = "+4G";

/// The directory that IS the system for this layout.
pub fn root_dir(layout: &Layout, ws: &Path) -> PathBuf {
    match layout {
        Layout::Tree => ws.join("iso"),
        _ => ws.join("rootfs"),
    }
}

pub fn layer_name(image: &Path) -> String {
    image
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("layer")
        .trim_end_matches(".squashfs")
        .to_string()
}

fn nested_img(ws: &Path) -> PathBuf {
    ws.join("squash/LiveOS/rootfs.img")
}

fn is_nested(ws: &Path) -> bool {
    nested_img(ws).exists()
}

/// e2fsck exits 1 when it fixed something, which is fine for us.
fn fsck(img: &Path) -> Result<()> {
    let mut c = Command::new("e2fsck");
    c.arg("-fy").arg(img);
    let st = c.status().with_context(|| crate::util::start_err(&c))?;
    match st.code() {
        Some(0) | Some(1) => Ok(()),
        _ => bail!("e2fsck failed on {} ({st})", img.display()),
    }
}

pub fn unpack(layout: &Layout, tree: &Path, ws: &Path) -> Result<()> {
    match layout {
        Layout::Flat { image } => squash::unsquash(&tree.join(image), &ws.join("rootfs")),
        Layout::Layered { chain } => {
            for img in chain {
                let name = layer_name(img);
                println!("🌀 unsquashing layer {name}...");
                squash::unsquash(&tree.join(img), &ws.join("layers").join(name))?;
            }
            std::fs::create_dir_all(ws.join("rootfs"))?;
            Ok(())
        }
        Layout::LiveOs { image } => {
            squash::unsquash(&tree.join(image), &ws.join("squash"))?;
            if is_nested(ws) {
                println!("🪆 found ext4 rootfs.img inside the squashfs, growing it by {GROW}");
                let img = nested_img(ws);
                fsck(&img)?;
                run(Command::new("truncate").args(["-s", GROW]).arg(&img))?;
                run(Command::new("resize2fs").arg(&img))?;
                std::fs::create_dir_all(ws.join("rootfs"))?;
            } else {
                std::fs::rename(ws.join("squash"), ws.join("rootfs"))?;
            }
            Ok(())
        }
        Layout::Installer | Layout::Tree => Ok(()),
    }
}

/// A mounted rootfs. Unmounts itself on Drop.
pub struct Mounted {
    path: PathBuf,
    mountpoint: Option<PathBuf>,
}

impl Mounted {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        if let Some(mp) = &self.mountpoint {
            let _ = Command::new("umount").arg(mp).status();
        }
    }
}

pub fn mount(layout: &Layout, ws: &Path) -> Result<Mounted> {
    let rootfs = ws.join("rootfs");
    match layout {
        Layout::Flat { .. } => Ok(Mounted { path: rootfs, mountpoint: None }),
        Layout::LiveOs { .. } if !is_nested(ws) => Ok(Mounted { path: rootfs, mountpoint: None }),
        Layout::LiveOs { .. } => {
            run(Command::new("mount").args(["-o", "loop"]).arg(nested_img(ws)).arg(&rootfs))
                .context("loop mounting rootfs.img failed")?;
            Ok(Mounted { path: rootfs.clone(), mountpoint: Some(rootfs) })
        }
        Layout::Layered { chain } => {
            let dirs: Vec<PathBuf> =
                chain.iter().map(|c| ws.join("layers").join(layer_name(c))).collect();
            let (top, lowers) = dirs.split_last().context("empty layer chain")?;
            if lowers.is_empty() {
                // bottom layer only, nothing to stack
                return Ok(Mounted { path: top.clone(), mountpoint: None });
            }
            // overlayfs wants the highest lower layer FIRST
            let lowerdir = lowers
                .iter()
                .rev()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(":");
            // The layer you edit IS the overlay upperdir, so the kernel writes
            // proper whiteouts straight into it. Repacking = just squash it.
            let work = ws.join("ovl-work");
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&work)?;
            let opts = format!(
                "lowerdir={lowerdir},upperdir={},workdir={}",
                top.display(),
                work.display()
            );
            run(Command::new("mount")
                .args(["-t", "overlay", "overlay", "-o", &opts])
                .arg(&rootfs))
            .context("overlay mount failed (is the overlay kernel module loaded?)")?;
            Ok(Mounted { path: rootfs.clone(), mountpoint: Some(rootfs) })
        }
        Layout::Tree => Ok(Mounted { path: ws.join("iso"), mountpoint: None }),
        Layout::Installer => bail!("installer ISOs have no rootfs to mount"),
    }
}

/// Squash the edited rootfs back into the ISO tree. Rootfs must be unmounted.
pub fn repack(layout: &Layout, tree: &Path, ws: &Path, comp: &str) -> Result<()> {
    let Some(image) = layout.image() else { return Ok(()) };
    let image = tree.join(image);
    let src = match layout {
        Layout::Layered { chain } => {
            let _ = std::fs::remove_dir_all(ws.join("ovl-work"));
            ws.join("layers").join(layer_name(chain.last().unwrap()))
        }
        Layout::LiveOs { .. } if is_nested(ws) => {
            fsck(&nested_img(ws))?;
            ws.join("squash")
        }
        _ => ws.join("rootfs"),
    };
    println!("🌀 squashing {} ({comp}, this takes a sec)...", image.display());
    squash::squash(&src, &image, comp)?;

    // Old signatures can't match the new image. Booting/installing with a
    // stale one fails, so drop it.
    for ext in ["gpg", "sig"] {
        let sig = PathBuf::from(format!("{}.{ext}", image.display()));
        if sig.exists() {
            println!("⚠️  removing stale signature {}", sig.display());
            std::fs::remove_file(sig)?;
        }
    }
    Ok(())
}
