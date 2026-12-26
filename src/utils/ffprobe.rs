//! ffprobe wrapper — the imperative shell's only source of media facts.

use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::path::Path;
use std::process::Command;

/// Verify ffprobe is present and >= 6.0. Flag semantics changed at 6
/// (`-vsync` -> `-fps_mode`); a stale 4.x behaves subtly differently rather
/// than erroring, so fail loudly here (plan §7).
pub fn check_version() -> Result<String> {
    let out = Command::new("ffprobe")
        .arg("-version")
        .output()
        .context("ffprobe not found on PATH — install ffmpeg >= 6.0")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next().unwrap_or_default().to_string();
    let major = first
        .split_whitespace()
        .nth(2)
        .map(|t| t.trim_start_matches('n'))
        .and_then(|t| t.split('.').next())
        .and_then(|t| t.parse::<u32>().ok());
    match major {
        Some(m) if m >= 6 => Ok(first),
        Some(m) => bail!("ffmpeg {m}.x found, need >= 6.0 — flag semantics differ ({first})"),
        None => Ok(first), // unparseable build string (distro custom); don't block
    }
}

/// Names this ffprobe in the database, such as `ffprobe 9.1`.
pub fn source_name() -> Result<String> {
    let line = check_version()?;
    let version = line.split_whitespace().nth(2).unwrap_or("unknown");
    Ok(format!("ffprobe {version}"))
}

/// All of ffprobe's output for one file.
pub fn output(path: &Path) -> Result<Value> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .with_context(|| format!("running ffprobe on {}", path.display()))?;

    if !out.status.success() {
        let reason = String::from_utf8_lossy(&out.stderr);
        bail!(
            "ffprobe cannot read it: {}",
            reason.lines().last().unwrap_or("no reason given")
        );
    }
    serde_json::from_slice(&out.stdout)
        .with_context(|| format!("parsing ffprobe json for {}", path.display()))
}
