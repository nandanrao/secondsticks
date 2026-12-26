//! Which file is a proxy of which, and what each file counts as.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::locations::{Location, LocationEvent};
use crate::utils::annotations::shapes::{Probe, VideoFacts};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// `A028C001` from `A028C001_Proxy.mov`, lowercase. `None` if the name is not a proxy's.
pub fn original_stem(filename: &str) -> Option<String> {
    let stem = stem(filename);
    stem.strip_suffix("_proxy").map(str::to_string)
}

/// The filename without its extension, lowercase.
fn stem(filename: &str) -> String {
    let name = filename.rsplit('/').next().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.to_lowercase()
}

#[derive(Debug, Clone, PartialEq)]
enum Original {
    Found(String),
    /// Why it was left alone.
    NotFound(&'static str),
}

/// Find the one original with the right name whose picture matches frame for frame.
fn find_original(proxy: &Probe, same_name: &[(&str, &Probe)]) -> Original {
    let Some(picture) = &proxy.video else {
        return Original::NotFound("it has no picture");
    };
    if same_name.is_empty() {
        return Original::NotFound("no original with this name is known");
    }
    if picture.frames.is_none() {
        return Original::NotFound("its frame count is not known");
    }
    let matching: Vec<&str> = same_name
        .iter()
        .filter(|(_, original)| {
            original
                .video
                .as_ref()
                .is_some_and(|o| same_frames(o, picture))
        })
        .map(|(id, _)| *id)
        .collect();
    match matching.as_slice() {
        [one] => Original::Found(one.to_string()),
        [] => Original::NotFound("the original's frame count, frame rate or timecode is different"),
        _ => Original::NotFound("several originals match"),
    }
}

fn same_frames(a: &VideoFacts, b: &VideoFacts) -> bool {
    a.frames == b.frames && a.fps == b.fps && a.timecode == b.timecode
}

/// Which proxies to link, and which to leave alone.
#[derive(Debug, Default)]
pub struct Matches {
    /// (proxy, original)
    pub new: Vec<(String, String)>,
    /// (path, reason)
    pub left_alone: Vec<(String, &'static str)>,
}

/// Match every `_Proxy` file that has no link yet with the originals known, wherever either is.
pub fn match_proxies(
    current: &[Location],
    history: &[LocationEvent],
    linked: &BTreeMap<String, String>,
    probes: &BTreeMap<String, Probe>,
) -> Matches {
    let originals = originals_by_name(history, linked);
    let mut matches = Matches::default();
    let mut seen = HashSet::new();
    for place in current {
        let Some(stem) = original_stem(&place.path) else {
            continue;
        };
        if linked.contains_key(&place.file_id) || !seen.insert(&place.file_id) {
            continue;
        }
        let Some(proxy) = probes.get(&place.file_id) else {
            continue;
        };
        let candidates: Vec<(&str, &Probe)> = originals
            .get(&stem)
            .into_iter()
            .flatten()
            .filter_map(|id| Some((*id, probes.get(*id)?)))
            .filter(|(_, probe)| probe.video.is_some())
            .collect();
        match find_original(proxy, &candidates) {
            Original::Found(original) => matches.new.push((place.file_id.clone(), original)),
            Original::NotFound(why) => matches.left_alone.push((place.path.clone(), why)),
        }
    }
    matches
}

/// Every file that is not a proxy, by each name it has ever had.
fn originals_by_name<'a>(
    history: &'a [LocationEvent],
    linked: &BTreeMap<String, String>,
) -> BTreeMap<String, BTreeSet<&'a str>> {
    let mut originals: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for event in history.iter().filter(|e| !linked.contains_key(&e.file_id)) {
        if original_stem(&event.path).is_none() {
            let files = originals.entry(stem(&event.path)).or_default();
            files.insert(&event.file_id);
        }
    }
    originals
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Original,
    /// A proxy whose original is known, or one that must not be used in its place.
    Proxy,
    /// A proxy used because its original is not known. Its recorded date is when the proxy was made.
    StandIn,
}

pub fn role(is_linked: bool, has_proxy_name: bool, proxies_as_originals: bool) -> Role {
    match (is_linked, has_proxy_name, proxies_as_originals) {
        (true, _, _) | (false, true, false) => Role::Proxy,
        (false, true, true) => Role::StandIn,
        (false, false, _) => Role::Original,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::annotations::shapes::MediaType;
    use serde_json::Value;

    fn clip(frames: u64, timecode: &str) -> Probe {
        Probe {
            media_type: MediaType::Video,
            duration_s: 1.0,
            recorded_at: None,
            device: None,
            video: Some(VideoFacts {
                width: 1,
                height: 1,
                fps: "24/1".into(),
                frames: Some(frames),
                variable_frame_rate: false,
                timecode: Some(timecode.into()),
            }),
            audio: vec![],
            ffprobe: Value::Null,
        }
    }

    #[test]
    fn knows_a_proxys_name() {
        assert_eq!(
            original_stem("/x/A028C001_260928JN_Proxy.mov").unwrap(),
            "a028c001_260928jn"
        );
        assert_eq!(original_stem("A028C001.MP4"), None);
    }

    #[test]
    fn links_only_an_exact_match() {
        let (proxy, same, other) = (
            clip(10, "01:00:00:00"),
            clip(10, "01:00:00:00"),
            clip(11, "01:00:00:00"),
        );
        assert_eq!(
            find_original(&proxy, &[("a", &same), ("b", &other)]),
            Original::Found("a".into())
        );
        assert!(matches!(
            find_original(&proxy, &[("b", &other)]),
            Original::NotFound(_)
        ));
        assert!(matches!(
            find_original(&proxy, &[("a", &same), ("c", &same)]),
            Original::NotFound(_)
        ));
        assert!(matches!(find_original(&proxy, &[]), Original::NotFound(_)));
    }

    #[test]
    fn an_original_is_found_by_a_name_it_once_had() {
        let place = |file: &str, path: &str| Location {
            file_id: file.into(),
            path: path.into(),
        };
        let event = |file: &str, path: &str| LocationEvent {
            file_id: file.into(),
            path: path.into(),
            missing: false,
            recorded_at: String::new(),
        };
        let current = [
            place("o", "/renamed.mp4"),
            place("p", "/A1_Proxy.mov"),
            place("q", "/B1_Proxy.mov"),
        ];
        let history = [
            event("o", "/A1.mp4"),
            event("o", "/renamed.mp4"),
            event("p", "/A1_Proxy.mov"),
            event("q", "/B1_Proxy.mov"),
        ];
        let probes = ["o", "p", "q"]
            .map(|id| (id.to_string(), clip(10, "01:00:00:00")))
            .into();
        let found = match_proxies(&current, &history, &BTreeMap::new(), &probes);
        assert_eq!(found.new, [("p".to_string(), "o".to_string())]);
        assert_eq!(found.left_alone.len(), 1);

        let linked = found.new.into_iter().collect();
        assert!(match_proxies(&current, &history, &linked, &probes)
            .new
            .is_empty());
    }

    #[test]
    fn a_proxy_stands_in_only_when_asked_and_only_while_unlinked() {
        assert_eq!(role(false, true, false), Role::Proxy);
        assert_eq!(role(false, true, true), Role::StandIn);
        assert_eq!(role(true, true, true), Role::Proxy);
        assert_eq!(role(false, false, false), Role::Original);
    }
}
