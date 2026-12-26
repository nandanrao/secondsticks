//! `sync`: which sound was recorded during which clip, and how they line up (plan §5.14). Free.

use super::clocks::{by_the_clocks, Corrections, Expected, OneDevice, NEAR_S};
use super::correlate::Fit;
use super::decide::{decide, is_believable, is_clear, Decision, Evidence};
use super::io::{self, Comparer, Heard, Pair, Question};
use super::settle::{contradict, elsewhere, Match, Recording, TOGETHER_S};
use super::slates::Reading;
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need};
use crate::processes::days::clock::{started, Clock};
use crate::processes::days::io as days;
use crate::utils::annotations::shapes::{Probe, SlateRead};
use crate::utils::annotations::{current, io as annotations, Annotation, Kind};
use crate::utils::database::{Store, Writer};
use crate::utils::now;
use crate::utils::report::{list, Failure, Report};
use crate::utils::settings::project::Project;
use anyhow::{anyhow, Result};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

pub struct Options<'a> {
    pub path: Option<&'a str>,
    pub dry_run: bool,
}

/// One file on one day.
struct Member<'a> {
    file: &'a CatalogFile,
    probe: &'a Probe,
    device: OneDevice,
    clock: Option<Clock>,
    slates: &'a [Reading],
}

impl Member<'_> {
    fn is_clip(&self) -> bool {
        self.probe.video.is_some()
    }

    fn name(&self) -> &str {
        let path = self.file.path();
        path.rsplit('/').next().unwrap_or(path)
    }
}

pub fn run(project: &Project, options: &Options) -> Result<Report> {
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let wanted = catalog::wanted(&store, options.path)?;
    let nothing_done = HashSet::new();
    let chosen = select(&files, &wanted, Need::Either, &nothing_done).map_err(|e| anyhow!(e))?;
    // A file can only be placed among the others of its day, so whole days are done.
    let chosen_days: BTreeSet<&str> = chosen
        .to_do
        .iter()
        .flat_map(|f| f.places.iter().map(|p| p.day.as_str()))
        .collect();
    let everything = catalog::wanted(&store, None)?;
    let all = select(&files, &everything, Need::Either, &nothing_done).map_err(|e| anyhow!(e))?;
    let slates = readings(&annotations::of_kind(&store, Kind::SlateRead)?)?;
    let mut by_day: BTreeMap<&str, Vec<Member>> = BTreeMap::new();
    for &file in &all.to_do {
        let Some(probe) = &file.probe else { continue };
        for place in &file.places {
            if let Some(day) = chosen_days.get(place.day.as_str()) {
                by_day.entry(day).or_default().push(Member {
                    file,
                    probe,
                    device: (place.day.clone(), place.device.clone()),
                    clock: started(probe, file.role),
                    slates: slates.get(&file.id).map_or(&[], |s| s),
                });
            }
        }
    }
    let known_clocks = days::latest(&store)?;
    let saved = io::latest(&store)?;
    drop(store);

    let mut report = Report::new("sync");
    let work = project.root.join("work");
    let mut found: BTreeMap<(String, String), Pair> = BTreeMap::new();
    let mut covered: HashSet<&str> = HashSet::new();
    let (mut rows, mut doubts, mut alone) = (Vec::new(), Vec::new(), Vec::new());
    report.say(format!(
        "{:<14} {:>6} {:>12} {:>9} {:>9} {:>9} {:>8}",
        "day", "clips", "sound files", "by sound", "by slate", "by clock", "alone"
    ));
    for (day, members) in &by_day {
        eprintln!("{day}: comparing {} files", members.len());
        let mut corrections = rough(members, &known_clocks);
        let decided = one_day(&work, members, &mut corrections, &mut report)?;
        covered.extend(members.iter().map(|m| m.file.id.as_str()));
        let mut with_sound = HashSet::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for ((clip, sound), decision) in decided {
            let (clip_file, sound_file) = (&members[clip], &members[sound]);
            with_sound.insert(clip);
            *counts.entry(decision.source).or_default() += 1;
            if let Some(why) = decision.value["doubts"].as_array() {
                let why: Vec<&str> = why.iter().filter_map(|w| w.as_str()).collect();
                doubts.push(format!(
                    "{day}: {} and {}: {}",
                    clip_file.name(),
                    sound_file.name(),
                    why.join("; ")
                ));
            }
            rows.push(json!({
                "day": day,
                "clip": clip_file.file.path(),
                "sound": sound_file.file.path(),
                "offset_s": decision.offset_s,
                "source": decision.source,
                "value": decision.value,
            }));
            let pair = Pair {
                clip_id: clip_file.file.id.clone(),
                sound_id: sound_file.file.id.clone(),
                together: true,
                offset_s: decision.offset_s,
                source: decision.source.into(),
                value: decision.value,
            };
            found.insert((pair.clip_id.clone(), pair.sound_id.clone()), pair);
        }
        let clips = members.iter().filter(|m| m.is_clip()).count();
        let without =
            (0..members.len()).filter(|i| members[*i].is_clip() && !with_sound.contains(i));
        let without: Vec<String> = without
            .map(|i| format!("{day}: {}", members[i].name()))
            .collect();
        let count = |source| counts.get(source).copied().unwrap_or(0);
        report.say(format!(
            "{day:<14} {clips:>6} {:>12} {:>9} {:>9} {:>9} {:>8}",
            members.len() - clips,
            count("sound"),
            count("slate"),
            count("clock"),
            without.len()
        ));
        alone.extend(without);
    }
    report.detail("pairs", rows);
    list(&mut report, "DOUBTFUL", &doubts);
    list(&mut report, "CLIPS WITH NO SOUND FILE", &alone);
    report.detail("doubtful", doubts);
    report.detail("clips_alone", alone);

    let changed = changed(&saved, found, &covered);
    report.done = changed.new.len();
    report.skipped = changed.same;
    if options.dry_run {
        report.detail("dry_run", true);
        report.say(format!("{} rows would be saved", changed.new.len()));
    } else if !changed.new.is_empty() {
        let mut writer = Writer::open(&project.database, &now::now())?;
        writer.save(|batch| changed.new.iter().try_for_each(|row| io::add(batch, row)))?;
        report.run = Some(writer.run().to_string());
    }
    Ok(report)
}

