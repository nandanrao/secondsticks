//! Reading everything known about each clip and its sound files, and working out the takes.

use super::doubts::{doubts, InOrder};
use super::label::{decide, Decided, Label, Vote, Voter};
use super::split::{takes, Answer, Take};
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need, Wanted};
use crate::processes::days::clock::{started, Clock};
use crate::processes::sync::io::{self as sync, Pair};
use crate::utils::annotations::shapes::{SceneTake, SlateRead};
use crate::utils::annotations::{current, io as annotations, Annotation, Kind, Way};
use crate::utils::database::Store;
use crate::utils::settings::project::Project;
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A slate this long before the camera started can still name the take.
const BEFORE_CLIP_S: f64 = 15.0;

/// What is saved about every file.
struct Known {
    readings: BTreeMap<String, Vec<Annotation>>,
    labels: BTreeMap<String, Vec<Annotation>>,
}

/// One clip, with its sound files and its takes.
pub struct Filmed {
    pub clip: CatalogFile,
    pub sounds: Vec<(CatalogFile, Pair)>,
    pub takes: Vec<TakeInDoubt>,
}

pub struct TakeInDoubt {
    pub take: Take,
    /// Why a person should look at it. Empty if they need not.
    pub why: Vec<String>,
}

pub struct Everything {
    /// In the order they were filmed.
    pub filmed: Vec<Filmed>,
    /// Sound files that belong to no clip, with what they are called.
    pub alone: Vec<(CatalogFile, Option<Decided>)>,
}

/// The takes in a folder or file, or without one the whole film.
pub fn read(project: &Project, path: Option<&str>) -> Result<Everything> {
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let nothing_done = HashSet::new();
    let choose = |wanted: &Wanted, need| {
        let chosen = select(&files, wanted, need, &nothing_done).map_err(|e| anyhow!(e));
        chosen.map(|c| c.to_do)
    };
    let wanted = catalog::wanted(&store, path)?;
    let chosen: HashSet<&str> = choose(&wanted, Need::Either)?
        .iter()
        .map(|f| f.id.as_str())
        .collect();
    let known = Known {
        readings: annotations::of_kind(&store, Kind::SlateRead)?,
        labels: annotations::of_kind(&store, Kind::SceneTake)?,
    };
    let pairs = sync::latest(&store)?;
    drop(store);

    let by_id: HashMap<&str, &CatalogFile> = files.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut sounds: HashMap<&str, Vec<(&CatalogFile, &Pair)>> = HashMap::new();
    for pair in pairs.iter().filter(|p| p.together) {
        if let Some(sound) = by_id.get(pair.sound_id.as_str()) {
            let of_clip = sounds.entry(pair.clip_id.as_str()).or_default();
            of_clip.push((sound, pair));
        }
    }

    // Every clip is worked out, not only those asked for, because takes are checked against their neighbours.
    let mut clips = choose(&Wanted::WholeFilm, Need::Picture)?;
    clips.sort_by_cached_key(|c| in_order(c));
    type WorkedOut<'a> = (
        &'a CatalogFile,
        Vec<(&'a CatalogFile, &'a Pair)>,
        String,
        Vec<Take>,
    );
    let mut worked_out: Vec<WorkedOut> = Vec::new();
    for clip in clips {
        let mut sounds = sounds.remove(clip.id.as_str()).unwrap_or_default();
        sounds.sort_by_key(|(file, _)| file.path());
        let place = clip.places.first();
        let camera = place.map_or(String::new(), |p| format!("{} {}", p.day, p.device));
        let takes = takes_of(clip, &sounds, &known)?;
        worked_out.push((clip, sounds, camera, takes));
    }
    let in_order: Vec<InOrder> = worked_out
        .iter()
        .flat_map(|(_, _, camera, takes)| takes.iter().map(move |take| InOrder { camera, take }))
        .collect();
    let mut why = doubts(&in_order, &project.scenes).into_iter();

    let paired: HashSet<&str> = worked_out
        .iter()
        .flat_map(|(_, sounds, ..)| sounds.iter().map(|(s, _)| s.id.as_str()))
        .collect();
    let mut alone = Vec::new();
    for sound in choose(&Wanted::WholeFilm, Need::Sound)? {
        let is_clip = sound.probe.as_ref().is_some_and(|p| p.video.is_some());
        let id = sound.id.as_str();
        if is_clip || paired.contains(id) || !chosen.contains(id) {
            continue;
        }
        let mut votes = recorder(&known, id)?;
        votes.extend(answers(&known, id)?.into_iter().filter_map(Answer::vote));
        alone.push((sound.clone(), decide(&votes)));
    }

    let mut filmed = Vec::new();
    for (clip, sounds, _, takes) in worked_out {
        let takes = takes.into_iter().map(|take| TakeInDoubt {
            take,
            why: why.next().unwrap_or_default(),
        });
        let takes = takes.collect();
        if chosen.contains(clip.id.as_str()) {
            let own = |(file, pair): (&CatalogFile, &Pair)| (file.clone(), pair.clone());
            filmed.push(Filmed {
                clip: clip.clone(),
                sounds: sounds.into_iter().map(own).collect(),
                takes,
            });
        }
    }
    Ok(Everything { filmed, alone })
}

