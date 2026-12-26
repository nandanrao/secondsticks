//! Finding the takes in one clip. Usually there is one, but a camera can be left running over several.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::label::{decide, same_scene, Decided, Label, Vote, Voter};

/// Answers this close together are about one slate.
const APART_S: f64 = 6.0;
/// Closing times this close together agree.
const CLOSE_S: f64 = 0.1;

/// One answer about one slate, at a time in the clip. It can lie outside, if the camera started late.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub at_s: f64,
    pub voter: Voter,
    pub label: Option<Label>,
    pub closes_s: Option<f64>,
    pub model_says: Option<f64>,
}

impl Answer {
    pub fn vote(self) -> Option<Vote> {
        Some(Vote {
            voter: self.voter,
            label: self.label?,
            model_says: self.model_says,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    /// The part of the clip it covers.
    pub start_s: f64,
    pub end_s: f64,
    /// When its slate closes.
    pub closes_s: Option<f64>,
    pub decided: Option<Decided>,
    pub votes: Vec<Vote>,
}

/// `whole` holds what is said about the clip as a whole: the recorder's label, or a person's word.
pub fn takes(clip_s: f64, mut answers: Vec<Answer>, whole: &[Vote]) -> Vec<Take> {
    answers.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    let mut slates: Vec<Vec<Answer>> = Vec::new();
    for answer in answers {
        match slates.last_mut() {
            Some(slate) if answer.at_s - slate[slate.len() - 1].at_s <= APART_S => {
                slate.push(answer);
            }
            _ => slates.push(vec![answer]),
        }
    }
    // A slate no one could read says nothing about where a take starts, unless it is the only one.
    let is_read = |slate: &Vec<Answer>| slate.iter().any(|a| a.label.is_some());
    if slates.iter().any(is_read) {
        slates.retain(is_read);
    }

    let mut found: Vec<Take> = Vec::new();
    let only_one = slates.len() <= 1;
    for slate in &slates {
        let mut votes: Vec<Vote> = slate.iter().cloned().filter_map(Answer::vote).collect();
        // The recorder's label is about one take, so among several it counts only for the one it names.
        let same = |a: &Label, b: &Label| same_scene(&a.scene, &b.scene) && a.take == b.take;
        let counts = |w: &&Vote| {
            only_one || w.voter == Voter::Said || votes.iter().any(|v| same(&v.label, &w.label))
        };
        let whole: Vec<Vote> = whole.iter().filter(counts).cloned().collect();
        votes.extend(whole);
        let decided = decide(&votes);
        let label = |d: &Option<Decided>| d.as_ref().map(|d| d.label.clone());
        // The same slate shown twice, or held for a long time, is one take.
        if let Some(last) = found.last_mut() {
            let repeats = match (label(&last.decided), label(&decided)) {
                (Some(a), Some(b)) => same(&a, &b),
                _ => false,
            };
            if repeats {
                last.votes.extend(votes);
                last.decided = decide(&last.votes);
                last.closes_s = closes(slate).or(last.closes_s);
                continue;
            }
        }
        let start_s = slate[0].at_s.clamp(0.0, clip_s);
        if let Some(last) = found.last_mut() {
            last.end_s = start_s;
        }
        found.push(Take {
            start_s: if found.is_empty() { 0.0 } else { start_s },
            end_s: clip_s,
            closes_s: closes(slate),
            decided,
            votes,
        });
    }
    if found.is_empty() {
        found.push(Take {
            start_s: 0.0,
            end_s: clip_s,
            closes_s: None,
            decided: decide(whole),
            votes: whole.to_vec(),
        });
    }
    found
}

/// The time most answers agree on. If none agree, what a person said, then a clap that was heard, since a clap is
/// exact and the picture is only good to a few frames.
fn closes(slate: &[Answer]) -> Option<f64> {
    let times: Vec<(f64, Voter)> = slate
        .iter()
        .filter_map(|a| Some((a.closes_s?, a.voter)))
        .collect();
    let rank = |(at, voter): &(f64, Voter)| {
        let agree = times.iter().filter(|(t, _)| (t - at).abs() <= CLOSE_S);
        let trusted = match voter {
            Voter::Said => 2,
            Voter::Heard => 1,
            Voter::Seen | Voter::Recorder => 0,
        };
        (*voter == Voter::Said, agree.count(), trusted)
    };
    let mut best: Option<&(f64, Voter)> = None;
    for time in &times {
        if best.is_none_or(|b| rank(time) > rank(b)) {
            best = Some(time);
        }
    }
    best.map(|(at, _)| *at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(at_s: f64, voter: Voter, take: Option<u32>, closes_s: Option<f64>) -> Answer {
        let label = take.map(|take| Label {
            scene: "12A".into(),
            take: Some(take),
        });
        Answer {
            at_s,
            voter,
            label,
            closes_s,
            model_says: None,
        }
    }

    fn found(takes: &[Take]) -> Vec<(f64, f64, Option<u32>)> {
        let take = |t: &Take| t.decided.as_ref().and_then(|d| d.label.take);
        takes
            .iter()
            .map(|t| (t.start_s, t.end_s, take(t)))
            .collect()
    }

    #[test]
    fn a_camera_left_running_gives_several_takes() {
        use Voter::{Heard, Recorder, Seen};
        let answers = vec![
            answer(3.0, Seen, Some(1), None),
            answer(5.0, Heard, Some(1), None),
            answer(60.0, Heard, Some(2), None),
            answer(80.0, Seen, None, None),
        ];
        let recorder = Vote {
            voter: Recorder,
            label: Label {
                scene: "12A".into(),
                take: Some(2),
            },
            model_says: None,
        };
        let takes = takes(100.0, answers, &[recorder]);
        assert_eq!(
            found(&takes),
            [(0.0, 60.0, Some(1)), (60.0, 100.0, Some(2))]
        );
        assert_eq!((takes[0].votes.len(), takes[1].votes.len()), (2, 2));
    }

    #[test]
    fn a_slate_shown_twice_is_one_take_and_the_second_clap_counts() {
        use Voter::Seen;
        let answers = vec![
            answer(3.0, Seen, Some(1), Some(4.0)),
            answer(20.0, Seen, Some(1), Some(22.0)),
        ];
        let takes = takes(100.0, answers, &[]);
        assert_eq!(found(&takes), [(0.0, 100.0, Some(1))]);
        assert_eq!(takes[0].closes_s, Some(22.0));
    }

    #[test]
    fn a_clip_with_no_slate_is_still_one_take() {
        assert_eq!(found(&takes(9.0, vec![], &[])), [(0.0, 9.0, None)]);
    }

    #[test]
    fn claps_that_agree_beat_a_frame_that_does_not() {
        use Voter::{Heard, Seen};
        let slate = [
            answer(3.0, Seen, Some(1), Some(4.4)),
            answer(3.0, Heard, Some(1), Some(4.01)),
            answer(3.0, Heard, Some(1), Some(4.0)),
        ];
        assert_eq!(closes(&slate), Some(4.01));
        assert_eq!(closes(&slate[..2]), Some(4.01));
        assert_eq!(closes(&slate[..1]), Some(4.4));
    }
}