/// Each file's current slate readings, those by sound and those by picture.
fn readings(rows: &BTreeMap<String, Vec<Annotation>>) -> Result<HashMap<String, Vec<Reading>>> {
    let one = |row: &Annotation| -> Result<Reading> {
        let slate: SlateRead = serde_json::from_value(row.value.clone())?;
        let middle = row.start_s.zip(row.end_s).map(|(a, b)| (a + b) / 2.0);
        Ok(Reading {
            at_s: middle.or(slate.closes_s).unwrap_or(0.0),
            scene: slate.scene,
            take: slate.take,
            closes_s: slate.closes_s,
        })
    };
    rows.iter()
        .map(|(id, rows)| {
            let rows = current(&rows.iter().collect::<Vec<_>>());
            Ok((
                id.clone(),
                rows.into_iter().map(one).collect::<Result<_>>()?,
            ))
        })
        .collect()
}

/// What `days` says about the clocks, as corrections between a camera and a recorder.
fn rough(members: &[Member], known: &[days::DayDevice]) -> Corrections {
    let offset = |device: &OneDevice| {
        let row = known
            .iter()
            .find(|d| (&d.day, &d.device) == (&device.0, &device.1));
        row.and_then(|d| d.offset_s)
    };
    // `days` counts a recorder's time from the midnight before its first file when the camera has only timecode.
    let mut first: HashMap<&OneDevice, f64> = HashMap::new();
    for member in members {
        if let Some(Clock::Date(at)) = member.clock {
            let earliest = first.entry(&member.device).or_insert(at);
            *earliest = earliest.min(at);
        }
    }
    let mut corrections = Corrections::default();
    for clip in members.iter().filter(|m| m.is_clip()) {
        for (device, first) in &first {
            let (Some(camera), Some(recorder)) = (offset(&clip.device), offset(device)) else {
                continue;
            };
            let midnight = match clip.clock {
                Some(Clock::Timecode { .. }) => (first / 86400.0).floor() * 86400.0,
                _ => 0.0,
            };
            corrections.add_rough(&clip.device, device, recorder - camera - midnight);
        }
    }
    corrections
}

