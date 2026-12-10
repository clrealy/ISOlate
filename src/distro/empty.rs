use super::{Distro, Layout, Mode, OpenOpts, Probe};
use anyhow::Result;
use std::path::Path;

/// `base = "empty"` from-scratch builds. Never detected from an ISO.
pub struct Empty;

impl Distro for Empty {
    fn id(&self) -> &'static str {
        "empty"
    }
    fn name(&self) -> &'static str {
        "Empty (the void 🕳️, from scratch only)"
    }
    fn modes(&self) -> &'static [Mode] {
        &[Mode::Live]
    }
    fn matches(&self, _p: &Probe) -> bool {
        false
    }
    fn layout(&self, _tree: &Path, _opts: &OpenOpts) -> Result<Layout> {
        Ok(Layout::Tree)
    }
}
