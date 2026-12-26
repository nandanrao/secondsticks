//! Several files at once: most of the time goes on waiting for the model.

use super::audio::small_copy;
use super::gemini::{CallError, Gemini};
use crate::processes::transcribe::models::{Model, Usage};
use crate::processes::transcribe::request::{body, Hints};
use crate::processes::transcribe::response;
use crate::utils::annotations::shapes::{Probe, Transcript};
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Mutex, PoisonError};

const AT_ONCE: usize = 8;

pub struct Job<'a> {
    pub file_id: &'a str,
    pub path: &'a str,
    pub probe: &'a Probe,
}

pub struct Done<'a> {
    pub job: Job<'a>,
    pub result: Result<Transcript>,
    /// Failed answers can cost money too.
    pub usage: Usage,
}

pub struct Asker<'a> {
    pub gemini: Gemini,
    pub model: &'static Model,
    pub hints: Hints<'a>,
}

/// `save` gets each file as it finishes, so that nothing paid for is lost. Returns how many files were never
/// tried, because the account was refused.
pub fn transcribe_all<'a>(
    asker: &Asker,
    jobs: Vec<Job<'a>>,
    mut save: impl FnMut(Done<'a>) -> Result<()>,
) -> Result<usize> {
    let total = jobs.len();
    let queue = Mutex::new(jobs.into_iter());
    let drive = Mutex::new(());
    let stop = AtomicBool::new(false);
    let (to_saver, finished) = sync_channel(AT_ONCE);
    let mut tried = 0;
    std::thread::scope(|threads| {
        for _ in 0..AT_ONCE {
            let to_saver = to_saver.clone();
            threads.spawn(|| {
                let to_saver = to_saver;
                while !stop.load(Ordering::Relaxed) {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some(job) = next else { return };
                    let (result, usage) = one(asker, &job, &drive, &stop);
                    if to_saver.send(Done { job, result, usage }).is_err() {
                        return;
                    }
                }
            });
        }
        drop(to_saver);
        for done in finished {
            tried += 1;
            save(done)?;
        }
        Ok(total - tried)
    })
}

fn one(
    asker: &Asker,
    job: &Job,
    drive: &Mutex<()>,
    stop: &AtomicBool,
) -> (Result<Transcript>, Usage) {
    let answer = || -> Result<Option<Value>> {
        let folder = tempfile::tempdir()?;
        let small = {
            // A spinning drive is slower reading two files than one after the other.
            let _reading = drive.lock().unwrap_or_else(PoisonError::into_inner);
            small_copy(Path::new(job.path), job.probe, folder.path())?
        };
        let Some(small) = small else { return Ok(None) };
        let length = job.probe.duration_s;
        let ask = |uri: &str| body(asker.model, uri, length, &asker.hints);
        let answer = asker.gemini.ask(&small, ask).map_err(|error| match error {
            CallError::File(e) => e,
            CallError::Account(e) => {
                stop.store(true, Ordering::Relaxed);
                e
            }
        })?;
        Ok(Some(answer))
    };
    match answer() {
        Ok(Some(answer)) => {
            let transcript = response::transcript(asker.model.style, &answer, job.probe.duration_s);
            (
                transcript.map_err(|e| anyhow!(e)),
                response::usage(&answer).unwrap_or_default(),
            )
        }
        Ok(None) => (Ok(response::no_speech()), Usage::default()),
        Err(error) => (Err(error), Usage::default()),
    }
}
