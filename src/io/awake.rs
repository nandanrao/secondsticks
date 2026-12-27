//! Keeps the Mac from going to sleep during long work.

use anyhow::{Context, Result};
use std::process::{Child, Command, Stdio};

/// Holds the Mac and its disks awake until dropped. If this program is killed instead, `caffeinate`
/// notices and ends by itself.
pub struct Awake(Child);

impl Awake {
    pub fn hold() -> Result<Self> {
        Command::new("/usr/bin/caffeinate")
            .args(["-i", "-m", "-w", &std::process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
            .context("starting caffeinate, which keeps the Mac awake")
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // It may have ended already, and it ends with this program anyway.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
