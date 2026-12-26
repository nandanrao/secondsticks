//! Where the answers about a slate do not agree (plan §5.7).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::spoken::tidy;
use crate::utils::annotations::shapes::{SceneTake, SlateRead};
use crate::utils::annotations::Way;
use serde::Serialize;

/// One current reading of a slate. `way` is `None` for a person's answer.
#[derive(Debug, Clone)]
pub struct Reading {
    pub row: i64,
    pub way: Option<Way>,
    pub start_s: f64,
    pub end_s: f64,
    pub slate: SlateRead,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unsettled {
    pub at_s: [f64; 2],
    pub why: Vec<String>,
    pub rows: Vec<i64>,
}

/// What a file's readings are compared with.
pub struct Known<'a> {
    pub recorder: Option<&'a SceneTake>,
    /// Empty if the film has no list.
    pub scenes: &'a [String],
    pub fps: Option<f64>,
}

/// Every slate of one file that is not settled. One that a person gave an answer for is.
pub fn unsettled(mut readings: Vec<Reading>, known: &Known) -> Vec<Unsettled> {
    readings.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    let mut slates: Vec<Vec<Reading>> = Vec::new();
    for reading in readings {
        match slates.last_mut() {
            Some(slate) if slate.iter().any(|r| reading.start_s <= r.end_s) => slate.push(reading),
            _ => slates.push(vec![reading]),
        }
    }
    let is_open = |slate: &Vec<Reading>| slate.iter().all(|r| r.way.is_some());
    slates
        .iter()
        .filter(|s| is_open(s))
        .filter_map(|slate| {
            let why = reasons(slate, known);
            let start = slate
                .iter()
                .map(|r| r.start_s)
                .fold(f64::INFINITY, f64::min);
            let end = slate.iter().map(|r| r.end_s).fold(0.0, f64::max);
            (!why.is_empty()).then(|| Unsettled {
                at_s: [start, end],
                why,
                rows: slate.iter().map(|r| r.row).collect(),
            })
        })
        .collect()
}

fn reasons(slate: &[Reading], known: &Known) -> Vec<String> {
    let by = |way| {
        slate
            .iter()
            .rev()
            .find(|r| r.way == Some(way))
            .map(|r| &r.slate)
    };
    let (heard, seen) = (by(Way::Sound), by(Way::Picture));
    let mut why = Vec::new();
    if let (Some(heard), Some(seen)) = (heard, seen) {
        if differ(&scene(heard), &scene(seen)) || differ(&heard.take, &seen.take) {
            why.push(format!("heard {}, but saw {}", name(heard), name(seen)));
        }
        let apart = heard
            .closes_s
            .zip(seen.closes_s)
            .map(|(a, b)| (a - b).abs());
        if let Some((apart, fps)) = apart.zip(known.fps).filter(|(a, fps)| a * fps > 2.0) {
            let frames = apart * fps;
            why.push(format!(
                "the clap is heard {frames:.0} frames from where it is seen"
            ));
        }
    }
    let read: Vec<&SlateRead> = [seen, heard].into_iter().flatten().collect();
    let Some(best) = read.iter().find(|r| r.scene.is_some()) else {
        why.push("its scene could not be read".into());
        return why;
    };
    if let Some(label) = known.recorder {
        let labelled = label.scene.as_deref().and_then(tidy);
        if differ(&labelled, &scene(best)) || differ(&label.take, &best.take) {
            let take = label.take.map_or("?".into(), |t| t.to_string());
            let labelled = labelled.unwrap_or("?".into());
            why.push(format!(
                "the slate says {}, but the recorder says {labelled} take {take}",
                name(best)
            ));
        }
    }
    let listed = |scene: &String| known.scenes.iter().any(|s| tidy(s).as_ref() == Some(scene));
    if let Some(scene) = scene(best).filter(|s| !known.scenes.is_empty() && !listed(s)) {
        why.push(format!("scene {scene} is not in the list of scenes"));
    }
    why
}

fn scene(slate: &SlateRead) -> Option<String> {
    slate.scene.as_deref().and_then(tidy)
}

fn differ<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
    a.is_some() && b.is_some() && a != b
}

fn name(slate: &SlateRead) -> String {
    let take = slate.take.map_or("?".into(), |t| t.to_string());
    format!("{} take {take}", scene(slate).unwrap_or("?".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(way: Option<Way>, scene: Option<&str>, take: u32, closes_s: f64) -> Reading {
        Reading {
            row: 1,
            way,
            start_s: 2.0,
            end_s: 6.0,
            slate: SlateRead {
                scene: scene.map(str::to_string),
                take: Some(take),
                closes_s: Some(closes_s),
                ..Default::default()
            },
        }
    }

    fn why(readings: Vec<Reading>, known: &Known) -> Vec<String> {
        let all = unsettled(readings, known);
        all.into_iter().flat_map(|u| u.why).collect()
    }

    const NOTHING: Known = Known {
        recorder: None,
        scenes: &[],
        fps: Some(24.0),
    };

    #[test]
    fn agreement_is_settled() {
        let heard = reading(Some(Way::Sound), Some("69 a"), 1, 5.0);
        let seen = reading(Some(Way::Picture), Some("69A"), 1, 5.05);
        assert!(why(vec![heard, seen], &NOTHING).is_empty());
    }

    #[test]
    fn each_disagreement_is_named() {
        let heard = reading(Some(Way::Sound), Some("69A"), 1, 5.0);
        let seen = reading(Some(Way::Picture), Some("69A"), 4, 5.5);
        let label = SceneTake {
            scene: Some("70".into()),
            take: Some(4),
            tracks: vec![],
        };
        let scenes = ["12".to_string()];
        let known = Known {
            recorder: Some(&label),
            scenes: &scenes,
            fps: Some(24.0),
        };
        let why = why(vec![heard, seen], &known);
        assert_eq!(why.len(), 4, "{why:?}");
        assert!(why[0].contains("69A take 1") && why[0].contains("69A take 4"));
        assert!(why[1].contains("12 frames"));
    }

    #[test]
    fn a_slate_nobody_could_read_is_named_until_a_person_answers() {
        let unread = reading(Some(Way::Sound), None, 1, 5.0);
        assert_eq!(why(vec![unread.clone()], &NOTHING).len(), 1);
        let person = reading(None, Some("69A"), 1, 5.0);
        assert!(why(vec![unread, person], &NOTHING).is_empty());
    }
}
