//! Making one proxy: encoded beside its place, checked, and only then put there.

use super::encode::{arguments, problem};
use crate::utils::annotations::shapes::Probe;
use crate::utils::fingerprint::{fingerprint, Fingerprint};
use crate::utils::{facts, ffprobe};
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::path::Path;
use std::process::Command;

/// The Mac's own encoder is many times faster; elsewhere, or if it is busy, x264 does the same.
pub fn encoder() -> Result<&'static str> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()?;
    let list = String::from_utf8_lossy(&out.stdout);
    let has = |name: &&str| list.contains(*name);
    let known = ["h264_videotoolbox", "libx264"];
    known
        .into_iter()
        .find(has)
        .context("this ffmpeg cannot encode H.264")
}

pub struct Made {
    pub file: Fingerprint,
    pub probe: Probe,
}

pub fn make(original: &Path, probe: &Probe, target: &Path, encoder: &str) -> Result<Made> {
    ensure!(
        !target.exists(),
        "there is already a file at {}",
        target.display()
    );
    let video = probe.video.as_ref().context("it has no picture")?;
    let folder = target.parent().context("the proxy has no folder")?;
    std::fs::create_dir_all(folder)?;
    let partial = target.with_extension("partial");
    let made = encode(original, probe, &arguments(probe, video, encoder), &partial);
    let made = made.and_then(|made| {
        std::fs::rename(&partial, target)?;
        Ok(made)
    });
    if made.is_err() && partial.exists() {
        std::fs::remove_file(&partial)?;
    }
    made
}

fn encode(original: &Path, probe: &Probe, arguments: &[String], partial: &Path) -> Result<Made> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-y", "-i"])
        .arg(original)
        .args(arguments)
        .arg(partial)
        .output()
        .context("running ffmpeg")?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!(
            "ffmpeg could not make it: {}",
            said.lines().last().unwrap_or("no reason given")
        );
    }
    let made = facts::probe(ffprobe::output(partial)?).map_err(|e| anyhow!(e))?;
    if let Some(problem) = problem(probe, &made) {
        bail!("the proxy came out wrong: {problem}");
    }
    Ok(Made {
        file: fingerprint(partial)?,
        probe: made,
    })
}

/// Free space where `folder` is, or will be.
pub fn free_bytes(folder: &Path) -> Result<u64> {
    let there = folder
        .ancestors()
        .find(|f| f.exists())
        .context("the folder has no drive")?;
    let out = Command::new("df")
        .args(["-Pk"])
        .arg(there)
        .output()
        .context("running df")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().last().context("df said nothing")?;
    // Counted from the end of the numbers, because a drive's name can hold spaces.
    let fields: Vec<&str> = line.split_whitespace().collect();
    let used = fields
        .iter()
        .position(|f| f.ends_with('%'))
        .context("df gave no size")?;
    let free: u64 = fields[used - 1].parse().context("df gave no free space")?;
    Ok(free * 1024)
}
