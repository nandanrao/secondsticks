//! What a run was, for the list a person picks from (plan §5.12).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::database::runs::RunSummary;
use std::collections::BTreeMap;

impl RunSummary {
    /// The command that wrote it, worked out from what it left behind.
    pub fn command(&self) -> &str {
        let is_annotate =
            |(_, source): &(String, String)| matches!(source.as_str(), "human" | "agent");
        let is_proxy = |(kind, source): &(String, String)| kind == "proxy_of" && source == "proxy";
        if self.annotations.keys().any(is_proxy) {
            "proxy"
        } else if self.files > 0 || self.locations > 0 {
            "scan"
        } else if self.day_devices > 0 {
            "days"
        } else if self.pairs_said {
            "pair"
        } else if self.pairs > 0 {
            "sync"
        } else if self.annotations.keys().any(is_annotate) {
            "annotate"
        } else {
            match self
                .annotations
                .keys()
                .next()
                .map(|(kind, _)| kind.as_str())
            {
                Some("probe" | "scene_take" | "proxy_of") | None => "scan",
                Some(kind) => kind,
            }
        }
    }

    pub fn rows(&self) -> usize {
        let annotations: usize = self.annotations.values().sum();
        self.files + self.locations + self.day_devices + self.pairs + annotations
    }

    pub fn contents(&self) -> String {
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for ((kind, _), count) in &self.annotations {
            *kinds.entry(kind).or_default() += count;
        }
        let mut parts = Vec::new();
        for (count, one, many) in [
            (self.files, "file", "files"),
            (self.locations, "location", "locations"),
            (self.day_devices, "day device", "day devices"),
            (self.pairs, "pair", "pairs"),
        ] {
            if count > 0 {
                parts.push(format!("{count} {}", if count == 1 { one } else { many }));
            }
        }
        parts.extend(kinds.iter().map(|(kind, count)| format!("{count} {kind}")));
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(files: usize, locations: usize, annotations: &[(&str, &str, usize)]) -> RunSummary {
        RunSummary {
            files,
            locations,
            annotations: annotations
                .iter()
                .map(|(k, s, n)| ((k.to_string(), s.to_string()), *n))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn names_the_command_behind_a_run() {
        assert_eq!(run(2, 2, &[("probe", "ffprobe 9.1", 2)]).command(), "scan");
        assert_eq!(run(0, 1, &[]).command(), "scan");
        assert_eq!(run(0, 0, &[("probe", "ffprobe 9.1", 1)]).command(), "scan");
        assert_eq!(
            run(0, 0, &[("slate_read", "human", 1)]).command(),
            "annotate"
        );
        assert_eq!(
            run(0, 0, &[("slate_read", "sound:m", 4)]).command(),
            "slate_read"
        );
    }

    #[test]
    fn lists_what_a_run_saved() {
        let r = run(
            27,
            1,
            &[("probe", "ffprobe 9.1", 27), ("scene_take", "recorder", 8)],
        );
        assert_eq!(r.contents(), "27 files, 1 location, 27 probe, 8 scene_take");
    }
}
