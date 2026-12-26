//! The few facts everything else relies on, taken from ffprobe's output (plan §5.2).
//!
//! What ffprobe does not report stays empty. Nothing is guessed.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::{AudioFacts, MediaType, Probe, SceneTake, VideoFacts};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FactsError {
    #[error("no picture or sound in it")]
    NoStreams,
    #[error("no duration reported; the file may be damaged or unfinished")]
    NoDuration,
    #[error("ffprobe did not report the {0}")]
    Missing(&'static str),
}

pub fn probe(ffprobe: Value) -> Result<Probe, FactsError> {
    let streams = ffprobe["streams"].as_array().cloned().unwrap_or_default();
    let picture = streams.iter().find(|s| is_picture(s));
    let sound: Vec<&Value> = streams
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .collect();
    let main = picture
        .or(sound.first().copied())
        .ok_or(FactsError::NoStreams)?;

    let duration_s = number(&ffprobe["format"]["duration"])
        .or_else(|| number(&main["duration"]))
        .filter(|d| *d > 0.0)
        .ok_or(FactsError::NoDuration)?;
    let tags = &ffprobe["format"]["tags"];
    Ok(Probe {
        media_type: if picture.is_some() {
            MediaType::Video
        } else {
            MediaType::Audio
        },
        duration_s,
        recorded_at: recorded_at(tags),
        device: device(tags),
        video: picture.map(|p| video(p, &streams, tags)).transpose()?,
        audio: sound.into_iter().map(audio).collect::<Result<_, _>>()?,
        ffprobe,
    })
}

/// A real picture, not cover art in a sound file.
fn is_picture(stream: &Value) -> bool {
    stream["codec_type"] == "video"
        && stream["disposition"]["attached_pic"].as_i64().unwrap_or(0) == 0
}

fn video(picture: &Value, streams: &[Value], tags: &Value) -> Result<VideoFacts, FactsError> {
    let size = |field: &str| picture[field].as_u64().map(|n| n as u32);
    let fps = text(&picture["r_frame_rate"]).ok_or(FactsError::Missing("frame rate"))?;
    let timecode = std::iter::once(picture)
        .chain(streams)
        .find_map(|s| text(&s["tags"]["timecode"]))
        .or_else(|| text(&tags["timecode"]));
    Ok(VideoFacts {
        width: size("width").ok_or(FactsError::Missing("picture size"))?,
        height: size("height").ok_or(FactsError::Missing("picture size"))?,
        variable_frame_rate: varies(&fps, picture["avg_frame_rate"].as_str().unwrap_or_default()),
        fps,
        frames: picture["nb_frames"].as_str().and_then(|n| n.parse().ok()),
        timecode,
    })
}

fn audio(stream: &Value) -> Result<AudioFacts, FactsError> {
    Ok(AudioFacts {
        sample_rate: number(&stream["sample_rate"]).ok_or(FactsError::Missing("sample rate"))?
            as u32,
        channels: stream["channels"]
            .as_u64()
            .ok_or(FactsError::Missing("channels"))? as u32,
        codec: text(&stream["codec_name"]).ok_or(FactsError::Missing("sound format"))?,
    })
}

/// ffprobe's two rates differ by more than 0.1%.
fn varies(rate: &str, average: &str) -> bool {
    match (rational(rate), rational(average)) {
        (Some(a), Some(b)) => (a - b).abs() / a > 0.001,
        _ => false,
    }
}

pub fn rational(text: &str) -> Option<f64> {
    let (n, d) = text.split_once('/')?;
    let value = n.trim().parse::<f64>().ok()? / d.trim().parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

/// `2026-09-28T16:29:10`, the device's own clock. A WAV keeps date and time apart; an MP4 writes one
/// value marked as UTC, but cameras put their local time in it, so the mark is dropped.
fn recorded_at(tags: &Value) -> Option<String> {
    let time = text(&tags["creation_time"])?;
    let joined = match text(&tags["date"]) {
        Some(date) if !time.contains('T') => format!("{date}T{time}"),
        _ => time,
    };
    let parsed: jiff::civil::DateTime = joined
        .trim_end_matches('Z')
        .split('.')
        .next()?
        .parse()
        .ok()?;
    joined
        .contains('T')
        .then(|| parsed.strftime("%Y-%m-%dT%H:%M:%S").to_string())
}

fn device(tags: &Value) -> Option<String> {
    text(&tags["encoded_by"]).or_else(|| text(&tags["com.apple.quicktime.model"]))
}

/// The scene, take and track names a recorder wrote. Zoom starts each line with `z`, Sound Devices with `s`.
pub fn scene_take(ffprobe: &Value) -> Option<SceneTake> {
    let comment = ffprobe["format"]["tags"]["comment"].as_str()?;
    let mut found = SceneTake {
        scene: None,
        take: None,
        tracks: vec![],
    };
    for line in comment.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.strip_prefix(['z', 's']) {
            Some("SCENE") => found.scene = Some(value.to_string()),
            Some("TAKE") => found.take = value.parse().ok(),
            Some(key) if key.starts_with("TRK") => found.tracks.push(value.to_string()),
            _ => {}
        }
    }
    (found.scene.is_some() || found.take.is_some()).then_some(found)
}

