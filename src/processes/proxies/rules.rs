//! Recognising proxies that already exist (plan §5.4), and what stands in for an original (§6.4).

use crate::utils::annotations::{Probe, VideoFacts};

/// `A028C001` from `A028C001_Proxy.mov`, lowercase. `None` if the name is not a proxy's.
pub fn original_stem(filename: &str) -> Option<String> {
    let stem = stem(filename);
    stem.strip_suffix("_proxy").map(str::to_string)
}

/// The filename without its extension, lowercase.
pub fn stem(filename: &str) -> String {
    let name = filename.rsplit('/').next().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.to_lowercase()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    To(String),
    /// Why it was left alone.
    None(&'static str),
}

/// Find the one original with the right name whose picture matches frame for frame.
pub fn link(proxy: &Probe, same_name: &[(&str, &Probe)]) -> Link {
    let Some(picture) = &proxy.video else {
        return Link::None("it has no picture");
    };
    if same_name.is_empty() {
        return Link::None("no original with this name is known");
    }
    if picture.frames.is_none() {
        return Link::None("its frame count is not known");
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
        [one] => Link::To(one.to_string()),
        [] => Link::None("the original's frame count, frame rate or timecode is different"),
        _ => Link::None("several originals match"),
    }
}

fn same_frames(a: &VideoFacts, b: &VideoFacts) -> bool {
    a.frames == b.frames && a.fps == b.fps && a.timecode == b.timecode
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
    use crate::utils::annotations::MediaType;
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
            link(&proxy, &[("a", &same), ("b", &other)]),
            Link::To("a".into())
        );
        assert!(matches!(link(&proxy, &[("b", &other)]), Link::None(_)));
        assert!(matches!(
            link(&proxy, &[("a", &same), ("c", &same)]),
            Link::None(_)
        ));
        assert!(matches!(link(&proxy, &[]), Link::None(_)));
    }

    #[test]
    fn a_proxy_stands_in_only_when_asked_and_only_while_unlinked() {
        assert_eq!(role(false, true, false), Role::Proxy);
        assert_eq!(role(false, true, true), Role::StandIn);
        assert_eq!(role(true, true, true), Role::Proxy);
        assert_eq!(role(false, false, false), Role::Original);
    }
}
