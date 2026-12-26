//! The earlier export code's own walk and probe.

use crate::utils::ffprobe::output;
use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};

const IGNORED_EXT: &[&str] = &[
    "xmp", "thm", "cpf", "txt", "md", "json", "csv", "xml", "html", "log", "ds_store", "sqlite",
    "pek", "cfa", "bim", "sec", "ppn", "modd", "moff", "xml_", "idx", "db", "ini", "plist",
];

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

/// Depth-first, sorted for determinism. Skips dotfiles and `.secondsticks/`.
pub fn media_candidates(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    visit(root, &mut out)?;
    out.sort();
    Ok(out)
}

fn visit(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries =
        std::fs::read_dir(dir).with_context(|| format!("reading directory {}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            visit(&p, out)?;
        } else if !is_ignored(&p) {
            out.push(p);
        }
    }
    Ok(())
}

fn is_ignored(p: &Path) -> bool {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(ext) => IGNORED_EXT.contains(&ext.as_str()),
        None => true, // no extension — not media we can probe meaningfully
    }
}
