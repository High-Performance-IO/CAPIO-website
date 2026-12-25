//! What takes the place of `window.rs` in a build without the feature `window`.

use std::sync::Arc;

use anyhow::{Result, bail};

use crate::dashboard::Dashboard;

/// There are never any.
pub enum Windows {}

impl Windows {
    pub fn new() -> Result<Windows> {
        bail!("this build has no window: use one of the commands that --help lists")
    }

    pub fn run(self, _: Arc<Dashboard>) -> Result<()> {
        match self {}
    }
}
