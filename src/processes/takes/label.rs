//! Which scene and take a slate is, when several sources have answered.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use serde::Serialize;
use std::collections::BTreeMap;

/// How often each source was right when it gave both a scene and a take, by how sure the model said it was. Measured on
/// the first film (plan §6.5).
fn right(vote: &Vote) -> f64 {
    let sure = vote.model_says.unwrap_or(0.9);
    match vote.voter {
        Voter::Said => 1.0,
        Voter::Seen if sure >= 0.95 => 0.96,
        Voter::Seen if sure >= 0.8 => 0.85,
        Voter::Seen => 0.6,
        Voter::Heard if sure >= 0.95 => 0.86,
        Voter::Heard => 0.55,
        Voter::Recorder => 0.75,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Voter {
    /// A person or an agent, whose word is final.
    Said,
    /// The slate, read from the picture.
    Seen,
    /// The slate, as it was called out, in the clip's own sound or a sound file's.
    Heard,
    /// What was typed into the recorder.
    Recorder,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Label {
    pub scene: String,
    pub take: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vote {
    pub voter: Voter,
    pub label: Label,
    /// The model's own confidence, if a model answered.
    pub model_says: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub label: Label,
    /// The chance that it is right.
    pub confidence: f64,
}

/// Scenes are compared by letters and digits only: `69-a` is `69A`.
pub fn same_scene(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

fn key(scene: &str) -> String {
    let letters = scene.chars().filter(|c| c.is_alphanumeric());
    letters.collect::<String>().to_uppercase()
}

type Key = (String, Option<u32>);

/// `None` if no one gave a scene.
pub fn decide(votes: &[Vote]) -> Option<Decided> {
    let key_of = |v: &Vote| (key(&v.label.scene), v.label.take);
    if let Some(said) = votes.iter().rev().find(|v| v.voter == Voter::Said) {
        return Some(Decided {
            label: said.label.clone(),
            confidence: 1.0,
        });
    }
    // All who heard it heard the same words, so together they are one voter.
    let mut one_each: Vec<(Key, f64)> = Vec::new();
    for voter in [Voter::Seen, Voter::Heard, Voter::Recorder] {
        let mut answers: BTreeMap<Key, Vec<f64>> = BTreeMap::new();
        for vote in votes.iter().filter(|v| v.voter == voter) {
            answers.entry(key_of(vote)).or_default().push(right(vote));
        }
        let total: usize = answers.values().map(Vec::len).sum();
        // A whole answer before half of one, then the most common, then the surest.
        let best = answers.into_iter().max_by(|(a, x), (b, y)| {
            let sum = |v: &Vec<f64>| v.iter().sum::<f64>();
            let whole = a.1.is_some().cmp(&b.1.is_some());
            whole.then(sum(x).total_cmp(&sum(y)))
        });
        if let Some((answer, each)) = best {
            let agreed = each.len() as f64 / total as f64;
            let surest = each.into_iter().fold(0.0, f64::max);
            // Half right is no information.
            one_each.push((answer, 0.5 + (surest - 0.5) * agreed));
        }
    }
    let odds = |right: f64| (right / (1.0 - right)).ln();
    let candidates: Vec<&Key> = one_each.iter().map(|(answer, _)| answer).collect();
    let mut scored: Vec<(&Key, f64)> = Vec::new();
    for candidate in candidates {
        if scored.iter().any(|(known, _)| *known == candidate) {
            continue;
        }
        let support = |(answer, right): &(Key, f64)| match answer {
            _ if answer == candidate => odds(*right),
            // The scene alone is some support for a scene and take.
            (scene, None) if *scene == candidate.0 => odds(*right) / 2.0,
            _ => 0.0,
        };
        scored.push((candidate, one_each.iter().map(support).sum()));
    }
    let all: f64 = 1.0 + scored.iter().map(|(_, s)| s.exp()).sum::<f64>();
    let (best, score) = scored
        .into_iter()
        .max_by(|a, b| (a.1.total_cmp(&b.1)).then(a.0 .1.is_some().cmp(&b.0 .1.is_some())))?;
    let label = votes.iter().find(|v| key_of(v) == *best)?.label.clone();
    Some(Decided {
        label,
        confidence: score.exp() / all,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vote(voter: Voter, scene: &str, take: Option<u32>) -> Vote {
        Vote {
            voter,
            label: Label {
                scene: scene.into(),
                take,
            },
            model_says: Some(0.99),
        }
    }

    fn decided(votes: &[Vote]) -> (String, Option<u32>, f64) {
        let found = decide(votes).unwrap();
        (found.label.scene, found.label.take, found.confidence)
    }

    #[test]
    fn agreement_makes_it_surer_and_disagreement_less_sure() {
        use Voter::{Heard, Recorder, Seen};
        let seen = vote(Seen, "12A", Some(3));
        let (_, _, alone) = decided(std::slice::from_ref(&seen));
        let (.., agreed) = decided(&[seen.clone(), vote(Heard, "12-a", Some(3))]);
        let (scene, take, differ) = decided(&[seen, vote(Recorder, "12A", Some(4))]);
        assert_eq!((scene.as_str(), take), ("12A", Some(3)));
        assert!(
            differ < alone && alone < agreed,
            "{differ} {alone} {agreed}"
        );
    }

    #[test]
    fn a_model_that_was_not_sure_counts_for_less() {
        let mut seen = vote(Voter::Seen, "193A", Some(1));
        let sure = decided(std::slice::from_ref(&seen)).2;
        seen.model_says = Some(0.65);
        let unsure = decided(&[seen]).2;
        assert!(sure > 0.9 && unsure < 0.7, "{sure} {unsure}");
    }

    #[test]
    fn several_who_heard_the_same_words_count_once() {
        use Voter::{Heard, Seen};
        let heard = vote(Heard, "15", Some(3));
        let votes = [
            vote(Seen, "50", Some(3)),
            heard.clone(),
            heard.clone(),
            heard,
        ];
        assert_eq!(decided(&votes).0, "50");
    }

    #[test]
    fn a_persons_word_is_final() {
        use Voter::{Heard, Said, Seen};
        let votes = [
            vote(Said, "7", None),
            vote(Seen, "1", Some(3)),
            vote(Heard, "1", Some(3)),
        ];
        assert_eq!(decided(&votes), ("7".into(), None, 1.0));
        assert_eq!(decide(&[]), None);
    }
}
