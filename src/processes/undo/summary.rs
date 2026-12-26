//! Which later runs rest on an earlier one, and what a run was (plan §3.6, §5.12).

use crate::utils::annotations::is_correction_source;
use std::collections::BTreeMap;

/// Everything one run saved, counted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunSummary {
    pub run: String,
    pub files: usize,
    pub locations: usize,
    /// (kind, source) → rows
    pub annotations: BTreeMap<(String, String), usize>,
    pub annotated_files: usize,
    pub day_devices: usize,
}

impl RunSummary {
    /// The command that wrote it, worked out from what it left behind.
    pub fn command(&self) -> &str {
        let from_a_person = |(_, source): &(String, String)| is_correction_source(source);
        if self.files > 0 || self.locations > 0 {
            "scan"
        } else if self.day_devices > 0 {
            "days"
        } else if self.annotations.keys().any(from_a_person) {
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
        self.files + self.locations + self.day_devices + self.annotations.values().sum::<usize>()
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
