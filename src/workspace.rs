//! A workdir looks like:
//!
//!   workdir/
//!     isolate-state.toml  <- state: distro, original ISO or recipe, layout
//!     iso/                <- ISO tree (installer mode / FreeBSD: edit stuff here)
//!     rootfs/             <- what you chroot into (see rootfs.rs for the rest)

use crate::distro::{self, common, Ctx, Layout, OpenOpts};
use crate::scratch::{self, Recipe};
use crate::{chroot, iso, rootfs, squash};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const STATE: &str = "isolate-state.toml";
const OLD_STATE: &str = "isolate.toml"; // v0.1/v0.2 workdirs

#[derive(Serialize, Deserialize)]
struct State {
    distro: String,
    /// None = built from the void with a recipe.
    #[serde(default)]
    original_iso: Option<PathBuf>,
    comp: String,
    #[serde(default)]
    kernels_at_open: Vec<String>,
    layout: Layout,
    #[serde(default)]
    recipe: Option<Recipe>,
}

pub struct Workspace {
    dir: PathBuf,
    state: State,
}

fn prep_dir(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let dir = std::fs::canonicalize(dir).with_context(|| format!("can't use folder {}", dir.display()))?;
    if dir.join(STATE).exists() {
        bail!("{} is already an ISOlate workdir, use a new folder", dir.display());
    }
    Ok(dir)
}

impl Workspace {
    fn tree(&self) -> PathBuf {
        self.dir.join("iso")
    }

    fn distro(&self) -> Result<Box<dyn distro::Distro>> {
        distro::by_id(&self.state.distro)
            .with_context(|| format!("unknown distro id {}", self.state.distro))
    }

    /// Start from an existing ISO.
    pub fn open(iso_path: &Path, dir: &Path, opts: &OpenOpts) -> Result<Self> {
        let iso_path = std::fs::canonicalize(iso_path)
            .with_context(|| format!("can't find the ISO {}", iso_path.display()))?;
        let dir = prep_dir(dir)?;

        let probe = iso::probe(&iso_path)?;
        let d = distro::detect(&probe).context("couldn't tell what distro this is 💀")?;
        println!("🔍 detected {} (volume: {})", d.name(), probe.volid);

        let tree = dir.join("iso");
        println!("📦 extracting ISO...");
        iso::extract(&iso_path, &tree)?;

        let layout = d.layout(&tree, opts)?;
        let comp = match layout.image() {
            Some(img) => squash::compression(&tree.join(img))?,
            None => "xz".into(),
        };
        rootfs::unpack(&layout, &tree, &dir)?;

        let kernels_at_open = match layout {
            Layout::Installer => {
                println!("ℹ️  installer ISO, no rootfs. Edit files in {} then build", tree.display());
                vec![]
            }
            _ => common::kernels(rootfs::mount(&layout, &dir)?.path()),
        };

        let ws = Workspace {
            dir,
            state: State {
                distro: d.id().into(),
                original_iso: Some(iso_path),
                comp,
                kernels_at_open,
                layout,
                recipe: None,
            },
        };
        ws.save()?;
        Ok(ws)
    }

    /// Start from the void 🕳️ with a recipe.
    pub fn new(recipe_path: &Path, dir: &Path) -> Result<Self> {
        let recipe = scratch::load_recipe(recipe_path)?;
        let dir = prep_dir(dir)?;
        let layout = scratch::layout_for(recipe.base);
        let ws = Workspace {
            dir,
            state: State {
                distro: recipe.base.id().into(),
                original_iso: None,
                comp: recipe.compression.clone(),
                kernels_at_open: vec![],
                layout,
                recipe: Some(recipe),
            },
        };
        // save first, so a failed bootstrap can still be inspected/chrooted
        ws.save()?;
        scratch::create(ws.state.recipe.as_ref().unwrap(), &ws.dir, &ws.state.layout)?;
        Ok(ws)
    }

    pub fn load(dir: &Path) -> Result<Self> {
        let dir = std::fs::canonicalize(dir)
            .with_context(|| format!("can't find the work folder {}", dir.display()))?;
        let raw = std::fs::read_to_string(dir.join(STATE))
            .or_else(|_| std::fs::read_to_string(dir.join(OLD_STATE)))
            .context("not an ISOlate workdir, run `isolate open` or `isolate new` first")?;
        Ok(Workspace { dir, state: toml::from_str(&raw)? })
    }

    fn save(&self) -> Result<()> {
        std::fs::write(self.dir.join(STATE), toml::to_string(&self.state)?)?;
        Ok(())
    }

    pub fn chroot(&self, command: Option<&str>) -> Result<()> {
        if let Layout::Installer = self.state.layout {
            bail!(
                "installer ISO, nothing to chroot into. Edit files in {} directly, then build",
                self.tree().display()
            );
        }
        let d = self.distro()?;
        let m = rootfs::mount(&self.state.layout, &self.dir)?;
        let root = m.path();
        if d.foreign() {
            return chroot::host_shell(root, command, d.chroot_hint().unwrap_or("not chrootable from here"));
        }
        if !root.join("bin/sh").exists() && !root.join("usr/bin/sh").exists() {
            return chroot::host_shell(
                root,
                command,
                "nothing to run in there yet (no /bin/sh), so here's the void from the outside",
            );
        }
        if let (Some(hint), None) = (d.chroot_hint(), command) {
            println!("💡 {hint}");
        }
        chroot::enter(root, command, false)
    }

    pub fn build(&self, out: &Path) -> Result<()> {
        let out = std::path::absolute(out)?;
        if let Some(r) = &self.state.recipe {
            return scratch::build(r, &self.dir, &self.state.layout, &out);
        }

        let d = self.distro()?;
        let tree = self.tree();
        let layout = &self.state.layout;
        let original = self.state.original_iso.as_ref().context("no original ISO recorded")?;

        if !matches!(layout, Layout::Installer) {
            {
                let m = rootfs::mount(layout, &self.dir)?;
                d.before_squash(&Ctx {
                    rootfs: m.path(),
                    tree: &tree,
                    layout,
                    kernels_at_open: &self.state.kernels_at_open,
                })?;
            } // <- unmounted here
            rootfs::repack(layout, &tree, &self.dir, &self.state.comp)?;
        }
        d.after_squash(&tree)?;

        println!("💿 rebuilding ISO...");
        iso::rebuild(original, &tree, &out)?;
        d.after_iso(&out)
    }
}
