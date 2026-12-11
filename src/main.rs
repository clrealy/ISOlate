//! ISOlate — get in the ISO.
//!
//! Flow (from an ISO):
//!   isolate open  <distro.iso> <workdir>   # extract ISO + unpack rootfs
//! Flow (from the void 🕳️):
//!   isolate init --base ubuntu <dir>       # starter recipe
//!   isolate new <dir>/isolate.toml <workdir>
//!   isolate chroot <workdir>               # hop into the rootfs, do your thing
//!   isolate build <workdir> <out.iso>      # repack, fix metadata, rebuild ISO

mod bsd;
mod chroot;
mod distro;
mod iso;
mod rootfs;
mod scratch;
mod squash;
mod util;
mod workspace;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use distro::OpenOpts;
use workspace::Workspace;

#[derive(Parser)]
#[command(name = "isolate", version, about = "ISOlate — get in the ISO. 🧊 Or build one from the void 🕳️")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Figure out what distro an ISO is (no root needed)
    Detect { iso: PathBuf },
    /// Extract an ISO and its rootfs into a workdir
    Open {
        iso: PathBuf,
        workdir: PathBuf,
        /// Layered Ubuntu ISOs: layer to edit (default: minimal.standard)
        #[arg(long)]
        layer: Option<String>,
    },
    /// Write a starter recipe (isolate.toml + build.sh + overlay/)
    Init {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long, value_enum, default_value = "ubuntu")]
        base: scratch::Base,
    },
    /// Build a system from the void 🕳️ with a recipe
    New { recipe: PathBuf, workdir: PathBuf },
    /// Chroot into the workdir's rootfs (or run one command with -c)
    Chroot {
        workdir: PathBuf,
        #[arg(short, long)]
        command: Option<String>,
    },
    /// Repack the rootfs and build a new ISO
    Build { workdir: PathBuf, out: PathBuf },
    /// List supported distros and modes
    Distros,
    /// Check which tools are installed (and what's missing)
    Doctor,
}

fn main() {
    util::fix_path();
    if let Err(e) = real_main() {
        // the whole "because…" chain on one line, no backtrace dump
        eprintln!("❌ {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Detect { iso } => {
            let probe = iso::probe(&iso)?;
            let d = distro::detect(&probe).context("couldn't tell what distro this is 💀")?;
            println!("{} ({}), volume: {}", d.name(), d.id(), probe.volid);
            for m in d.modes() {
                println!("  mode: {m:?}");
            }
        }
        Cmd::Open { iso, workdir, layer } => {
            util::require_root()?;
            Workspace::open(&iso, &workdir, &OpenOpts { layer })?;
            println!("✅ opened. next: sudo isolate chroot {}", workdir.display());
        }
        Cmd::Init { dir, base } => scratch::init(&dir, base)?,
        Cmd::New { recipe, workdir } => {
            util::require_root()?;
            Workspace::new(&recipe, &workdir)?;
            println!("✅ your system exists now. next: sudo isolate chroot {0}  or  sudo isolate build {0} out.iso", workdir.display());
        }
        Cmd::Chroot { workdir, command } => {
            util::require_root()?;
            Workspace::load(&workdir)?.chroot(command.as_deref())?;
        }
        Cmd::Build { workdir, out } => {
            util::require_root()?;
            Workspace::load(&workdir)?.build(&out)?;
            println!("✅ built {}", out.display());
        }
        Cmd::Doctor => {
            if !util::doctor() {
                std::process::exit(1);
            }
        }
        Cmd::Distros => {
            for d in distro::all() {
                println!("{:<10} {:<36} {:?}", d.id(), d.name(), d.modes());
            }
        }
    }
    Ok(())
}
