//! The window of the program: native, drawn by egui. The manual opens in the browser.

use std::sync::Arc;

use anyhow::Result;

use crate::dashboard::Dashboard;

/// The window, before it opens.
pub struct Windows;

impl Windows {
    /// Check that there is a screen to open the window on.
    pub fn new() -> Result<Windows> {
        #[cfg(all(unix, not(target_os = "macos")))]
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            anyhow::bail!(
                "there is no screen to open the window on: --help lists the commands without it"
            );
        }
        Ok(Windows)
    }

    /// Show the dashboard until the window is closed.
    pub fn run(self, dashboard: Arc<Dashboard>) -> Result<()> {
        crate::ui::run(dashboard)
    }
}
