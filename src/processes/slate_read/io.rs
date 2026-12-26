//! Reading sound around a slate, and keeping what a person needs to check it.

use crate::utils::annotations::shapes::AudioFacts;
use crate::utils::sound::mix;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const RATE: u32 = 48000;

/// The original sound between two times, all tracks together.
pub fn samples(
    path: &Path,
    tracks: &[AudioFacts],
    start_s: f64,
    length_s: f64,
) -> Result<Vec<f32>> {
    let filter = format!("{},aresample={RATE}[out]", mix(tracks));
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin"])
        .args([
            "-ss",
            &format!("{start_s:.6}"),
            "-t",
            &format!("{length_s:.6}"),
            "-i",
        ])
        .arg(path)
        .args([
            "-filter_complex",
            &filter,
            "-map",
            "[out]",
            "-f",
            "f32le",
            "-",
        ])
        .output()
        .context("running ffmpeg")?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!(
            "ffmpeg cannot read its sound: {}",
            said.lines().last().unwrap_or("")
        );
    }
    let (samples, _) = out.stdout.as_chunks::<4>();
    Ok(samples.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

/// The folder where a file's slates are kept for a person to look at and listen to.
pub fn folder(work: &Path, file_id: &str) -> PathBuf {
    work.join("slates").join(file_id)
}

pub fn keep_sound(
    folder: &Path,
    name: &str,
    path: &Path,
    start_s: f64,
    length_s: f64,
) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-y"])
        .args([
            "-ss",
            &start_s.to_string(),
            "-t",
            &length_s.to_string(),
            "-i",
        ])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "24000"])
        .arg(folder.join(format!("{name}.wav")))
        .status()?;
    if !status.success() {
        bail!("ffmpeg could not keep the sound of a slate");
    }
    Ok(())
}

pub fn keep_picture(folder: &Path, name: &str, frame: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    std::fs::copy(frame, folder.join(format!("{name}.jpg")))?;
    Ok(())
}