fn text(value: &Value) -> Option<String> {
    let trimmed = value.as_str()?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn number(value: &Value) -> Option<f64> {
    value.as_str()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clip() -> Value {
        json!({
            "streams": [
                {"codec_type": "video", "width": 4096, "height": 2160, "r_frame_rate": "24/1",
                 "avg_frame_rate": "24/1", "nb_frames": "1812"},
                {"codec_type": "audio", "sample_rate": "48000", "channels": 2, "codec_name": "pcm_s16be"},
                {"codec_type": "data", "tags": {"timecode": "21:07:53:02"}}
            ],
            "format": {"duration": "75.500000", "tags": {"creation_time": "2026-09-28T20:38:00.000000Z"}}
        })
    }

    fn zoom() -> Value {
        json!({
            "streams": [{"codec_type": "audio", "sample_rate": "48000", "channels": 1, "codec_name": "pcm_f32le"}],
            "format": {"duration": "83.0", "tags": {
                "comment": "zTAKE=001\r\nzSCENE=69A\r\nzTAPE=\r\nzTRK3=Tr1\r\nzNOTE=\r\n",
                "encoded_by": "ZOOM F3", "date": "2026-09-28", "creation_time": "16:29:10"}}
        })
    }

    #[test]
    fn reads_a_camera_clip() {
        let probe = probe(clip()).unwrap();
        assert_eq!(probe.media_type, MediaType::Video);
        assert_eq!(probe.duration_s, 75.5);
        assert_eq!(probe.recorded_at.as_deref(), Some("2026-09-28T20:38:00"));
        assert_eq!(probe.device, None);
        let video = probe.video.unwrap();
        assert_eq!(
            (video.width, video.height, video.frames),
            (4096, 2160, Some(1812))
        );
        assert_eq!(video.timecode.as_deref(), Some("21:07:53:02"));
        assert!(!video.variable_frame_rate);
        assert_eq!(probe.audio[0].codec, "pcm_s16be");
    }

    #[test]
    fn reads_a_recorder_file() {
        let found = probe(zoom()).unwrap();
        assert_eq!(found.media_type, MediaType::Audio);
        assert_eq!(found.recorded_at.as_deref(), Some("2026-09-28T16:29:10"));
        assert_eq!(found.device.as_deref(), Some("ZOOM F3"));
        let expected = SceneTake {
            scene: Some("69A".into()),
            take: Some(1),
            tracks: vec!["Tr1".into()],
        };
        assert_eq!(scene_take(&zoom()), Some(expected));
    }

    #[test]
    fn reads_a_sound_devices_label() {
        let mut file = zoom();
        file["format"]["tags"]["comment"] = json!(
            "sSPEED=023.976-ND\r\nsTAKE=002\r\nsSCENE=100A\r\nsTRK3=BOOM\r\nsTRK4=LAV_LUPE\r\n"
        );
        let found = scene_take(&file).unwrap();
        assert_eq!(
            (found.scene.as_deref(), found.take),
            (Some("100A"), Some(2))
        );
        assert_eq!(found.tracks, ["BOOM", "LAV_LUPE"]);
    }

    #[test]
    fn what_is_not_reported_is_empty() {
        let mut lav = zoom();
        lav["format"]["tags"] = Value::Null;
        let found = probe(lav.clone()).unwrap();
        assert_eq!((found.recorded_at, found.device), (None, None));
        assert_eq!(scene_take(&lav), None);
    }

    #[test]
    fn a_time_without_a_date_is_not_a_recording_date() {
        let mut file = zoom();
        file["format"]["tags"]["date"] = Value::Null;
        assert_eq!(probe(file).unwrap().recorded_at, None);
    }

    #[test]
    fn flags_a_variable_frame_rate() {
        let mut file = clip();
        file["streams"][0]["avg_frame_rate"] = json!("2991/125");
        assert!(
            probe(file.clone())
                .unwrap()
                .video
                .unwrap()
                .variable_frame_rate
        );
        file["streams"][0]["avg_frame_rate"] = json!("24001/1000");
        assert!(!probe(file).unwrap().video.unwrap().variable_frame_rate);
    }

    #[test]
    fn cover_art_does_not_make_a_video() {
        let mut file = zoom();
        let art = json!({"codec_type": "video", "disposition": {"attached_pic": 1}});
        file["streams"].as_array_mut().unwrap().push(art);
        assert_eq!(probe(file).unwrap().media_type, MediaType::Audio);
    }

    #[test]
    fn refuses_a_file_with_nothing_usable() {
        assert_eq!(
            probe(json!({"streams": [], "format": {}})),
            Err(FactsError::NoStreams)
        );
        let mut file = clip();
        file["format"]["duration"] = Value::Null;
        assert_eq!(probe(file), Err(FactsError::NoDuration));
    }
}
