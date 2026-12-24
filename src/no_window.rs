//! What takes the place of `window.rs` in a build without the feature `window`.

use anyhow::{Result, bail};
use axum::Router;

/// There are never any.
pub enum Windows {}

impl Windows {
    pub fn new() -> Result<Windows> {
        bail!("this build has no window: use one of the commands that --help lists")
    }

    pub fn run(self, _: Router) -> Result<()> {
        match self {}
    }
}
