//! How a proxy is encoded, where it goes, and how it is checked.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::{Probe, VideoFacts};
use std::path::{Component, Path, PathBuf};

pub const PRESET: &str = "h264-1080";
const SHORT_SIDE: u32 = 1080;
const VIDEO_BITS: f64 = 12_000_000.0;
/// Uncompressed 16-bit sound.
const SAMPLE_BITS: f64 = 16.0;

/// Where the proxy of the file at `original` goes. The folders are kept, so that two cards that both hold
/// `C0001.MP4` do not collide.
pub fn target(folder: &Path, original: &Path) -> PathBuf {
    let inside = original.strip_prefix("/Volumes").unwrap_or(original);
    let mut path = folder.to_path_buf();
    path.extend(
        inside
            .components()
            .filter(|c| matches!(c, Component::Normal(_))),
    );
    let stem = original.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}_Proxy.mov"))
}

/// The same shape with a short side of 1080, never enlarged. H.264 needs even numbers.
fn size(video: &VideoFacts) -> (u32, u32) {
    let short = video.width.min(video.height);
    let scale = (f64::from(SHORT_SIDE) / f64::from(short)).min(1.0);
    let even = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32 * 2).max(2);
    (even(video.width), even(video.height))
}

pub fn bytes(probe: &Probe) -> u64 {
    let sound: f64 = probe
        .audio
        .iter()
        .map(|a| f64::from(a.sample_rate) * f64::from(a.channels) * SAMPLE_BITS)
        .sum();
    ((VIDEO_BITS + sound) / 8.0 * probe.duration_s) as u64
}

/// ffmpeg's arguments between the input and the output.
pub fn arguments(probe: &Probe, video: &VideoFacts, encoder: &str) -> Vec<String> {
    let (width, height) = size(video);
    // The mark: a P in a box, bottom left, so no one mistakes a proxy for the original.
    let unit = (width.min(height) / 90).max(1);
    let part = |x: u32, up: u32, w: u32, h: u32, fill: String| {
        format!(
            "drawbox=x={}:y=ih-{}:w={}:h={}:color=white@0.6:t={fill}",
            (3 + x) * unit,
            (3 + up) * unit,
            w * unit,
            h * unit
        )
    };
    let filter = [
        format!("scale={width}:{height}:out_range=tv:out_color_matrix=bt709"),
        "format=yuv420p".into(),
        part(0, 7, 7, 7, (unit / 2).max(1).to_string()),
        part(2, 6, 1, 5, "fill".into()),
        part(3, 6, 2, 1, "fill".into()),
        part(3, 4, 2, 1, "fill".into()),
        part(4, 5, 1, 1, "fill".into()),
    ]
    .join(",");
    let mut args: Vec<String> = ["-map", "0:v:0", "-map", "0:a?", "-vf", &filter]
        .map(String::from)
        .into();
    let fixed = [
        "-c:v",
        encoder,
        "-profile:v",
        "main",
        "-b:v",
        "12M",
        "-g",
        "12",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-fps_mode",
        "passthrough",
        "-c:a",
        "pcm_s16le",
    ];
    args.extend(fixed.map(String::from));
    // ffmpeg drops it from some cameras' files by default.
    if let Some(timecode) = &video.timecode {
        args.extend(["-timecode".into(), timecode.clone()]);
    }
    if probe.audio.is_empty() {
        args.push("-an".into());
    }
    args.extend(["-f".into(), "mov".into()]);
    args
}

/// What is wrong with a finished proxy. Premiere needs it to match its original exactly.
pub fn problem(original: &Probe, proxy: &Probe) -> Option<String> {
    let (Some(a), Some(b)) = (&original.video, &proxy.video) else {
        return Some("it has no picture".into());
    };
    let sound = |p: &Probe| -> Vec<(u32, u32)> {
        let track = |t: &crate::utils::annotations::shapes::AudioFacts| (t.sample_rate, t.channels);
        p.audio.iter().map(track).collect()
    };
    let differs = |what: &str, a: String, b: String| {
        (a != b).then(|| format!("its {what} is {b}, but the original's is {a}"))
    };
    let count = |v: &VideoFacts| v.frames.map_or("unknown".into(), |f| f.to_string());
    let code = |v: &VideoFacts| v.timecode.clone().unwrap_or("none".into());
    differs("frame count", count(a), count(b))
        .or_else(|| differs("frame rate", a.fps.clone(), b.fps.clone()))
        .or_else(|| match a.timecode {
            // An original without one gets none, but some writers add zeros.
            None => None,
            Some(_) => differs("timecode", code(a), code(b)),
        })
        .or_else(|| {
            let (a, b) = (
                format!("{:?}", sound(original)),
                format!("{:?}", sound(proxy)),
            );
            differs("sound (rate and channels of each track)", a, b)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::annotations::shapes::MediaType;

    fn clip(width: u32, height: u32) -> Probe {
        Probe {
            media_type: MediaType::Video,
            duration_s: 10.0,
            recorded_at: None,
            device: None,
            video: Some(VideoFacts {
                width,
                height,
                fps: "24000/1001".into(),
                frames: Some(240),
                variable_frame_rate: false,
                timecode: Some("01:00:00:00".into()),
            }),
            audio: vec![],
            ffprobe: serde_json::Value::Null,
        }
    }

    #[test]
    fn keeps_the_folders_so_cards_do_not_collide() {
        let to = |original| target(Path::new("/film/proxies"), Path::new(original));
        assert_eq!(
            to("/Volumes/FOOTAGE 1/A001/CLIP/C0001.MP4"),
            Path::new("/film/proxies/FOOTAGE 1/A001/CLIP/C0001_Proxy.mov")
        );
        assert_ne!(to("/media/A001/C0001.MP4"), to("/media/A002/C0001.MP4"));
    }

    #[test]
    fn makes_the_short_side_1080_and_never_enlarges() {
        let of = |w, h| size(clip(w, h).video.as_ref().unwrap());
        assert_eq!(of(4096, 2160), (2048, 1080));
        assert_eq!(of(2160, 3840), (1080, 1920));
        assert_eq!(of(1280, 720), (1280, 720));
        assert_eq!(of(4448, 3096), (1552, 1080));
    }

    #[test]
    fn a_proxy_must_match_frame_for_frame() {
        let original = clip(4096, 2160);
        assert_eq!(problem(&original, &clip(2048, 1080)), None);
        let mut short = clip(2048, 1080);
        short.video.as_mut().unwrap().frames = Some(239);
        assert!(problem(&original, &short).unwrap().contains("frame count"));
        let mut no_code = clip(2048, 1080);
        no_code.video.as_mut().unwrap().timecode = None;
        assert!(problem(&original, &no_code).unwrap().contains("timecode"));
    }
}
