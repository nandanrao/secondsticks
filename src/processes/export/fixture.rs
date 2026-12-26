//! Format test harness — a stand-in for Stages 1–5.
//!
//! Probes real media for real durations, frame rates, and channel counts, then
//! invents plausible scene/take labels and sync offsets. The labels are fiction;
//! the *shape* is what we are testing. Deliberately deterministic: no clock, no
//! randomness, so re-running produces a byte-identical manifest.
//!
//! It reserves edge cases from whatever folder it is given, so any real footage
//! exercises the paths that break importers: a two-camera take, a take whose
//! audio needs a negative-offset source trim, one audio file segmented across
//! several takes, an MOS clip, a wild track, and a low-confidence take bound for
//! the `_REVIEW` bin.

use crate::processes::export::model::{Clap, Clip, Device, Manifest, Segment, Take, Unmatched};
use crate::processes::export::probe::{Kind, Probe};
use std::collections::BTreeMap;

pub fn build(
    root: &str,
    probes: &[Probe],
    scene_list: &[String],
    generated_epoch: i64,
) -> Manifest {
    let all_cams: Vec<&Probe> = probes.iter().filter(|p| p.kind == Kind::Camera).collect();
    let all_auds: Vec<&Probe> = probes.iter().filter(|p| p.kind == Kind::Audio).collect();

    // Reserve one clip as MOS and one audio file as a wild track when there is
    // enough material to spare them.
    let (cams, mos): (&[&Probe], &[&Probe]) = if all_cams.len() >= 3 {
        all_cams.split_at(all_cams.len() - 1)
    } else {
        (&all_cams, &[])
    };
    let (auds, wild): (&[&Probe], &[&Probe]) = if all_auds.len() >= 3 {
        all_auds.split_at(all_auds.len() - 1)
    } else {
        (&all_auds, &[])
    };

    // Camera groups — every 4th take is a two-camera setup when material allows.
    // Offset from the low-confidence index below so a small folder still gets a
    // multicam take and a _REVIEW take as two distinct sequences.
    let mut groups: Vec<Vec<&Probe>> = Vec::new();
    let mut i = 0;
    while i < cams.len() {
        if groups.len() % 4 == 2 && i + 1 < cams.len() {
            groups.push(vec![cams[i], cams[i + 1]]);
            i += 2;
        } else {
            groups.push(vec![cams[i]]);
            i += 1;
        }
    }

    let scenes = extend_scenes(scene_list, groups.len().div_ceil(3).max(1));

    // Which audio files serve which take. Some takes get two mics (boom + lav).
    let mut assignment: Vec<Vec<usize>> = Vec::new();
    for t in 0..groups.len() {
        let mut v = Vec::new();
        if !auds.is_empty() {
            v.push(t % auds.len());
            if t % 3 == 0 && auds.len() >= 2 {
                v.push((t + 1) % auds.len());
            }
        }
        assignment.push(v);
    }

    // A file used by k takes is carved into k consecutive segments — the
    // continuous-roll case from plan §8.
    let mut uses = vec![0usize; auds.len()];
    for v in &assignment {
        for &ai in v {
            uses[ai] += 1;
        }
    }
    let mut consumed = vec![0usize; auds.len()];

    let mut segments: Vec<Segment> = Vec::new();
    let mut clips: Vec<Clip> = Vec::new();
    let mut takes: Vec<Take> = Vec::new();
    let mut seg_n = 1usize;

    for (t, group) in groups.iter().enumerate() {
        let scene = scenes[(t / 3).min(scenes.len() - 1)].clone();
        let take_num = (t % 3 + 1) as u32;
        let conf = take_confidence(t, groups.len());
        let cam_dur = group.first().map(|p| p.duration).unwrap_or(0.0);

        // Camera clap position, clamped into the front of the clip.
        let clap_cam = (3.0 + (t % 5) as f64 * 0.5 + OFFSET_BIAS[t % OFFSET_BIAS.len()])
            .clamp(0.25, (cam_dur * 0.4).max(0.25));

        let mut seg_ids = Vec::new();
        let mut offsets: BTreeMap<String, f64> = BTreeMap::new();

        for (j, &ai) in assignment[t].iter().enumerate() {
            let p = auds[ai];
            let k = consumed[ai];
            consumed[ai] += 1;
            let count = uses[ai].max(1);

            let sr = p.sample_rate.max(1) as f64;
            let start_s = p.duration * k as f64 / count as f64;
            let end_s = p.duration * (k + 1) as f64 / count as f64;
            let seg_dur = (end_s - start_s).max(0.0);

            // Clap position within the segment; the difference from the camera
            // clap is the offset, so the manifest stays internally coherent.
            let clap_local = (2.0 + ((t + j) % 5) as f64 * 0.7).min((seg_dur * 0.4).max(0.0));
            let offset = clap_cam - clap_local;

            let id = format!("seg-{seg_n:04}");
            seg_n += 1;
            segments.push(Segment {
                id: id.clone(),
                file: p.filename.clone(),
                path: p.path.to_string_lossy().into_owned(),
                device: device_id(&p.filename),
                start_sample: (start_s * sr) as u64,
                end_sample: (end_s * sr) as u64,
                file_samples: (p.duration * sr) as u64,
                sample_rate: p.sample_rate.max(1),
                channels: p.channels.max(1),
                scene: Some(scene.clone()),
                take: Some(take_num),
                clap: Some(Clap {
                    sample: ((start_s + clap_local) * sr) as u64,
                    seconds: start_s + clap_local,
                    confidence: (conf - 0.03).max(0.0),
                }),
                confidence: conf,
            });
            offsets.insert(id.clone(), round4(offset));
            seg_ids.push(id);
        }

        for p in group {
            clips.push(Clip {
                id: p.filename.clone(),
                filename: p.filename.clone(),
                path: p.path.to_string_lossy().into_owned(),
                start: 0.0,
                duration: p.duration,
                file_duration: p.duration,
                fps: p.fps.clone(),
                width: p.width,
                height: p.height,
                scene: Some(scene.clone()),
                take: Some(take_num),
                clap: Some(Clap {
                    sample: (clap_cam * 48_000.0) as u64,
                    seconds: round4(clap_cam),
                    confidence: conf,
                }),
                confidence: conf,
            });
        }

        let mut evidence = vec!["asr:scratch".to_string()];
        if !seg_ids.is_empty() {
            evidence.push("asr:recorder".into());
        }
        if seg_ids.len() > 1 {
            evidence.push("ordering".into());
        }

        takes.push(Take {
            id: format!("{scene}-{take_num}"),
            name: None,
            needs_review: false,
            scene,
            take: take_num,
            camera: group.iter().map(|p| p.filename.clone()).collect(),
            segments: seg_ids,
            offsets,
            sync_method: if conf < 0.7 { "envelope" } else { "clap" }.into(),
            evidence,
            confidence: conf,
        });
    }

    // MOS: a camera clip with no audio at all.
    let last_scene = scenes.last().cloned().unwrap_or_else(|| "1".into());
    for p in mos {
        clips.push(Clip {
            id: p.filename.clone(),
            filename: p.filename.clone(),
            path: p.path.to_string_lossy().into_owned(),
            start: 0.0,
            duration: p.duration,
            file_duration: p.duration,
            fps: p.fps.clone(),
            width: p.width,
            height: p.height,
            scene: Some(last_scene.clone()),
            take: Some(9),
            clap: None,
            confidence: 0.80,
        });
        takes.push(Take {
            id: format!("{last_scene}-9"),
            name: None,
            needs_review: false,
            scene: last_scene.clone(),
            take: 9,
            camera: vec![p.filename.clone()],
            segments: vec![],
            offsets: BTreeMap::new(),
            sync_method: "none".into(),
            evidence: vec!["mos".into()],
            confidence: 0.80,
        });
    }

    // Wild track: audio with no camera counterpart.
    let mut wild_ids = Vec::new();
    for p in wild {
        let id = format!("seg-{seg_n:04}");
        seg_n += 1;
        segments.push(Segment {
            id: id.clone(),
            file: p.filename.clone(),
            path: p.path.to_string_lossy().into_owned(),
            device: device_id(&p.filename),
            start_sample: 0,
            end_sample: (p.duration * p.sample_rate.max(1) as f64) as u64,
            file_samples: (p.duration * p.sample_rate.max(1) as f64) as u64,
            sample_rate: p.sample_rate.max(1),
            channels: p.channels.max(1),
            scene: None,
            take: None,
            clap: None,
            confidence: 0.0,
        });
        wild_ids.push(id);
    }

    let mut devices: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in &segments {
        let e = devices.entry(s.device.clone()).or_default();
        if !e.contains(&s.file) {
            e.push(s.file.clone());
        }
    }

    Manifest {
        version: "2.0".into(),
        generated: iso8601(generated_epoch),
        root: root.to_string(),
        devices: devices
            .into_iter()
            .map(|(id, files)| Device {
                id,
                originator: None,
                files,
                monotonic: true,
            })
            .collect(),
        segments,
        clips,
        takes,
        unmatched: Unmatched {
            wild: wild_ids,
            mos: mos.iter().map(|p| p.filename.clone()).collect(),
            unidentified: vec![],
        },
    }
}

