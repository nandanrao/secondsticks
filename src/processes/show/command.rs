//! `show`: everything known about one file (plan §5.10).

use crate::processes::catalog::io as catalog;
use crate::processes::{locations, proxies, sync};
use crate::utils::annotations::io::of_file;
use crate::utils::annotations::{current, Annotation, Kind};
use crate::utils::database::Store;
use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use anyhow::{Context, Result};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub fn run(project: &Project, wanted: &str, kind: Option<&str>, all: bool) -> Result<Report> {
    let kind = kind.map(Kind::parse).transpose()?;
    let store = Store::open(&project.database)?;
    let id = catalog::find_file(&store, wanted)?;
    let files = catalog::load(&store, project)?;
    let file = files
        .iter()
        .find(|f| f.id == id)
        .context("the file has no location")?;

    let mut shown = Map::new();
    shown.insert("file".into(), json!(file.id));
    shown.insert("locations".into(), json!(file.paths));
    if file.paths.is_empty() {
        shown.insert("missing_from".into(), json!(file.last_path));
    }
    if let [place] = file.places.as_slice() {
        shown.insert("day".into(), json!(place.day));
        shown.insert("device".into(), json!(place.device));
    } else {
        let days: Vec<&String> = file.places.iter().map(|p| &p.day).collect();
        shown.insert(
            "day".into(),
            if days.is_empty() {
                Value::Null
            } else {
                json!(days)
            },
        );
        shown.insert(
            "device".into(),
            json!(file.places.first().map(|p| &p.device)),
        );
    }
    let links = proxies::io::linked(&store)?;
    let linked: Vec<&String> = links
        .iter()
        .filter(|(_, o)| **o == id)
        .map(|(p, _)| p)
        .collect();
    shown.insert("proxies".into(), json!(linked));
    if all {
        let places = locations::io::history(&store)?;
        let places = places.iter().filter(|e| e.file_id == id);
        let places = places
            .map(|e| json!({"path": e.path, "missing": e.missing, "recorded_at": e.recorded_at}));
        shown.insert("location_history".into(), places.collect());
    }

    // The files recorded at the same time as this one.
    let paths: HashMap<&str, &str> = files.iter().map(|f| (f.id.as_str(), f.path())).collect();
    let pairs = sync::io::latest(&store)?;
    let pairs = pairs.iter().filter_map(|p| {
        let (role, other) = match () {
            _ if p.clip_id == id => ("sound", &p.sound_id),
            _ if p.sound_id == id => ("clip", &p.clip_id),
            _ => return None,
        };
        let path = paths.get(other.as_str());
        (all || p.together).then(|| {
            json!({role: other, "path": path, "together": p.together, "offset_s": p.offset_s,
                "source": p.source, "value": p.value})
        })
    });
    shown.insert("pairs".into(), pairs.collect());

    let rows = of_file(&store, &id)?;
    let mut annotations = Map::new();
    for each in Kind::ALL
        .into_iter()
        .filter(|k| kind.is_none_or(|wanted| wanted == *k))
    {
        let of_kind: Vec<&Annotation> = rows.iter().filter(|r| r.kind == each).collect();
        let picked = if all { of_kind } else { current(&of_kind) };
        // ffprobe's own output runs to pages, so it is printed only when asked for.
        let in_full = all || kind == Some(Kind::Probe);
        let mut printed: Vec<Value> = picked.iter().map(|row| print_row(row, in_full)).collect();
        if all || each.is_per_slate() {
            if !printed.is_empty() {
                annotations.insert(each.name().into(), printed.into());
            }
        } else if let Some(only) = printed.pop() {
            annotations.insert(each.name().into(), only);
        }
    }
    shown.insert("annotations".into(), annotations.into());

    let mut report = Report::new("show");
    report.done = 1;
    report.say(format!("{:#}", Value::Object(shown.clone())));
    report.details = shown;
    Ok(report)
}

fn print_row(row: &Annotation, in_full: bool) -> Value {
    let mut value = row.value.clone();
    if row.kind == Kind::Probe && !in_full {
        value["ffprobe"] = json!("… (--kind probe shows it)");
    }
    let mut printed = json!({"row": row.row, "source": row.source, "saved_at": row.run});
    if let (Some(start), Some(end)) = (row.start_s, row.end_s) {
        printed["start_s"] = json!(start);
        printed["end_s"] = json!(end);
    }
    printed["value"] = value;
    printed
}
