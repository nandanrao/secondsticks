//! Reading sound to compare, keeping the comparisons, and the `pairs` table.

use super::correlate::{size_for, Fit, Matcher, Prepared, RATE};
use crate::utils::annotations::shapes::Probe;
use crate::utils::database::{Batch, Store, Table};
use crate::utils::sound::{length_s, mix};
use anyhow::{bail, ensure, Context, Result};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// ffmpeg can say it worked after reading only part of a file.
const ONE_FRAME_S: f64 = 1.0 / 24.0;
/// Changes when `correlate` gives different answers, so that comparisons kept from before are not used.
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    pub clip_id: String,
    pub sound_id: String,
    pub together: bool,
    pub offset_s: Option<f64>,
    pub source: String,
    pub value: Value,
}

impl Pair {
    /// A person's or an agent's word, which a computed answer never replaces.
    pub fn is_said(&self) -> bool {
        matches!(self.source.as_str(), "human" | "agent")
    }
}

/// The latest row for each clip and sound file.
pub fn latest(store: &Store) -> Result<Vec<Pair>> {
    store.query(
        "SELECT clip_id, sound_id, together, offset_s, source, value FROM pairs
         WHERE id IN (SELECT max(id) FROM pairs GROUP BY clip_id, sound_id) ORDER BY id",
        &[],
        |r| {
            Ok(Pair {
                clip_id: r.get(0)?,
                sound_id: r.get(1)?,
                together: r.get(2)?,
                offset_s: r.get(3)?,
                source: r.get(4)?,
                value: serde_json::from_str(&r.get::<_, String>(5)?)?,
            })
        },
    )
}

pub fn add(batch: &Batch, new: &Pair) -> Result<()> {
    batch.insert(
        Table::Pairs,
        &[
            ("clip_id", &new.clip_id),
            ("sound_id", &new.sound_id),
            ("together", &new.together),
            ("offset_s", &new.offset_s),
            ("source", &new.source),
            ("value", &new.value.to_string()),
        ],
    )?;
    Ok(())
}

/// One file whose sound can be compared.
#[derive(Clone, Copy)]
pub struct Heard<'a> {
    pub id: &'a str,
    pub path: &'a str,
    pub probe: &'a Probe,
}

/// Two files to compare, for offsets of `b` in `a` in this range only.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub a: usize,
    pub b: usize,
    pub within: Option<(f64, f64)>,
}

impl Question {
    fn key(&self, files: &[Heard]) -> String {
        let range = self
            .within
            .map_or(String::new(), |(from, to)| format!(" {from:.1} {to:.1}"));
        format!("{}{range}", files[self.b].id)
    }
}

type Samples = HashMap<usize, Vec<f32>>;

/// Compares the files of one day. Sound is read once, and only if there is a comparison not made before.
pub struct Comparer<'a> {
    folder: PathBuf,
    files: Vec<Heard<'a>>,
    samples: Samples,
    /// Files whose sound could not be read.
    pub unreadable: HashMap<usize, String>,
}