fn one_day(
    work: &Path,
    members: &[Member],
    corrections: &mut Corrections,
    report: &mut Report,
) -> Result<BTreeMap<(usize, usize), Decision>> {
    let (clips, sounds): (Vec<usize>, Vec<usize>) =
        (0..members.len()).partition(|i| members[*i].is_clip());
    let heard = members.iter().map(|m| Heard {
        id: &m.file.id,
        path: m.file.path(),
        probe: m.probe,
    });
    let mut comparer = Comparer::new(work, heard.collect())?;
    let recordings = recordings(members);
    let all_pairs = || clips.iter().flat_map(|c| sounds.iter().map(|s| (*c, *s)));
    let can_hear = |clip: usize| !members[clip].probe.audio.is_empty();

    let everywhere: Vec<Question> = all_pairs()
        .filter(|(clip, _)| can_hear(*clip))
        .map(|(a, b)| Question { a, b, within: None })
        .collect();
    let fits = comparer.ask(&everywhere)?;
    learn(members, &fits, corrections);

    let by_clock = |clip: usize, sound: usize| {
        let of = |i: usize| (&members[i].device, members[i].clock);
        corrections.expected(of(clip), of(sound))
    };
    let believed = |has_clock: bool| {
        let one = fits.iter().filter(move |((c, s), fit)| {
            let expected = by_clock(*c, *s);
            expected.is_some_and(|e| e.is_exact()) == has_clock && is_believable(fit, expected)
        });
        one.map(|(pair, fit)| (as_match(*pair, fit), *fit, None))
    };
    let mut settled: Vec<Match> = Vec::new();
    let mut found: Found = HashMap::new();
    add_what_fits(
        &recordings,
        believed(true).collect(),
        &mut settled,
        &mut found,
    );

    let has_clock = |sound: usize| {
        let exact = |clip: &usize| by_clock(*clip, sound).is_some_and(|e| e.is_exact());
        clips.iter().any(exact)
    };
    let no_clock: Vec<usize> = sounds.iter().copied().filter(|s| !has_clock(*s)).collect();
    let linked = through_another(members, &recordings, &mut comparer, &settled, &no_clock)?;
    let candidates = believed(false).chain(linked).collect();
    add_what_fits(&recordings, candidates, &mut settled, &mut found);
    // What was just placed can place others.
    let is_placed = |sound: &usize| settled.iter().any(|m| m.sound == *sound);
    let left: Vec<usize> = no_clock.into_iter().filter(|s| !is_placed(s)).collect();
    let linked = through_another(members, &recordings, &mut comparer, &settled, &left)?;
    add_what_fits(&recordings, linked, &mut settled, &mut found);

    // Look again, only where a file should be: by its clock, or by its place in another clip.
    let expected = |settled: &[Match], clip: usize, sound: usize| {
        let clock = by_clock(clip, sound);
        let placed = settled
            .iter()
            .filter(|m| m.sound == sound && m.clip != clip);
        let placed = placed
            .filter_map(|m| elsewhere(&recordings, m, clip))
            .next();
        let placed = placed.map(|offset_s| Expected {
            offset_s,
            give_or_take_s: TOGETHER_S,
        });
        clock.filter(Expected::is_exact).or(placed).or(clock)
    };
    for within in [NEAR_S, f64::INFINITY] {
        let nearby = |(clip, sound): (usize, usize)| {
            let expected = expected(&settled, clip, sound)?;
            let within = within.min(expected.give_or_take_s);
            let (from, to) = (expected.offset_s - within, expected.offset_s + within);
            let (clip_s, sound_s) = (recordings[clip].seconds, recordings[sound].seconds);
            let question = Question {
                a: clip,
                b: sound,
                within: Some((from, to)),
            };
            (from < clip_s - 1.0 && to > 1.0 - sound_s).then_some((question, expected))
        };
        let (questions, places): (Vec<Question>, Vec<Expected>) = all_pairs()
            .filter(|pair| can_hear(pair.0) && !found.contains_key(pair))
            .filter_map(nearby)
            .unzip();
        let fits = comparer.ask(&questions)?;
        let more = questions.iter().zip(places).filter_map(|(q, place)| {
            let fit = fits.get(&(q.a, q.b))?;
            is_believable(fit, Some(place)).then(|| (as_match((q.a, q.b), fit), *fit, None))
        });
        add_what_fits(&recordings, more.collect(), &mut settled, &mut found);
    }
    let twins = other_tracks(members, &sounds, &found);
    add_what_fits(&recordings, twins, &mut settled, &mut found);

    for (i, error) in &comparer.unreadable {
        report.failed.push(Failure {
            file: Some(members[*i].file.id.clone()),
            path: Some(members[*i].file.path().into()),
            error: error.clone(),
        });
    }
    let mut decided = BTreeMap::new();
    for (clip, sound) in all_pairs() {
        let known = found.get(&(clip, sound));
        let decision = decide(&Evidence {
            clip_s: recordings[clip].seconds,
            sound_s: recordings[sound].seconds,
            fit: known.map(|(fit, _)| *fit),
            through: known.and_then(|(_, through)| *through),
            expected: expected(&settled, clip, sound),
            clip_slates: members[clip].slates,
            sound_slates: members[sound].slates,
        });
        let Some(decision) = decision else { continue };
        // A slate or a clock only suggests a pair, so it gives way to what the sound itself says.
        let about = decision.offset_s.or(decision.value["about_s"].as_f64());
        let suggested = Match {
            clip,
            sound,
            offset_s: about.unwrap_or(0.0),
            strength: 0.0,
        };
        let is_ruled_out = |m: &Match| contradict(&recordings, m, &suggested);
        if known.is_some() || !settled.iter().any(is_ruled_out) {
            decided.insert((clip, sound), decision);
        }
    }
    Ok(decided)
}