/// By day, then camera, then the camera's own clock, then name.
fn in_order(clip: &CatalogFile) -> (String, String, i64, String) {
    let place = clip.places.first();
    let clock = clip.probe.as_ref().and_then(|p| started(p, clip.role));
    let at = match clock {
        // Names are in order too, and a time of day comes round at midnight.
        Some(Clock::Timecode { .. }) | None => 0,
        Some(Clock::Date(at)) => at as i64,
    };
    (
        place.map_or(String::new(), |p| p.day.clone()),
        place.map_or(String::new(), |p| p.device.clone()),
        at,
        clip.path().to_string(),
    )
}

fn takes_of(
    clip: &CatalogFile,
    sounds: &[(&CatalogFile, &Pair)],
    known: &Known,
) -> Result<Vec<Take>> {
    let clip_s = clip.probe.as_ref().map_or(0.0, |p| p.duration_s);
    let mut timed: Vec<Answer> = answers(known, &clip.id)?;
    let mut whole = recorder(known, &clip.id)?;
    for (sound, pair) in sounds {
        whole.extend(recorder(known, &sound.id)?);
        for answer in answers(known, &sound.id)? {
            let Some(offset) = pair.offset_s else {
                whole.extend(answer.vote());
                continue;
            };
            let at_s = answer.at_s + offset;
            if at_s > -BEFORE_CLIP_S && at_s < clip_s {
                let closes_s = answer.closes_s.map(|c| c + offset);
                timed.push(Answer {
                    at_s,
                    closes_s: closes_s.filter(|c| (0.0..clip_s).contains(c)),
                    ..answer
                });
            }
        }
    }
    Ok(takes(clip_s, timed, &whole))
}

/// Each current slate reading of a file, in its own time.
fn answers(known: &Known, id: &str) -> Result<Vec<Answer>> {
    let rows = known.readings.get(id).map_or(&[][..], |r| r);
    let one = |row: &Annotation| -> Result<Answer> {
        let slate: SlateRead = serde_json::from_value(row.value.clone())?;
        let middle = row.start_s.zip(row.end_s).map(|(a, b)| (a + b) / 2.0);
        Ok(Answer {
            at_s: middle.or(slate.closes_s).unwrap_or(0.0),
            voter: match row.way() {
                Some(Way::Picture) => Voter::Seen,
                Some(Way::Sound) => Voter::Heard,
                None => Voter::Said,
            },
            label: slate.scene.map(|scene| Label {
                scene,
                take: slate.take,
            }),
            closes_s: slate.closes_s,
            model_says: slate.confidence,
        })
    };
    let rows: Vec<&Annotation> = rows.iter().collect();
    current(&rows).into_iter().map(one).collect()
}

/// What the recorder was told, or what a person said about the whole file.
fn recorder(known: &Known, id: &str) -> Result<Vec<Vote>> {
    let Some(row) = known.labels.get(id).and_then(|rows| rows.last()) else {
        return Ok(vec![]);
    };
    let label: SceneTake = serde_json::from_value(row.value.clone())?;
    let is_said = matches!(row.source.as_str(), "human" | "agent");
    let vote = label.scene.map(|scene| Vote {
        voter: if is_said {
            Voter::Said
        } else {
            Voter::Recorder
        },
        label: Label {
            scene,
            take: label.take,
        },
        model_says: None,
    });
    Ok(vote.into_iter().collect())
}
