//! Turning the catalog's takes into the shape the export writes.

use super::model::{Clip, Manifest, Segment, Take, Unmatched};
use crate::processes::catalog::file::CatalogFile;
use crate::processes::sync::io::Pair;
use crate::processes::takes::io::{Everything, Filmed, TakeInDoubt};
use std::collections::BTreeMap;

/// How a take with no slate, or a slate no one could read, is shown.
const NO_SLATE: &str = "no slate";

pub fn manifest(everything: &Everything, root: &str, now: &str) -> Manifest {
    let mut manifest = Manifest {
        version: "3.0".into(),
        generated: now.into(),
        root: root.into(),
        devices: vec![],
        segments: vec![],
        clips: vec![],
        takes: vec![],
        unmatched: Unmatched::default(),
    };
    for filmed in &everything.filmed {
        for (i, take) in filmed.takes.iter().enumerate() {
            add(&mut manifest, filmed, i, take);
        }
    }
    for (sound, _) in &everything.alone {
        let end_s = sound.probe.as_ref().map_or(0.0, |p| p.duration_s);
        let segment = segment(&sound.id, sound, 0.0, end_s);
        manifest.unmatched.wild.push(segment.id.clone());
        manifest.segments.push(segment);
    }
    manifest
}

fn add(manifest: &mut Manifest, filmed: &Filmed, number: usize, in_doubt: &TakeInDoubt) {
    let TakeInDoubt { take, why } = in_doubt;
    let Some(probe) = &filmed.clip.probe else {
        return;
    };
    let Some(video) = &probe.video else { return };
    let id = format!("{}-{}", &filmed.clip.id[..12], number + 1);
    let filename = name_of(&filmed.clip);
    let label = take.decided.as_ref().map(|d| &d.label);
    let is_only_one = filmed.takes.len() == 1;

    let mut evidence: Vec<String> = why.clone();
    let mut offsets = BTreeMap::new();
    let mut segments = Vec::new();
    let mut is_placed = true;
    for (sound, pair) in &filmed.sounds {
        let Some((offset_s, is_exact)) = place(pair) else {
            continue;
        };
        let sound_s = sound.probe.as_ref().map_or(0.0, |p| p.duration_s);
        // Where the take starts and ends in the sound file. One take alone keeps all of its sound.
        let (from, to) = match is_only_one {
            true => (0.0, sound_s),
            false => (
                (take.start_s - offset_s).max(0.0),
                (take.end_s - offset_s).min(sound_s),
            ),
        };
        if to - from <= 0.0 {
            continue;
        }
        if !is_exact {
            is_placed = false;
            evidence.push(format!("{} is only placed by the clock", name_of(sound)));
        }
        let segment = segment(&format!("{id}:{}", &sound.id[..12]), sound, from, to);
        offsets.insert(segment.id.clone(), offset_s + from - take.start_s);
        segments.push(segment.id.clone());
        manifest.segments.push(segment);
    }
    manifest.clips.push(Clip {
        id: id.clone(),
        filename: filename.clone(),
        path: filmed.clip.path().into(),
        start: take.start_s,
        duration: take.end_s - take.start_s,
        file_duration: probe.duration_s,
        fps: video.fps.clone(),
        width: video.width,
        height: video.height,
        scene: label.map(|l| l.scene.clone()),
        take: label.and_then(|l| l.take),
        clap: None,
        confidence: take.decided.as_ref().map_or(0.0, |d| d.confidence),
    });
    let number = label.and_then(|l| l.take);
    manifest.takes.push(Take {
        id: id.clone(),
        name: match (label, number) {
            (Some(_), Some(_)) => None,
            (Some(label), None) => Some(format!("{} take unknown, {filename}", label.scene)),
            (None, _) => Some(format!("{NO_SLATE}, {filename}")),
        },
        scene: label.map_or(String::new(), |l| l.scene.clone()),
        take: number.unwrap_or(0),
        camera: vec![id],
        sync_method: match (segments.is_empty(), is_placed) {
            (true, _) => "none",
            (_, true) => "exact",
            (_, false) => "clock only",
        }
        .into(),
        segments,
        offsets,
        evidence,
        confidence: take.decided.as_ref().map_or(0.0, |d| d.confidence),
        needs_review: !why.is_empty() || label.is_none() || number.is_none() || !is_placed,
    });
}

/// How far into the clip a sound file starts, and whether that is exact.
fn place(pair: &Pair) -> Option<(f64, bool)> {
    let about = || pair.value["about_s"].as_f64().map(|o| (o, false));
    pair.offset_s.map(|o| (o, true)).or_else(about)
}

fn segment(id: &str, sound: &CatalogFile, from: f64, to: f64) -> Segment {
    let probe = sound.probe.as_ref();
    let audio = probe.and_then(|p| p.audio.first());
    let sample_rate = audio.map_or(48_000, |a| a.sample_rate);
    let samples = |s: f64| (s * f64::from(sample_rate)).round() as u64;
    Segment {
        id: id.into(),
        file: name_of(sound),
        path: sound.path().into(),
        device: sound
            .places
            .first()
            .map_or(String::new(), |p| p.device.clone()),
        start_sample: samples(from),
        end_sample: samples(to),
        file_samples: samples(probe.map_or(to, |p| p.duration_s)),
        sample_rate,
        channels: audio.map_or(1, |a| a.channels as u16),
        scene: None,
        take: None,
        clap: None,
        confidence: 1.0,
    }
}

fn name_of(file: &CatalogFile) -> String {
    let path = file.path();
    path.rsplit('/').next().unwrap_or(path).to_string()
}
