//! `pair`: save what a person or an agent says about a clip and a sound file (plan §5.10).

use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::sync::io::{self as pairs, Pair};
use crate::utils::database::{Store, Writer};
use crate::utils::now;
use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use anyhow::{ensure, Context, Result};
use serde_json::json;

/// What was typed.
pub struct Request<'a> {
    pub clip: &'a str,
    pub sound: &'a str,
    /// How far into the clip the sound starts, if known.
    pub offset_s: Option<f64>,
    /// They do not belong together.
    pub not: bool,
    pub source: &'a str,
    pub dry_run: bool,
}

pub fn run(project: &Project, request: &Request) -> Result<Report> {
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let find = |wanted: &str| -> Result<&CatalogFile> {
        let id = catalog::find_file(&store, wanted)?;
        let file = files.iter().find(|f| f.id == id);
        file.context("the file has no location")
    };
    let (clip, sound) = (find(request.clip)?, find(request.sound)?);
    let details = |file: &CatalogFile| {
        let probe = file
            .probe
            .as_ref()
            .map(|p| (p.video.is_some(), p.duration_s));
        probe.with_context(|| {
            format!(
                "the details of {} are not known; scan it again",
                file.path()
            )
        })
    };
    let ((clip_has_picture, clip_s), (sound_has_picture, sound_s)) =
        (details(clip)?, details(sound)?);
    ensure!(clip_has_picture, "{} is not a video clip", clip.path());
    ensure!(!sound_has_picture, "{} is not a sound file", sound.path());
    if let Some(offset) = request.offset_s {
        ensure!(
            offset < clip_s && offset + sound_s > 0.0,
            "with that offset they would not overlap: the clip is {clip_s} s long and the sound {sound_s} s"
        );
    }
    drop(store);

    let pair = Pair {
        clip_id: clip.id.clone(),
        sound_id: sound.id.clone(),
        together: !request.not,
        offset_s: request.offset_s,
        source: request.source.into(),
        value: json!({}),
    };
    let said = match (request.not, request.offset_s) {
        (true, _) => "do not belong together".into(),
        (false, Some(offset)) => {
            format!("belong together, and the sound starts {offset} s into the clip")
        }
        (false, None) => "belong together".to_string(),
    };
    let mut report = Report::new("pair");
    report.detail("clip", &pair.clip_id);
    report.detail("sound", &pair.sound_id);
    report.detail("together", pair.together);
    report.detail("offset_s", pair.offset_s);
    report.say(format!("{} and {} {said}", clip.path(), sound.path()));
    if request.dry_run {
        report.detail("dry_run", true);
        return Ok(report);
    }
    let mut writer = Writer::open(&project.database, &now::now())?;
    writer.save(|batch| pairs::add(batch, &pair))?;
    report.run = Some(writer.run().to_string());
    report.done = 1;
    Ok(report)
}