/// Cycled so a fixture built from any folder contains both recorder-first
/// (positive) and camera-first (negative) offsets.
const OFFSET_BIAS: &[f64] = &[2.14, -1.98, 0.42, 4.01, -2.50, 1.27, 3.89];

/// The last take is always low-confidence, so the `_REVIEW` bin is exercised by
/// any folder big enough to spare a take rather than only by large ones.
fn take_confidence(t: usize, total: usize) -> f64 {
    if total >= 3 && t == total - 1 {
        0.42
    } else if t % 7 == 6 {
        0.62 // a second, milder review cause once there is enough material
    } else {
        0.96
    }
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn device_id(filename: &str) -> String {
    let stem = filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename);
    let prefix: String = stem.chars().take_while(|c| c.is_alphabetic()).collect();
    if prefix.is_empty() {
        "recorder-1".into()
    } else {
        format!("{}-1", prefix.to_lowercase())
    }
}

fn extend_scenes(list: &[String], needed: usize) -> Vec<String> {
    let mut out: Vec<String> = list.to_vec();
    let mut next = out
        .iter()
        .filter_map(|s| {
            s.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or(0)
        + 1;
    while out.len() < needed {
        out.push(next.to_string());
        next += 1;
    }
    out.truncate(needed.max(1));
    out
}

/// Format a Unix timestamp as ISO 8601. Derived from the newest source file's
/// mtime rather than the wall clock so re-runs stay byte-identical.
pub fn iso8601(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's days-to-civil algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(name: &str, kind: Kind, dur: f64) -> Probe {
        Probe {
            path: std::path::PathBuf::from(format!("/r/{name}")),
            filename: name.into(),
            kind,
            duration: dur,
            width: 1920,
            height: 1080,
            fps: "24000/1001".into(),
            avg_fps: "24000/1001".into(),
            sample_rate: 48_000,
            channels: 2,
        }
    }

    fn sample_folder() -> Vec<Probe> {
        vec![
            fake("A001C0021.mov", Kind::Camera, 32.0),
            fake("A001C0022.mov", Kind::Camera, 41.0),
            fake("A001C0023.mov", Kind::Camera, 27.0),
            fake("A001C0024.mov", Kind::Camera, 55.0),
            fake("B002C0011.mov", Kind::Camera, 38.0),
            fake("B002C0012.mov", Kind::Camera, 29.0),
            fake("RODE_0087.wav", Kind::Audio, 140.0),
            fake("RODE_0088.wav", Kind::Audio, 60.0),
            fake("ZOOM0041.wav", Kind::Audio, 120.0),
            fake("ZOOM0042.wav", Kind::Audio, 95.0),
        ]
    }

    fn built() -> Manifest {
        let scenes: Vec<String> = ["1", "2A", "2B"].iter().map(|s| s.to_string()).collect();
        build("/r", &sample_folder(), &scenes, 1_752_451_200)
    }

    /// The manifest is the source of truth and re-runs must not churn it.
    #[test]
    fn build_is_deterministic() {
        let a = serde_json::to_string(&built()).unwrap();
        let b = serde_json::to_string(&built()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn reserves_a_multicam_take() {
        assert!(
            built().takes.iter().any(|t| t.camera.len() == 2),
            "no two-camera take was produced"
        );
    }

    #[test]
    fn reserves_a_review_take_distinct_from_the_multicam_one() {
        let m = built();
        let review: Vec<_> = m.takes.iter().filter(|t| t.confidence < 0.7).collect();
        assert_eq!(review.len(), 1, "expected exactly one low-confidence take");
        assert_eq!(
            review[0].camera.len(),
            1,
            "review take should not be multicam"
        );
    }

    #[test]
    fn produces_both_offset_signs() {
        let m = built();
        let offs: Vec<f64> = m
            .takes
            .iter()
            .flat_map(|t| t.offsets.values().copied())
            .collect();
        assert!(
            offs.iter().any(|&o| o > 0.0),
            "no positive offset: {offs:?}"
        );
        assert!(
            offs.iter().any(|&o| o < 0.0),
            "no negative offset: {offs:?}"
        );
    }

    #[test]
    fn reserves_mos_and_wild() {
        let m = built();
        assert_eq!(m.unmatched.mos.len(), 1);
        assert_eq!(m.unmatched.wild.len(), 1);
    }

    /// One audio file spanning several takes is the continuous-roll case (§8);
    /// its segments must tile without overlapping.
    #[test]
    fn segments_of_a_shared_file_tile_without_overlap() {
        let m = built();
        let mut by_file: BTreeMap<&str, Vec<&Segment>> = BTreeMap::new();
        for s in &m.segments {
            by_file.entry(&s.file).or_default().push(s);
        }
        let shared = by_file
            .values()
            .find(|v| v.len() > 1)
            .expect("no carved file");
        for w in shared.windows(2) {
            assert_eq!(
                w[0].end_sample, w[1].start_sample,
                "segments must tile: {:?} then {:?}",
                w[0].id, w[1].id
            );
        }
    }

    #[test]
    fn tiny_folder_does_not_panic() {
        let probes = vec![
            fake("A001.mov", Kind::Camera, 10.0),
            fake("Z1.wav", Kind::Audio, 20.0),
        ];
        let m = build("/r", &probes, &[], 0);
        assert_eq!(m.takes.len(), 1);
        assert!(m.unmatched.mos.is_empty());
    }

    #[test]
    fn empty_folder_does_not_panic() {
        let m = build("/r", &[], &[], 0);
        assert!(m.takes.is_empty());
        assert!(m.clips.is_empty());
    }

    #[test]
    fn iso8601_matches_known_epochs() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(1_752_451_200), "2025-07-14T00:00:00Z");
    }

    #[test]
    fn scene_list_extends_without_colliding() {
        let list = vec!["1".to_string(), "2A".to_string()];
        assert_eq!(extend_scenes(&list, 4), vec!["1", "2A", "3", "4"]);
    }

    #[test]
    fn scene_list_truncates_when_longer_than_needed() {
        let list = vec!["1".to_string(), "2A".to_string(), "3".to_string()];
        assert_eq!(extend_scenes(&list, 2), vec!["1", "2A"]);
    }

    #[test]
    fn device_id_from_filename_prefix() {
        assert_eq!(device_id("ZOOM0041_Tr1.wav"), "zoom-1");
        assert_eq!(device_id("240714_001.WAV"), "recorder-1");
    }
}
