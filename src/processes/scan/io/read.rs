//! Reading files: the fingerprint of each, and what ffprobe says.

use super::walk::Media;
use crate::utils::annotations::shapes::{Probe, SceneTake};
use crate::utils::fingerprint::{fingerprint, Fingerprint};
use crate::utils::{facts, ffprobe};
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PROBERS: usize = 4;

pub struct Job {
    pub media: Media,
    /// Known already: only the probe is unfinished.
    pub known: Option<Fingerprint>,
}

/// What reading one file gave.
pub struct Reading {
    pub path: PathBuf,
    pub result: Result<(Fingerprint, Option<Result<Facts>>)>,
}

pub struct Facts {
    pub probe: Probe,
    pub scene_take: Option<SceneTake>,
}

/// Fingerprint one file at a time, since the disk is the limit, while a few others are probed. `save`
/// gets each file as it finishes; if it fails, everything stops.
pub fn read_all(
    jobs: Vec<Job>,
    probed: &HashSet<String>,
    redo: bool,
    mut save: impl FnMut(Reading) -> Result<()>,
) -> Result<()> {
    let bytes: u64 = jobs.iter().map(|j| j.media.size).sum();
    let mut progress = Progress::new(jobs.len(), bytes);
    let sizes: BTreeMap<PathBuf, u64> = jobs
        .iter()
        .map(|j| (j.media.path.clone(), j.media.size))
        .collect();

    let (to_probers, hashed) = sync_channel(PROBERS);
    let (to_saver, readings) = sync_channel(PROBERS);
    let hashed = Mutex::new(hashed);
    std::thread::scope(|threads| {
        threads.spawn(move || {
            for job in jobs {
                let path = job.media.path;
                let file = job.known.map_or_else(|| fingerprint(&path), Ok);
                if to_probers.send((path, file)).is_err() {
                    return;
                }
            }
        });
        for _ in 0..PROBERS {
            let to_saver = to_saver.clone();
            let hashed = &hashed;
            threads.spawn(move || {
                while let Some((path, file)) = next(hashed) {
                    let result = file.map(|file| {
                        let wanted = redo || !probed.contains(&file.id);
                        let facts = wanted.then(|| read_facts(&path));
                        (file, facts)
                    });
                    if to_saver.send(Reading { path, result }).is_err() {
                        return;
                    }
                }
            });
        }
        drop(to_saver);
        for reading in readings {
            progress.add(sizes.get(&reading.path).copied().unwrap_or(0));
            save(reading)?;
        }
        Ok(())
    })
}

fn next<T>(queue: &Mutex<Receiver<T>>) -> Option<T> {
    queue.lock().ok()?.recv().ok()
}

fn read_facts(path: &Path) -> Result<Facts> {
    let output = ffprobe::output(path)?;
    let scene_take = facts::scene_take(&output);
    Ok(Facts {
        probe: facts::probe(output)?,
        scene_take,
    })
}

/// A line now and then on a long scan.
struct Progress {
    files: usize,
    bytes: u64,
    files_done: usize,
    bytes_done: u64,
    started: Instant,
    last: Instant,
}

impl Progress {
    fn new(files: usize, bytes: u64) -> Progress {
        let now = Instant::now();
        Progress {
            files,
            bytes,
            files_done: 0,
            bytes_done: 0,
            started: now,
            last: now,
        }
    }

    fn add(&mut self, bytes: u64) {
        self.files_done += 1;
        self.bytes_done += bytes;
        if self.last.elapsed() > Duration::from_secs(5) {
            self.last = Instant::now();
            eprintln!(
                "{}/{} files, {:.1}/{:.1} GB, {:.0} MB/s",
                self.files_done,
                self.files,
                self.bytes_done as f64 / 1e9,
                self.bytes as f64 / 1e9,
                self.bytes_done as f64 / 1e6 / self.started.elapsed().as_secs_f64()
            );
        }
    }
}