fn recordings(members: &[Member]) -> Vec<Recording> {
    let mut devices: Vec<&OneDevice> = members.iter().map(|m| &m.device).collect();
    devices.sort();
    devices.dedup();
    let one = |m: &Member| Recording {
        seconds: m.probe.duration_s,
        device: devices.partition_point(|d| **d < m.device),
        started_s: m.clock.map(|c| match c {
            Clock::Date(at) | Clock::Timecode { at, .. } => at,
        }),
    };
    members.iter().map(one).collect()
}

fn as_match((clip, sound): (usize, usize), fit: &Fit) -> Match {
    Match {
        clip,
        sound,
        offset_s: fit.offset_s,
        strength: fit.clear_of_next,
    }
}

/// A match, how good it is, and the file it was found through.
type OneFound<'a> = (Match, Fit, Option<&'a str>);
type Found<'a> = HashMap<(usize, usize), (Fit, Option<&'a str>)>;

/// Add the matches that contradict none already there, strongest first.
fn add_what_fits<'a>(
    recordings: &[Recording],
    mut new: Vec<OneFound<'a>>,
    settled: &mut Vec<Match>,
    found: &mut Found<'a>,
) {
    new.sort_by(|(a, ..), (b, ..)| {
        let order = b.strength.total_cmp(&a.strength);
        order.then((a.clip, a.sound).cmp(&(b.clip, b.sound)))
    });
    for (new, fit, through) in new {
        let pair = (new.clip, new.sound);
        let contradicts = settled.iter().any(|m| contradict(recordings, m, &new));
        if !contradicts && !found.contains_key(&pair) {
            settled.push(new);
            found.insert(pair, (fit, through));
        }
    }
}

/// Two recorders hear a take much more alike than a camera and a recorder do. So place each of `sounds` through a file
/// that is already placed.
fn through_another<'a>(
    members: &[Member<'a>],
    recordings: &[Recording],
    comparer: &mut Comparer,
    settled: &[Match],
    sounds: &[usize],
) -> Result<Vec<OneFound<'a>>> {
    let strongest = strongest_of_each_clip(settled);
    let links = || {
        sounds
            .iter()
            .flat_map(|s| strongest.iter().map(|m| (*m, *s)))
    };
    let links = || links().filter(|(m, s)| recordings[m.sound].device != recordings[*s].device);
    let question = |(known, sound): (Match, usize)| Question {
        a: known.sound,
        b: sound,
        within: None,
    };
    let fits = comparer.ask(&links().map(question).collect::<Vec<_>>())?;
    let place = |(known, sound): (Match, usize)| {
        let fit = fits.get(&(known.sound, sound)).filter(|f| is_clear(f))?;
        let offset_s = known.offset_s + fit.offset_s;
        let fit = Fit { offset_s, ..*fit };
        let end = (offset_s + recordings[sound].seconds).min(recordings[known.clip].seconds);
        let through = Some(members[known.sound].file.id.as_str());
        let link = as_match((known.clip, sound), &fit);
        (end - offset_s.max(0.0) > 1.0).then_some((link, fit, through))
    };
    Ok(links().filter_map(place).collect())
}

