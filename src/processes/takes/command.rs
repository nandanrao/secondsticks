//! `takes`: every take on film, with its sound (plan §5.16). Free, and saves nothing.

use super::doubts::name;
use super::io::{self, Filmed, TakeInDoubt};
use super::label::Decided;
use crate::utils::report::{list, Report};
use crate::utils::settings::project::Project;
use anyhow::Result;
use serde_json::{json, Value};

pub fn run(project: &Project, path: Option<&str>) -> Result<Report> {
    let everything = io::read(project, path)?;
    let mut report = Report::new("takes");
    let (mut rows, mut in_doubt, mut nameless) = (Vec::new(), Vec::new(), Vec::new());
    for each in &everything.filmed {
        for TakeInDoubt { take, why } in &each.takes {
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
            report.say(format!(
                "{:<40} {:<16} {:>2} sound files{}",
                path.rsplit('/').next().unwrap_or(path),
                said.as_deref().unwrap_or("-"),
                each.sounds.len(),
                if why.is_empty() { "" } else { "  ?" }
            ));
        }
        rows.extend(each.takes.iter().map(|take| row(each, take)));
    }
    let alone = &everything.alone;
    let names: Vec<String> = alone.iter().map(|(s, _)| s.path().to_string()).collect();
    let alone = alone.iter().map(
        |(sound, decided)| json!({"file": sound.id, "path": sound.path(), "label": label(decided)}),
    );
    report.detail("takes", rows);
    report.detail("in_doubt", in_doubt.len());
    report.detail("no_slate", nameless.len());
    report.detail("sound_with_no_clip", alone.collect::<Vec<_>>());
    list(&mut report, "IN DOUBT", &in_doubt);
    list(&mut report, "CLIPS WITH NO SLATE READ", &nameless);
    list(&mut report, "SOUND FILES WITH NO CLIP", &names);
    Ok(report)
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

fn row(filmed: &Filmed, TakeInDoubt { take, why }: &TakeInDoubt) -> Value {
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
