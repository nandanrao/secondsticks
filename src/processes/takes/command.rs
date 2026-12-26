//! `takes`: every take on film, with its sound (plan §5.11). Free, and saves nothing.

use super::doubts::{doubts, name, InOrder};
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
use crate::utils::report::{list, Report};
use crate::utils::settings::project::Project;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A slate this long before the camera started can still name the take.
const BEFORE_CLIP_S: f64 = 15.0;

/// What is saved about every file.
struct Known {
    readings: BTreeMap<String, Vec<Annotation>>,
    labels: BTreeMap<String, Vec<Annotation>>,
}

struct Filmed<'a> {
    clip: &'a CatalogFile,
    sounds: Vec<(&'a CatalogFile, &'a Pair)>,
    camera: String,
    takes: Vec<Take>,
}

pub fn run(project: &Project, path: Option<&str>) -> Result<Report> {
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
    let mut filmed: Vec<Filmed> = Vec::new();
    for clip in clips {
        let mut sounds = sounds.remove(clip.id.as_str()).unwrap_or_default();
        sounds.sort_by_key(|(file, _)| file.path());
        let place = clip.places.first();
        filmed.push(Filmed {
            clip,
            camera: place.map_or(String::new(), |p| format!("{} {}", p.day, p.device)),
            takes: takes_of(clip, &sounds, &known)?,
            sounds,
        });
    }
    let in_order: Vec<InOrder> = filmed
        .iter()
        .flat_map(|f| {
            f.takes.iter().map(|take| InOrder {
                camera: &f.camera,
                take,
            })
        })
        .collect();
    let mut why = doubts(&in_order, &project.scenes).into_iter();

    let mut report = Report::new("takes");
    let (mut rows, mut in_doubt, mut nameless) = (Vec::new(), Vec::new(), Vec::new());
    for each in &filmed {
        for take in &each.takes {
            let why = why.next().unwrap_or_default();
            if !chosen.contains(each.clip.id.as_str()) {
                continue;
            }
            report.done += 1;
            let path = each.clip.path();
            let said = take.decided.as_ref().map(|d| name(&d.label));
            match &said {
                None => nameless.push(format!("{path} at {:.0} s", take.start_s)),
                Some(said) if !why.is_empty() => in_doubt.push(format!(
                    "{path} at {:.0} s: {said}? {}",
                    take.start_s,
                    why.join("; ")
                )),
                Some(_) => {}
            }
            let files = path.rsplit('/').next().unwrap_or(path);
            report.say(format!(
                "{files:<40} {:<16} {:>2} sound files{}",
                said.as_deref().unwrap_or("-"),
                each.sounds.len(),
                if why.is_empty() { "" } else { "  ?" }
            ));
            rows.push(row(each, take, &why));
        }
    }
    let paired: HashSet<&str> = filmed
        .iter()
        .flat_map(|f| f.sounds.iter().map(|(s, _)| s.id.as_str()))
        .collect();
    let mut alone = Vec::new();
    for sound in choose(&Wanted::WholeFilm, Need::Sound)? {
        let is_clip = sound.probe.as_ref().is_some_and(|p| p.video.is_some());
        let id = sound.id.as_str();
        if is_clip || paired.contains(id) || !chosen.contains(id) {
            continue;
        }
        let mut votes = recorder(&known, id)?;
        for (_, answer) in answers(&known, id)? {
            votes.extend(answer.label.map(|label| Vote {
                voter: answer.voter,
                label,
            }));
        }
        let decided = decide(&votes);
        alone.push(json!({"file": id, "path": sound.path(), "label": label(&decided)}));
    }
    report.detail("takes", rows);
    report.detail("in_doubt", in_doubt.len());
    report.detail("no_slate", nameless.len());
    let names = alone.iter().filter_map(|a| a["path"].as_str());
    let names: Vec<String> = names.map(str::to_string).collect();
    report.detail("sound_with_no_clip", alone);
    list(&mut report, "IN DOUBT", &in_doubt);
    list(&mut report, "CLIPS WITH NO SLATE READ", &nameless);
    list(&mut report, "SOUND FILES WITH NO CLIP", &names);
    Ok(report)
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
    let mut timed: Vec<Answer> = answers(known, &clip.id)?.into_iter().map(|a| a.1).collect();
    let mut whole = recorder(known, &clip.id)?;
    for (sound, pair) in sounds {
        whole.extend(recorder(known, &sound.id)?);
        for (_, answer) in answers(known, &sound.id)? {
            let Some(offset) = pair.offset_s else {
                whole.extend(answer.label.map(|label| Vote {
                    voter: answer.voter,
                    label,
                }));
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
fn answers(known: &Known, id: &str) -> Result<Vec<(i64, Answer)>> {
    let rows = known.readings.get(id).map_or(&[][..], |r| r);
    let one = |row: &Annotation| -> Result<(i64, Answer)> {
        let slate: SlateRead = serde_json::from_value(row.value.clone())?;
        let middle = row.start_s.zip(row.end_s).map(|(a, b)| (a + b) / 2.0);
        let answer = Answer {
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
        };
        Ok((row.row, answer))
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
    });
    Ok(vote.into_iter().collect())
}

fn label(decided: &Option<Decided>) -> Value {
    match decided {
        None => Value::Null,
        Some(d) => json!({
            "scene": d.label.scene,
            "take": d.label.take,
            "confidence": (d.confidence * 100.0).round() / 100.0,
        }),
    }
}

fn row(filmed: &Filmed, take: &Take, why: &[String]) -> Value {
    let place = filmed.clip.places.first();
    let sounds = filmed.sounds.iter().map(|(sound, pair)| {
        json!({
            "file": sound.id,
            "path": sound.path(),
            "device": sound.places.first().map(|p| &p.device),
            "offset_s": pair.offset_s,
            "source": pair.source,
            "confidence": pair.value["confidence"],
        })
    });
    json!({
        "day": place.map(|p| &p.day),
        "camera": place.map(|p| &p.device),
        "clip": filmed.clip.id,
        "path": filmed.clip.path(),
        "start_s": take.start_s,
        "end_s": take.end_s,
        "closes_s": take.closes_s,
        "label": label(&take.decided),
        "votes": take.votes,
        "in_doubt": why,
        "sounds": sounds.collect::<Vec<_>>(),
    })
}
