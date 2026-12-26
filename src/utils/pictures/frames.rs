//! The frame store: pictures from a clip, by frame number, kept in `work/frames` (plan §5.13, part 1).
//!
//! A cache. Deleting it loses nothing but time.

use super::numbers::choose;
use super::sheet::sheet;
use anyhow::{bail, ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use image::codecs::jpeg::JpegEncoder;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Widths in pixels. Never enlarged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    Full,
}

impl Size {
    fn name(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Full => "full",
        }
    }

    fn width(self) -> u32 {
        match self {
            Size::Small => 480,
            Size::Full => 1536,
        }
    }
}

/// A clip to take pictures from.
pub struct Clip<'a> {
    pub file_id: &'a str,
    pub path: &'a Path,
    pub fps: f64,
}

/// One picture for each number, in order. `numbers` must be in order, without repeats.
pub fn frames(work: &Path, clip: &Clip, numbers: &[u64], size: Size) -> Result<Vec<PathBuf>> {
    let folder = work.join("frames").join(clip.file_id).join(size.name());
    let path = |n: &u64| folder.join(format!("{n}.jpg"));
    let wanted: Vec<u64> = numbers
        .iter()
        .copied()
        .filter(|n| !path(n).is_file())
        .collect();
    if let Some(first) = wanted.first() {
        std::fs::create_dir_all(&folder)?;
        let fresh = tempfile::tempdir_in(&folder)?;
        let width = size.width();
        let filter = format!(
            "select='{}',scale='min({width},iw)':-2",
            choose(&wanted, *first).replace(',', "\\,")
        );
        let mut command = Command::new("ffmpeg");
        command.args(["-v", "error", "-nostdin"]);
        if *first > 0 {
            // Half a frame early, so that rounding cannot skip the first one.
            let start = (*first as f64 - 0.5) / clip.fps;
            command.args(["-ss", &format!("{start:.6}")]);
        }
        let out = command
            .arg("-i")
            .arg(clip.path)
            .args(["-an", "-vf", &filter, "-fps_mode", "passthrough"])
            .args(["-frames:v", &wanted.len().to_string()])
            .args(["-q:v", "3"])
            .arg(fresh.path().join("%d.jpg"))
            .output()
            .context("running ffmpeg")?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            bail!(
                "ffmpeg cannot take frames from it: {}",
                said.lines().last().unwrap_or("")
            );
        }
        let made = std::fs::read_dir(fresh.path())?.count();
        ensure!(
            made == wanted.len(),
            "{} frames were asked for, but it gave {made}; it may be damaged",
            wanted.len()
        );
        for (i, number) in wanted.iter().enumerate() {
            std::fs::rename(fresh.path().join(format!("{}.jpg", i + 1)), path(number))?;
        }
    }
    Ok(numbers.iter().map(path).collect())
}

/// A contact sheet, as a JPEG in base64.
pub fn sheet_of(work: &Path, clip: &Clip, numbers: &[u64]) -> Result<String> {
    let paths = frames(work, clip, numbers, Size::Small)?;
    let pictures = numbers
        .iter()
        .zip(&paths)
        .map(|(n, path)| {
            let picture =
                image::open(path).with_context(|| format!("opening {}", path.display()))?;
            Ok((*n, picture.into_rgb8()))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&sheet(&pictures))?;
    Ok(BASE64_STANDARD.encode(jpeg))
}

/// A full-quality frame, in base64.
pub fn full_frame(path: &Path) -> Result<String> {
    Ok(BASE64_STANDARD.encode(std::fs::read(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each frame is a flat grey, brighter than the one before.
    fn clip(folder: &Path) -> PathBuf {
        let path = folder.join("clip.mp4");
        let grey = "color=black:size=64x36:rate=24:duration=2,format=gray,geq=lum='16+4*N'";
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", grey, "-c:v", "libx264"])
            .args(["-qp", "0", "-g", "12", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status();
        assert!(made.unwrap().success());
        path
    }

    fn brightness(path: &Path) -> i32 {
        i32::from(image::open(path).unwrap().into_rgb8().get_pixel(5, 5).0[0])
    }

    #[test]
    fn gives_exactly_the_frames_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = clip(dir.path());
        let clip = Clip {
            file_id: "x",
            path: &path,
            fps: 24.0,
        };
        let get = |numbers: &[u64]| frames(dir.path(), &clip, numbers, Size::Small);
        let all: Vec<u64> = (0..48).collect();
        let all: Vec<i32> = get(&all).unwrap().iter().map(|p| brightness(p)).collect();
        std::fs::remove_dir_all(dir.path().join("frames")).unwrap();
        for wanted in [&[17, 18, 25][..], &[30, 40, 47], &[0, 24]] {
            for (n, path) in wanted.iter().zip(get(wanted).unwrap()) {
                assert_eq!(brightness(&path), all[*n as usize], "frame {n}");
            }
        }
        assert!(get(&[47, 48]).is_err(), "there is no frame 48");
    }
}
