//! The frame where the sticks shut (plan §5.13, part 5). The model is not told about any clap in the sound.
//!
//! Two questions: roughly when, from four frames a second, then exactly, from every frame around that.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::group::Slate;
use crate::utils::models::question::{picture, question, text};
use crate::utils::models::table::Model;
use crate::utils::pictures::numbers::between;
use serde::Deserialize;
use serde_json::{json, Value};

const ROUGHLY_EVERY_S: f64 = 0.25;
const AROUND_S: f64 = 1.0;
/// The slate is searched for this long. Longer ones are cut at the start: it shuts near the end.
const LONGEST_S: f64 = 25.0;
/// More frames than this between open and shut means the rough answer cannot be trusted.
const MOST_BETWEEN: u64 = 30;

const ROUGH: &str = "\
These contact sheets show frames from one clip of a film shoot, in order. Under each frame is its number, in white. A \
slate (clapperboard) is shown. Its hinged sticks are held open and then clapped shut.

Find the clap: `open` is the last frame where the sticks are open before they shut, and `shut` is the next frame shown \
after it, where they are shut. If it is clapped more than once, use the last time. If the sticks never go from open to \
shut, or it cannot be seen, give null for both.";

const EXACT: &str = "\
These are consecutive frames from a film clip, each with its number before it. The hinged sticks of a slate \
(clapperboard) go from open to shut. Which is the first frame where they are fully shut, touching along their length? \
Give its number, or null if it cannot be seen.";

#[derive(Debug, Deserialize)]
struct Rough {
    open: Option<u64>,
    shut: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct Exact {
    shut: Option<u64>,
}

pub fn rough_frames(slate: &Slate, fps: f64, count: u64) -> Vec<u64> {
    let end = slate.end_s + AROUND_S;
    let start = (slate.start_s - AROUND_S).max(end - LONGEST_S);
    between(start, end, ROUGHLY_EVERY_S, fps, count)
}

pub fn ask_roughly(model: &Model, sheets: &[String]) -> Value {
    let or_null = json!({"type": ["integer", "null"]});
    let schema = json!({
        "type": "object",
        "properties": {"open": or_null, "shut": or_null},
        "required": ["open", "shut"],
    });
    let parts = std::iter::once(text(ROUGH)).chain(sheets.iter().map(|s| picture(s)));
    question(model, parts.collect(), schema)
}

/// Every frame from the last open one to the first shut one, or none if it could not be seen.
pub fn exact_frames(answer: Value, shown: &[u64]) -> Result<Vec<u64>, String> {
    let rough = Rough::deserialize(answer).map_err(|e| e.to_string())?;
    let (Some(open), Some(shut)) = (rough.open, rough.shut) else {
        return Ok(vec![]);
    };
    if let Some(n) = [open, shut].iter().find(|n| !shown.contains(n)) {
        return Err(format!("it named frame {n}, which it was not shown"));
    }
    let is_near = open < shut && shut - open <= MOST_BETWEEN;
    Ok(if is_near {
        (open..=shut).collect()
    } else {
        vec![]
    })
}

pub fn ask_exactly(model: &Model, frames: &[(u64, String)]) -> Value {
    let schema = json!({
        "type": "object",
        "properties": {"shut": {"type": ["integer", "null"]}},
        "required": ["shut"],
    });
    let frames = frames
        .iter()
        .flat_map(|(n, f)| [text(format!("Frame {n}:")), picture(f)]);
    question(
        model,
        std::iter::once(text(EXACT)).chain(frames).collect(),
        schema,
    )
}

pub fn exact(answer: Value, shown: &[u64]) -> Result<Option<u64>, String> {
    let exact = Exact::deserialize(answer).map_err(|e| e.to_string())?;
    match exact.shut {
        Some(n) if !shown.contains(&n) => {
            Err(format!("it named frame {n}, which it was not shown"))
        }
        shut => Ok(shut),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_closely_only_between_open_and_shut() {
        let shown = [0, 6, 12, 18, 120];
        let frames =
            |open: Option<u64>, shut| exact_frames(json!({"open": open, "shut": shut}), &shown);
        assert_eq!(frames(Some(6), Some(12)), Ok((6..=12).collect()));
        assert_eq!(frames(None, None), Ok(vec![]));
        assert_eq!(frames(Some(12), Some(6)), Ok(vec![]));
        assert_eq!(frames(Some(6), Some(120)), Ok(vec![]), "too far apart");
        assert!(frames(Some(6), Some(13)).is_err());
    }

    #[test]
    fn a_long_slate_is_cut_at_the_start() {
        let slate = Slate {
            start_s: 0.0,
            end_s: 99.0,
            finds: vec![],
        };
        let frames = rough_frames(&slate, 24.0, 10_000);
        assert_eq!((frames[0], frames[1]), (75 * 24, 75 * 24 + 6));
    }
}
