//! Several files at once: most of the time goes on waiting for a model.

use super::gemini::AccountRefused;
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Mutex, PoisonError};

/// Do `work` for every job. `save` gets each as it finishes, so that nothing paid for is lost. If the account is
/// refused, no more are started. Returns how many never were.
pub fn run_all<J: Send, R: Send>(
    jobs: Vec<J>,
    at_once: usize,
    work: impl Fn(&J) -> Result<R> + Sync,
    mut save: impl FnMut(J, Result<R>) -> Result<()>,
) -> Result<usize> {
    let total = jobs.len();
    let queue = Mutex::new(jobs.into_iter());
    let stop = AtomicBool::new(false);
    let (to_saver, finished) = sync_channel(at_once);
    let mut tried = 0;
    std::thread::scope(|threads| {
        for _ in 0..at_once {
            let to_saver = to_saver.clone();
            let (queue, stop, work) = (&queue, &stop, &work);
            threads.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some(job) = next else { return };
                    let result = work(&job);
                    if result.as_ref().is_err_and(|e| e.is::<AccountRefused>()) {
                        stop.store(true, Ordering::Relaxed);
                    }
                    if to_saver.send((job, result)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(to_saver);
        for (job, result) in finished {
            tried += 1;
            save(job, result)?;
        }
        Ok(total - tried)
    })
}
