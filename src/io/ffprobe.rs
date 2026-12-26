//! ffprobe wrapper — the imperative shell's only source of media facts.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Camera,
    Audio,
}

#[derive(Debug, Clone)]
pub struct Probe {
    pub path: PathBuf,
    pub filename: String,
    pub kind: Kind,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    /// `r_frame_rate`, as a rational string.
    pub fps: String,
    /// `avg_frame_rate` — compared against `fps` for the VFR gate (plan §5.2).
    pub avg_fps: String,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Probe {
    /// Plan §5.2: r_frame_rate vs avg_frame_rate differing by >0.1% means VFR.
    pub fn is_vfr(&self) -> bool {
        if self.kind != Kind::Camera {
            return false;
        }
        let a = rational(&self.fps);
        let b = rational(&self.avg_fps);
        match (a, b) {
            (Some(a), Some(b)) if a > 0.0 && b > 0.0 => ((a - b).abs() / a) > 0.001,
            _ => false,
        }
    }
}

fn rational(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let n: f64 = n.trim().parse().ok()?;
    let d: f64 = d.trim().parse().ok()?;
    if d == 0.0 {
        None
    } else {
        Some(n / d)
    }
}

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

pub fn probe(path: &Path) -> Result<Probe> {
    let v = output(path).with_context(|| format!("probing {}", path.display()))?;

    let streams = v["streams"].as_array().cloned().unwrap_or_default();

    let video = streams.iter().find(|s| {
        s["codec_type"] == "video"
            // cover art in an audio file is a video stream; not a camera clip
            && s["disposition"]["attached_pic"].as_i64().unwrap_or(0) == 0
    });
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");

    if video.is_none() && audio.is_none() {
        bail!("no usable streams in {}", path.display());
    }

    let duration = v["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            video
                .or(audio)
                .and_then(|s| s["duration"].as_str())
                .and_then(|s| s.parse::<f64>().ok())
        })
        .ok_or_else(|| anyhow!("no duration reported for {}", path.display()))?;

    let kind = if video.is_some() {
        Kind::Camera
    } else {
        Kind::Audio
    };

    Ok(Probe {
        path: path.to_path_buf(),
        filename: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        kind,
        duration,
        width: video.and_then(|s| s["width"].as_u64()).unwrap_or(0) as u32,
        height: video.and_then(|s| s["height"].as_u64()).unwrap_or(0) as u32,
        fps: video
            .and_then(|s| s["r_frame_rate"].as_str())
            .unwrap_or("24/1")
            .to_string(),
        avg_fps: video
            .and_then(|s| s["avg_frame_rate"].as_str())
            .unwrap_or("24/1")
            .to_string(),
        sample_rate: audio
            .and_then(|s| s["sample_rate"].as_str())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(48_000),
        channels: audio.and_then(|s| s["channels"].as_u64()).unwrap_or(2) as u16,
    })
}
