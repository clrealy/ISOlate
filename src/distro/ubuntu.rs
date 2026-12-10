//! Ubuntu. Two flavors of ISO:
//!
//! - Classic: `casper/filesystem.squashfs` is the whole rootfs.
//! - Layered (23.10+ desktop): the rootfs is split into stacked overlay layers
//!   named like a chain, each name extending the one below it.
//!
//! ```text
//! minimal.squashfs                 base system
//! minimal.standard.squashfs        + the "default" desktop apps
//! minimal.standard.live.squashfs   + live-session-only stuff
//! (plus language layers like minimal.standard.en.squashfs)
//! ```
//!
//! The installer copies minimal (+ standard), the live session also stacks
//! .live on top. We overlay-mount the chain up to the layer you pick and
//! your changes land in THAT layer only.

use super::{common, Ctx, Distro, Layout, Mode, OpenOpts, Probe};
use crate::rootfs::layer_name;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

pub struct Ubuntu;

const DEFAULT_LAYER: &str = "minimal.standard";

impl Distro for Ubuntu {
    fn id(&self) -> &'static str {
        "ubuntu"
    }
    fn name(&self) -> &'static str {
        "Ubuntu (+ flavors, classic + layered)"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live]
    }

    fn matches(&self, p: &Probe) -> bool {
        p.has_prefix("/casper/")
    }

    fn layout(&self, tree: &Path, opts: &OpenOpts) -> Result<Layout> {
        let casper = tree.join("casper");
        if casper.join("filesystem.squashfs").exists() {
            return Ok(Layout::Flat { image: "casper/filesystem.squashfs".into() });
        }

        let mut layers: Vec<String> = std::fs::read_dir(&casper)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|n| n.strip_suffix(".squashfs").map(String::from))
            .collect();
        layers.sort();
        if layers.is_empty() {
            bail!("no squashfs in casper/, weird Ubuntu ISO 🤨");
        }
        println!("🥞 layered ISO. layers: {}", layers.join(", "));

        let target = match &opts.layer {
            Some(l) => l.clone(),
            None if layers.iter().any(|l| l == DEFAULT_LAYER) => DEFAULT_LAYER.into(),
            None => layers.iter().min_by_key(|l| l.len()).unwrap().clone(),
        };
        if !layers.contains(&target) {
            bail!("no layer named {target}. pick one with --layer: {}", layers.join(", "));
        }

        // "a.b.c" -> ["a", "a.b", "a.b.c"]
        let parts: Vec<&str> = target.split('.').collect();
        let mut chain = vec![];
        for i in 1..=parts.len() {
            let name = parts[..i].join(".");
            if !layers.contains(&name) {
                bail!("layer {target} sits on {name}, but {name}.squashfs is missing");
            }
            chain.push(PathBuf::from(format!("casper/{name}.squashfs")));
        }
        println!("✏️  editing layer {target} (change with --layer)");
        Ok(Layout::Layered { chain })
    }

    fn before_squash(&self, ctx: &Ctx) -> Result<()> {
        let casper = ctx.tree.join("casper");
        common::refresh_kernel(ctx.rootfs, &casper, "vmlinuz-", "initrd.img-")?;

        match ctx.layout {
            Layout::Layered { chain } => {
                let top = layer_name(chain.last().unwrap());
                common::dpkg_manifest(ctx.rootfs, &casper.join(format!("{top}.manifest")))?;
                let size = common::dir_size(ctx.rootfs)?;
                std::fs::write(casper.join(format!("{top}.size")), format!("{size}\n"))?;
                common::set_install_source_size(
                    &casper.join("install-sources.yaml"),
                    &format!("{top}.squashfs"),
                    size,
                )?;
            }
            _ => {
                common::dpkg_manifest(ctx.rootfs, &casper.join("filesystem.manifest"))?;
                common::write_size(ctx.rootfs, &casper.join("filesystem.size"))?;
            }
        }
        Ok(())
    }

    fn after_squash(&self, tree: &Path) -> Result<()> {
        common::regen_checksums(tree)
    }
}