impl<'a> Comparer<'a> {
    pub fn new(work: &Path, files: Vec<Heard<'a>>) -> Result<Comparer<'a>> {
        let folder = work.join("sync").join(VERSION.to_string());
        std::fs::create_dir_all(&folder)?;
        Ok(Comparer {
            folder,
            files,
            samples: Samples::new(),
            unreadable: HashMap::new(),
        })
    }

    fn kept(&self, clip: usize) -> Result<HashMap<String, Value>> {
        let path = self.folder.join(format!("{}.json", self.files[clip].id));
        match std::fs::read(&path) {
            Ok(text) => Ok(serde_json::from_slice(&text).unwrap_or_default()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// The best fit for each question that has one.
    pub fn ask(&mut self, questions: &[Question]) -> Result<HashMap<(usize, usize), Fit>> {
        let mut by_clip: HashMap<usize, Vec<&Question>> = HashMap::new();
        for question in questions {
            by_clip.entry(question.a).or_default().push(question);
        }
        let mut kept = HashMap::new();
        for clip in by_clip.keys() {
            kept.insert(*clip, self.kept(*clip)?);
        }
        let new: Vec<&Question> = questions
            .iter()
            .filter(|q| !kept[&q.a].contains_key(&q.key(&self.files)))
            .collect();
        self.read(new.iter().flat_map(|q| [q.a, q.b]).collect());

        let mut new_by_clip: HashMap<usize, Vec<&Question>> = HashMap::new();
        for question in new {
            let read = |i: &usize| self.samples.contains_key(i);
            if read(&question.a) && read(&question.b) {
                new_by_clip.entry(question.a).or_default().push(question);
            }
        }
        let answers: Vec<(usize, Vec<(String, Value)>)> = new_by_clip
            .into_par_iter()
            .map(|(clip, questions)| (clip, self.compare(clip, &questions)))
            .collect();
        for (clip, answers) in answers {
            let kept = kept.entry(clip).or_default();
            kept.extend(answers);
            let path = self.folder.join(format!("{}.json", self.files[clip].id));
            let part = path.with_extension("part");
            std::fs::write(&part, serde_json::to_vec(kept)?)?;
            std::fs::rename(&part, &path)?;
        }
        Ok(questions
            .iter()
            .filter_map(|q| {
                let fit = kept[&q.a].get(&q.key(&self.files))?.as_array()?;
                let number = |i: usize| fit.get(i)?.as_f64();
                let fit = Fit {
                    offset_s: number(0)?,
                    height: number(1)?,
                    clear_of_next: number(2)?,
                };
                Some(((q.a, q.b), fit))
            })
            .collect())
    }

    fn compare(&self, clip: usize, questions: &[&Question]) -> Vec<(String, Value)> {
        let mut by_size: HashMap<usize, (Matcher, Prepared)> = HashMap::new();
        let clip = &self.samples[&clip];
        let one = |question: &&Question| {
            let sound = &self.samples[&question.b];
            let size = size_for(clip.len(), sound.len());
            let (matcher, clip) = by_size.entry(size).or_insert_with(|| {
                let matcher = Matcher::new(size);
                let clip = matcher.prepare(clip);
                (matcher, clip)
            });
            let sound = matcher.prepare(sound);
            let (from, to) = question
                .within
                .unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
            let fit = matcher.fit(clip, &sound, from..=to);
            let fit = fit.map(|f| json!([f.offset_s, f.height, f.clear_of_next]));
            (question.key(&self.files), fit.unwrap_or(Value::Null))
        };
        questions.iter().map(one).collect()
    }

    fn read(&mut self, mut wanted: Vec<usize>) {
        wanted.sort_unstable();
        wanted.dedup();
        wanted.retain(|i| !self.samples.contains_key(i) && !self.unreadable.contains_key(i));
        let read: Vec<(usize, Result<Vec<f32>>)> = wanted
            .into_par_iter()
            .map(|i| (i, samples(&self.files[i])))
            .collect();
        for (i, result) in read {
            match result {
                Ok(samples) => drop(self.samples.insert(i, samples)),
                Err(error) => drop(self.unreadable.insert(i, format!("{error:#}"))),
            }
        }
    }
}

/// All its sound together, at the rate `correlate` works at.
fn samples(file: &Heard) -> Result<Vec<f32>> {
    let filter = format!("{},aresample={RATE}[out]", mix(&file.probe.audio));
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-threads", "1", "-i", file.path])
        .args(["-filter_complex", &filter, "-map", "[out]"])
        .args(["-f", "f32le", "-"])
        .output()
        .context("running ffmpeg")?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!(
            "ffmpeg cannot read its sound: {}",
            said.lines().last().unwrap_or("no reason given")
        );
    }
    let (samples, _) = out.stdout.as_chunks::<4>();
    let (expected, length) = (length_s(file.probe), samples.len() as f64 / RATE);
    ensure!(
        (length - expected).abs() <= ONE_FRAME_S,
        "its sound is {expected:.3} s long, but only {length:.3} s could be read; it may be damaged"
    );
    Ok(samples.iter().map(|b| f32::from_le_bytes(*b)).collect())
}
