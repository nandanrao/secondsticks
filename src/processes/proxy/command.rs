//! `proxy`: make a small editing copy of every camera original that has none (plan §5.4). Free.

use super::encode::{bytes, target, PRESET};
use super::io::{encoder, free_bytes, make, Made};
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need};
use crate::processes::locations;
use crate::processes::proxies::rules::Role;
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::shapes::{Probe, ProxyOf};
use crate::utils::annotations::Kind;
use crate::utils::database::{Batch, Store, Writer};
use crate::utils::report::{list, Failure, Report};
use crate::utils::settings::project::Project;
use crate::utils::{ffprobe, now};
use anyhow::{anyhow, ensure, Context, Result};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Room to leave on the drive.
const SPARE_BYTES: u64 = 2_000_000_000;

pub struct Options<'a> {
    pub path: Option<&'a str>,
    /// Without it, `proxies/` in the film's folder.
    pub to: Option<&'a Path>,
    pub dry_run: bool,
}

pub fn run(project: &Project, options: &Options) -> Result<Report> {
    let probe_source = ffprobe::source_name()?;
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let wanted = catalog::wanted(&store, options.path)?;
    let sql = "SELECT DISTINCT original_id FROM proxies";
    let have: HashSet<String> = store.query(sql, &[], |r| Ok(r.get(0)?))?;
    let here = catalog::proxy_paths(&store)?;
    drop(store);

    let selection = select(&files, &wanted, Need::Picture, &have).map_err(|e| anyhow!(e))?;
    let (mut todo, mut varies): (Vec<(&CatalogFile, &Probe)>, Vec<String>) = Default::default();
    for file in selection.to_do {
        let Some(probe) = &file.probe else { continue };
        // A proxy used in place of its original is not one.
        if file.role != Role::Original {
            continue;
        }
        match probe.video.as_ref().is_some_and(|v| v.variable_frame_rate) {
            true => varies.push(file.path().into()),
            false => todo.push((file, probe)),
        }
    }
    let folder: PathBuf = match options.to {
        Some(folder) => std::path::absolute(folder)?,
        None => project.root.join("proxies"),
    };
    let needed: u64 = todo.iter().map(|(_, probe)| bytes(probe)).sum();
    let free = free_bytes(&folder)?;

    let mut report = Report::new("proxy");
    report.skipped = selection.already_done;
    report.detail("needed_bytes", needed);
    let missing = files
        .iter()
        .filter(|f| have.contains(&f.id) && !here.contains_key(&f.id));
    let missing: Vec<String> = missing.map(|f| f.path().into()).collect();
    list(&mut report, "ITS PROXY IS KNOWN, BUT MISSING", &missing);
    list(
        &mut report,
        "VARIABLE FRAME RATE, so it cannot have a proxy",
        &varies,
    );
    report.detail("proxy_missing", missing);
    report.detail("variable_frame_rate", varies);
    let size = needed as f64 / 1e9;
    if options.dry_run {
        report.detail("dry_run", true);
        report.detail("would_make", todo.len());
        report.say(format!(
            "would make {} proxies, about {size:.1} GB",
            todo.len()
        ));
        return Ok(report);
    }
    ensure!(
        needed + SPARE_BYTES <= free,
        "{} proxies need about {size:.1} GB, and {} has only {:.1} GB free; nothing was started",
        todo.len(),
        folder.display(),
        free as f64 / 1e9
    );
    if todo.is_empty() {
        report.say(format!("every original has a proxy: {}", report.skipped));
        return Ok(report);
    }

    let encoder = encoder()?;
    let mut writer = Writer::open(&project.database, &now::now())?;
    let total = todo.len();
    for (file, probe) in todo {
        let original = Path::new(file.path());
        let target = target(&folder, original);
        let made = make(original, probe, &target, encoder).and_then(|made| {
            let path = target.to_str().context("its name is not text")?;
            writer.save(|batch| save(batch, &made, path, &file.id, &probe_source))
        });
        match made {
            Ok(()) => report.done += 1,
            Err(error) => report
                .failed
                .push(Failure::of(&file.id, file.path(), &error)),
        }
        eprintln!(
            "{}/{total} {}",
            report.done + report.failed.len(),
            target.display()
        );
    }
    if report.done > 0 {
        report.run = Some(writer.run().to_string());
    }
    report.say(format!(
        "{} proxies made in {}, {} originals already had one, {} failed",
        report.done,
        folder.display(),
        report.skipped,
        report.failed.len()
    ));
    Ok(report)
}

fn save(batch: &Batch, made: &Made, path: &str, original: &str, probe_source: &str) -> Result<()> {
    let id = &made.file.id;
    batch.add_file(id, made.file.size)?;
    locations::io::add(batch, id, path)?;
    let note = |kind, source: &str, value| NewAnnotation {
        file_id: id.clone(),
        kind,
        source: source.into(),
        span: None,
        value,
    };
    annotations::add(batch, &note(Kind::Probe, probe_source, json!(made.probe)))?;
    let link = ProxyOf {
        original: original.into(),
        preset: Some(PRESET.into()),
    };
    annotations::add(batch, &note(Kind::ProxyOf, "proxy", json!(link)))?;
    Ok(())
}