/// Tracks saved as separate files by one recorder: same start, same length. If one is placed, so are the others.
fn other_tracks<'a>(
    members: &[Member<'a>],
    sounds: &[usize],
    found: &Found<'a>,
) -> Vec<OneFound<'a>> {
    let is_twin = |a: &Member, b: &Member| {
        a.device == b.device
            && a.clock.is_some()
            && a.clock == b.clock
            && (a.probe.duration_s - b.probe.duration_s).abs() < 0.001
    };
    let mut twins = Vec::new();
    for ((clip, known), (fit, _)) in found {
        for sound in sounds.iter().filter(|s| *s != known) {
            if is_twin(&members[*known], &members[*sound]) {
                let through = Some(members[*known].file.id.as_str());
                twins.push((as_match((*clip, *sound), fit), *fit, through));
            }
        }
    }
    twins.sort_by_key(|(m, _, through)| (m.clip, m.sound, *through));
    twins
}

fn strongest_of_each_clip(settled: &[Match]) -> Vec<Match> {
    let mut best: BTreeMap<usize, Match> = BTreeMap::new();
    for new in settled {
        let old = best.entry(new.clip).or_insert(*new);
        if new.strength > old.strength {
            *old = *new;
        }
    }
    best.into_values().collect()
}

/// Let the pairs matched by sound say how far apart the clocks are.
fn learn(members: &[Member], fits: &HashMap<(usize, usize), Fit>, corrections: &mut Corrections) {
    type Gaps = (Vec<f64>, Option<f64>);
    let mut matched: BTreeMap<(&OneDevice, &OneDevice), Gaps> = BTreeMap::new();
    for ((clip, sound), fit) in fits.iter().filter(|(_, f)| is_clear(f)) {
        let (clip, sound) = (&members[*clip], &members[*sound]);
        let (Some(a), Some(b)) = (clip.clock, sound.clock) else {
            continue;
        };
        if let Some(raw) = by_the_clocks(a, b) {
            let day = match a {
                Clock::Timecode { day, .. } => Some(day),
                Clock::Date(_) => None,
            };
            let entry = matched.entry((&clip.device, &sound.device)).or_default();
            entry.0.push(fit.offset_s - raw);
            entry.1 = day;
        }
    }
    for ((clip, sound), (mut gaps, day)) in matched {
        gaps.sort_by(f64::total_cmp);
        corrections.learn(clip, sound, &gaps, day);
    }
}

struct Changed {
    new: Vec<Pair>,
    same: usize,
}

/// What must be saved: new answers, and pairs that no longer hold. What a person said stays.
fn changed(
    saved: &[Pair],
    found: BTreeMap<(String, String), Pair>,
    covered: &HashSet<&str>,
) -> Changed {
    let mut new = Vec::new();
    let mut same = 0;
    let mut said = HashSet::new();
    for old in saved {
        let key = (old.clip_id.clone(), old.sound_id.clone());
        let is_covered = |id: &String| covered.contains(id.as_str());
        if old.is_said() || found.get(&key) == Some(old) {
            same += 1;
            said.insert(key);
        } else if !found.contains_key(&key)
            && old.together
            && is_covered(&old.clip_id)
            && is_covered(&old.sound_id)
        {
            new.push(Pair {
                together: false,
                offset_s: None,
                source: "sound".into(),
                value: json!({}),
                ..old.clone()
            });
        }
    }
    let kept = found.into_iter().filter(|(key, _)| !said.contains(key));
    new.extend(kept.map(|(_, pair)| pair));
    Changed { new, same }
}
