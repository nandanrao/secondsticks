//! What a person should look at: answers that disagree, and takes that do not follow one another.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::label::{same_scene, Label, Vote, Voter};
use super::split::Take;
use std::collections::BTreeMap;

/// Below this a label needs a person. Of those just above it, 9 in 10 were right on the first film.
const SURE: f64 = 0.85;

/// One take, with what is needed to compare it with the others.
pub struct InOrder<'a> {
    pub camera: &'a str,
    pub take: &'a Take,
}

/// Why each take is in doubt, in the same order. `takes` must be in the order they were filmed.
pub fn doubts(takes: &[InOrder], scenes: &[String]) -> Vec<Vec<String>> {
    let mut why: Vec<Vec<String>> = takes.iter().map(|t| alone(t.take, scenes)).collect();
    let mut seen: BTreeMap<(String, u32), Vec<usize>> = BTreeMap::new();
    let mut last: BTreeMap<(&str, String), (usize, u32)> = BTreeMap::new();
    for (i, each) in takes.iter().enumerate() {
        let Some(Label {
            scene,
            take: Some(take),
        }) = each.take.decided.as_ref().map(|d| &d.label)
        else {
            continue;
        };
        if each.take.votes.iter().any(|v| v.voter == Voter::Said) {
            continue;
        }
        let same_take = seen.entry((scene.clone(), *take)).or_default();
        for other in same_take.iter() {
            if takes[*other].camera == each.camera {
                why[i].push(format!("another clip is also {scene} take {take}"));
                why[*other].push(format!("another clip is also {scene} take {take}"));
            }
        }
        same_take.push(i);
        let before = last.insert((each.camera, scene.clone()), (i, *take));
        if let Some((_, before)) = before.filter(|(_, before)| before > take) {
            why[i].push(format!("it comes after take {before} of the same scene"));
        }
    }
    for reasons in &mut why {
        reasons.dedup();
    }
    why
}

fn alone(take: &Take, scenes: &[String]) -> Vec<String> {
    let Some(decided) = &take.decided else {
        return vec![];
    };
    if take.votes.iter().any(|v| v.voter == Voter::Said) {
        return vec![];
    }
    let mut why = Vec::new();
    let same = |a: &Label| {
        same_scene(&a.scene, &decided.label.scene)
            && (a.take.is_none() || a.take == decided.label.take)
    };
    let mut others: Vec<String> = Vec::new();
    // If two good sources agree, a third that does not is not worth a person's time.
    let is_unsure = decided.confidence < SURE;
    for Vote { voter, label, .. } in take.votes.iter().filter(|v| is_unsure && !same(&v.label)) {
        let how = match voter {
            Voter::Seen => "the slate in the picture says",
            Voter::Heard => "someone calls out",
            Voter::Recorder => "the recorder says",
            Voter::Said => continue,
        };
        others.push(format!("{how} {}", name(label)));
    }
    others.sort();
    others.dedup();
    why.extend(others);
    if decided.label.take.is_none() {
        why.push("its take number is not known".into());
    }
    if why.is_empty() && is_unsure {
        why.push("only one weak source names it".into());
    }
    if !scenes.is_empty() && !scenes.iter().any(|s| same_scene(s, &decided.label.scene)) {
        let scene = &decided.label.scene;
        why.push(format!("scene {scene} is not in the list of scenes"));
    }
    why
}

pub fn name(label: &Label) -> String {
    let take = label.take.map_or("?".into(), |t| t.to_string());
    format!("{} take {take}", label.scene)
}

#[cfg(test)]
mod tests {
    use super::super::label::decide;
    use super::*;

    fn take(votes: &[(Voter, &str, u32)]) -> Take {
        let vote = |(voter, scene, take): &(Voter, &str, u32)| Vote {
            voter: *voter,
            label: Label {
                scene: scene.to_string(),
                take: Some(*take),
            },
            model_says: None,
        };
        let votes: Vec<Vote> = votes.iter().map(vote).collect();
        Take {
            start_s: 0.0,
            end_s: 10.0,
            closes_s: None,
            decided: decide(&votes),
            votes,
        }
    }

    fn why(takes: &[Take], scenes: &[&str]) -> Vec<String> {
        let takes: Vec<InOrder> = takes
            .iter()
            .map(|take| InOrder { camera: "A", take })
            .collect();
        let scenes: Vec<String> = scenes.iter().map(|s| s.to_string()).collect();
        doubts(&takes, &scenes)
            .iter()
            .map(|w| w.join("; "))
            .collect()
    }

    #[test]
    fn takes_that_agree_and_follow_one_another_are_not_in_doubt() {
        use Voter::{Heard, Recorder, Seen};
        let takes = [
            take(&[(Seen, "12A", 1), (Heard, "12-A", 1), (Recorder, "12A", 1)]),
            take(&[(Seen, "12A", 2), (Recorder, "12A", 2)]),
            take(&[]),
        ];
        assert_eq!(why(&takes, &["12a"]), ["", "", ""]);
        assert!(why(&takes, &["9"])[0].contains("list of scenes"));
    }

    #[test]
    fn repeats_and_steps_back_are_pointed_out() {
        use Voter::Seen;
        let takes = [
            take(&[(Seen, "5", 2)]),
            take(&[(Seen, "5", 2)]),
            take(&[(Seen, "5", 1)]),
        ];
        let why = why(&takes, &[]);
        assert!(why[0].contains("another clip") && why[1].contains("another clip"));
        assert!(why[2].contains("after take 2"));
    }

    #[test]
    fn a_disagreement_is_told_until_a_person_settles_it() {
        use Voter::{Recorder, Said, Seen};
        let open = [(Seen, "5", 2), (Recorder, "5", 3)];
        assert_eq!(why(&[take(&open)], &[]), ["the recorder says 5 take 3"]);
        let outvoted = [open[0], open[1], (Voter::Heard, "5", 2)];
        let mut outvoted = take(&outvoted);
        for vote in &mut outvoted.votes {
            vote.model_says = Some(0.99);
        }
        outvoted.decided = decide(&outvoted.votes);
        assert_eq!(why(&[outvoted], &[]), [""]);
        let settled = [open[0], open[1], (Said, "5", 3)];
        assert_eq!(why(&[take(&settled)], &[]), [""]);
    }
}
