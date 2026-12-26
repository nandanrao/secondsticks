//! How far apart the devices' clocks are on each shoot day, by voting (plan §5.3).
//!
//! Camera and recorder are usually started within seconds of each other. So for the right offset, many
//! recordings line up with a clip; for a wrong one, only a few do by chance.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::proxies::rules::Role;
use crate::utils::annotations::shapes::Probe;
use crate::utils::facts::rational;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Starts this close together count as agreeing.
const WINDOW_S: f64 = 10.0;
/// A vote is clear with at least this many agreeing, and at least twice as many as the next best.
const ENOUGH: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Clock {
    /// Date and time, as seconds.
    Date(f64),
    /// Time of day only. `day` is how long this timecode takes to come round again.
    Timecode { at: f64, day: f64 },
}

/// When a file was started, by its own device's clock.
pub fn started(probe: &Probe, role: Role) -> Option<Clock> {
    if role != Role::StandIn {
        let at: jiff::civil::DateTime = probe.recorded_at.as_ref()?.parse().ok()?;
        let since = at.duration_since(jiff::civil::date(1970, 1, 1).at(0, 0, 0, 0));
        return Some(Clock::Date(since.as_secs_f64()));
    }
    let video = probe.video.as_ref()?;
    timecode(video.timecode.as_ref()?, rational(&video.fps)?)
}

/// Timecode counts frames, so at 23.976 fps an hour of it takes 3.6 s longer than an hour. Drop-frame
/// timecode (`;`) skips numbers to stay with real time.
fn timecode(text: &str, fps: f64) -> Option<Clock> {
    let parts: Vec<f64> = text
        .split([':', ';'])
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [h, m, s, frame] = parts[..] else {
        return None;
    };
    let stretch = if text.contains(';') {
        1.0
    } else {
        fps.round() / fps
    };
    Some(Clock::Timecode {
        at: (h * 3600.0 + m * 60.0 + s) * stretch + frame / fps,
        day: 86400.0 * stretch,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Vote {
    pub offset_s: f64,
    pub agreed: usize,
    pub of: usize,
    pub runner_up: usize,
}

impl Vote {
    fn is_clear(&self) -> bool {
        self.agreed >= ENOUGH && self.agreed >= 2 * self.runner_up
    }
}

/// One device's starts against the camera's, all in seconds. `day` is set when the camera's clock comes
/// round again at midnight.
fn vote(camera: &[f64], recorder: &[f64], day: Option<f64>) -> Option<Vote> {
    let mut gaps: Vec<(f64, usize, usize)> = Vec::new();
    for (r, recorded) in recorder.iter().enumerate() {
        for (c, filmed) in camera.iter().enumerate() {
            gaps.push((fold(filmed - recorded, day), r, c));
        }
    }
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(day) = day {
        let across: Vec<_> = gaps.iter().map(|(gap, r, c)| (gap + day, *r, *c)).collect();
        gaps.extend(
            across
                .into_iter()
                .take_while(|g| g.0 <= day / 2.0 + WINDOW_S),
        );
    }
    let windows: Vec<&[(f64, usize, usize)]> = (0..gaps.len())
        .map(|i| {
            let length = gaps[i..].partition_point(|g| g.0 <= gaps[i].0 + WINDOW_S);
            &gaps[i..i + length]
        })
        .collect();
    let width = |w: &[(f64, usize, usize)]| w[w.len() - 1].0 - w[0].0;
    let best = windows
        .iter()
        .max_by(|a, b| pairs(a).cmp(&pairs(b)).then(width(b).total_cmp(&width(a))))?;
    let middle = best[best.len() / 2].0;
    let runner_up = windows
        .iter()
        .filter(|w| w.iter().all(|g| fold(g.0 - middle, day).abs() > WINDOW_S))
        .map(|w| pairs(w))
        .max()
        .unwrap_or(0);
    let direct: Vec<f64> = best
        .iter()
        .map(|(_, r, c)| camera[*c] - recorder[*r])
        .collect();
    Some(Vote {
        offset_s: most_common_lap(direct, day),
        agreed: pairs(best),
        of: recorder.len(),
        runner_up,
    })
}

/// The middle of the gaps as they are, not folded, so that adding it to the recorder's clock gives the
/// camera's without any going round. If midnight fell during the day, the side with more files wins.
fn most_common_lap(mut gaps: Vec<f64>, day: Option<f64>) -> f64 {
    gaps.sort_by(f64::total_cmp);
    let middle = gaps[gaps.len() / 2];
    let lap = day.unwrap_or(f64::INFINITY) / 2.0;
    gaps.retain(|g| (g - middle).abs() < lap);
    gaps[gaps.len() / 2]
}

/// One clip can vouch for only one recording, and the other way round.
fn pairs(window: &[(f64, usize, usize)]) -> usize {
    let recordings: BTreeSet<usize> = window.iter().map(|g| g.1).collect();
    let clips: BTreeSet<usize> = window.iter().map(|g| g.2).collect();
    recordings.len().min(clips.len())
}

/// The shortest way round the clock.
pub fn fold(gap: f64, day: Option<f64>) -> f64 {
    day.map_or(gap, |day| (gap + day / 2.0).rem_euclid(day) - day / 2.0)
}

/// One file's part in the vote.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub day: String,
    pub device: String,
    pub is_camera: bool,
    pub at: Option<Clock>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceClock {
    pub day: String,
    pub device: String,
    pub offset_s: Option<f64>,
    pub source: &'static str,
    pub value: Value,
}

/// The starts of one day's reference camera, on one kind of clock.
struct Reference {
    device: String,
    starts: Vec<f64>,
    day_length: Option<f64>,
}

impl Reference {
    fn clock_name(&self) -> &'static str {
        if self.day_length.is_some() {
            "timecode"
        } else {
            "date"
        }
    }
}

struct Unsettled {
    day: String,
    device: String,
    recorder: Vec<f64>,
    vote: Vote,
}

/// Every device on every day, in order of day and device.
pub fn device_clocks(starts: &[Start]) -> Vec<DeviceClock> {
    let mut days: BTreeMap<&str, BTreeMap<&str, Vec<&Start>>> = BTreeMap::new();
    for start in starts {
        let devices = days.entry(&start.day).or_default();
        devices.entry(&start.device).or_default().push(start);
    }

    let mut found: Vec<DeviceClock> = Vec::new();
    let mut references: BTreeMap<&str, Reference> = BTreeMap::new();
    let mut unsettled: Vec<Unsettled> = Vec::new();
    for (day, devices) in &days {
        let reference = reference(devices);
        for (device, files) in devices {
            let mut row = |offset_s: Option<f64>, source, value| {
                found.push(DeviceClock {
                    day: day.to_string(),
                    device: device.to_string(),
                    offset_s: offset_s.map(|o| (o * 10.0).round() / 10.0),
                    source,
                    value,
                });
            };
            let Some(reference) = &reference else {
                match files.iter().any(|f| f.at.is_some()) {
                    true => row(None, "no camera", json!({})),
                    false => row(None, "no clock", json!({})),
                }
                continue;
            };
            if *device == reference.device {
                row(Some(0.0), "reference", json!({}));
                continue;
            }
            let recorder = seconds(files, reference.day_length);
            let Some(vote) = vote(&reference.starts, &recorder, reference.day_length) else {
                row(None, "no clock", json!({}));
                continue;
            };
            if vote.is_clear() {
                row(
                    Some(vote.offset_s),
                    "start-time vote",
                    describe(&vote, reference),
                );
            } else {
                let (day, device) = (day.to_string(), device.to_string());
                unsettled.push(Unsettled {
                    day,
                    device,
                    recorder,
                    vote,
                });
            }
        }
        if let Some(reference) = reference {
            references.insert(day, reference);
        }
    }
    let settled = found.clone();
    found.extend(
        unsettled
            .iter()
            .map(|u| from_nearest_day(u, &settled, &references)),
    );
    found.sort_by(|a, b| (&a.day, &a.device).cmp(&(&b.day, &b.device)));
    found
}

/// The first camera by name that has a clock.
fn reference(devices: &BTreeMap<&str, Vec<&Start>>) -> Option<Reference> {
    devices.iter().find_map(|(device, files)| {
        let clips: Vec<&Start> = files.iter().copied().filter(|f| f.is_camera).collect();
        // Originals and stand-in proxies carry different clocks, so use whichever there is more of.
        let by_timecode = |s: &&&Start| matches!(s.at, Some(Clock::Timecode { .. }));
        let by_date = |s: &&&Start| matches!(s.at, Some(Clock::Date(_)));
        let use_timecode =
            clips.iter().filter(by_timecode).count() > clips.iter().filter(by_date).count();
        let mut day_length = None;
        let starts: Vec<f64> = clips
            .iter()
            .filter_map(|clip| match clip.at? {
                Clock::Timecode { at, day } if use_timecode => {
                    day_length = Some(day);
                    Some(at)
                }
                Clock::Date(at) if !use_timecode => Some(at),
                _ => None,
            })
            .collect();
        (!starts.is_empty()).then(|| Reference {
            device: device.to_string(),
            starts: distinct(starts),
            day_length,
        })
    })
}

/// A device's starts, on the same footing as the reference. Against a timecode, they count from the
/// midnight before the first of them.
fn seconds(files: &[&Start], day_length: Option<f64>) -> Vec<f64> {
    let dated = files.iter().filter_map(|f| match f.at? {
        Clock::Date(at) => Some(at),
        Clock::Timecode { .. } => None,
    });
    let starts = distinct(dated.collect());
    let midnight = match (day_length, starts.first()) {
        (Some(_), Some(first)) => (first / 86400.0).floor() * 86400.0,
        _ => 0.0,
    };
    starts.into_iter().map(|at| at - midnight).collect()
}

/// A recorder that writes each track to its own file starts them all at once.
fn distinct(mut starts: Vec<f64>) -> Vec<f64> {
    starts.sort_by(f64::total_cmp);
    starts.dedup();
    starts
}

fn describe(vote: &Vote, reference: &Reference) -> Value {
    json!({"agreed": vote.agreed, "of": vote.of, "runner_up": vote.runner_up, "camera_clock": reference.clock_name()})
}

/// Borrow the same device's offset from its nearest clear day, unless this day's own files speak against
/// it: clocks are sometimes set again between days.
fn from_nearest_day(
    unsettled: &Unsettled,
    settled: &[DeviceClock],
    references: &BTreeMap<&str, Reference>,
) -> DeviceClock {
    let here = &references[unsettled.day.as_str()];
    let nearest = settled
        .iter()
        .filter(|s| s.device == unsettled.device && s.source == "start-time vote")
        .filter(|s| {
            let there = &references[s.day.as_str()];
            there.device == here.device && there.clock_name() == here.clock_name()
        })
        .filter_map(|s| Some((days_apart(&s.day, &unsettled.day)?, s)))
        .min_by_key(|(apart, _)| *apart);

    let mut value = describe(&unsettled.vote, here);
    let mut row = DeviceClock {
        day: unsettled.day.clone(),
        device: unsettled.device.clone(),
        offset_s: None,
        source: "start-time vote",
        value: Value::Null,
    };
    if let Some((offset, day)) = nearest.and_then(|(_, s)| Some((s.offset_s?, &s.day))) {
        let agreed = agreeing(&here.starts, &unsettled.recorder, offset, here.day_length);
        value["nearest_day"] = json!({"day": day, "offset_s": offset, "agreed": agreed});
        if agreed > 0 && agreed * 2 >= unsettled.vote.agreed {
            row.offset_s = Some(offset);
            row.source = "nearest day";
        }
    }
    row.value = value;
    row
}

fn agreeing(camera: &[f64], recorder: &[f64], offset: f64, day: Option<f64>) -> usize {
    let near = |r: &&f64| {
        camera
            .iter()
            .any(|c| fold(c - *r - offset, day).abs() <= WINDOW_S)
    };
    recorder.iter().filter(near).count()
}

/// `R2 DAY 19` and `R2 DAY 21` are two apart; `R1 DAY 19` is not comparable with either.
fn days_apart(a: &str, b: &str) -> Option<u64> {
    let split = |day: &str| -> Option<(String, u64)> {
        let name = day.trim_end_matches(|c: char| c.is_ascii_digit());
        Some((name.to_string(), day[name.len()..].parse().ok()?))
    };
    let ((name_a, a), (name_b, b)) = (split(a)?, split(b)?);
    (name_a == name_b).then(|| a.abs_diff(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: f64 = 3600.0;
    /// Uneven gaps, as on a real day, so wrong offsets do not line up.
    const TAKES: [f64; 9] = [
        0.0, 310.0, 505.0, 1190.0, 1333.0, 2710.0, 3088.0, 4999.0, 5321.0,
    ];

    fn camera(day: &str, at: Option<Clock>) -> Start {
        Start {
            day: day.into(),
            device: "Camera A".into(),
            is_camera: true,
            at,
        }
    }

    fn recorder(day: &str, device: &str, at: Option<f64>) -> Start {
        let at = at.map(Clock::Date);
        Start {
            day: day.into(),
            device: device.into(),
            is_camera: false,
            at,
        }
    }

    fn shoot(day: &str, takes: &[f64], offset: impl Fn(usize) -> f64) -> Vec<Start> {
        let clips = takes
            .iter()
            .map(|t| camera(day, Some(Clock::Date(100_000.0 + t))));
        let sound = takes.iter().enumerate();
        let sound = sound
            .map(|(i, t)| recorder(day, "F3", Some(100_000.0 + t - offset(i) + (i % 3) as f64)));
        clips.chain(sound).collect()
    }

    fn of<'a>(rows: &'a [DeviceClock], day: &str, device: &str) -> &'a DeviceClock {
        rows.iter()
            .find(|r| r.day == day && r.device == device)
            .unwrap()
    }

    #[test]
    fn finds_the_offset_most_starts_agree_on() {
        let rows = device_clocks(&shoot("1", &TAKES, |_| 4.0 * HOUR));
        let f3 = of(&rows, "1", "F3");
        assert!((f3.offset_s.unwrap() - 4.0 * HOUR).abs() <= 2.0, "{f3:?}");
        assert_eq!(f3.source, "start-time vote");
        assert_eq!(
            (&f3.value["agreed"], &f3.value["of"]),
            (&json!(9), &json!(9))
        );
        assert_eq!(of(&rows, "1", "Camera A").offset_s, Some(0.0));
    }

    #[test]
    fn a_clock_changed_halfway_is_not_given_one_offset() {
        let rows = device_clocks(&shoot("1", &TAKES, |i| if i < 4 { 100.0 } else { 5000.0 }));
        assert_eq!(of(&rows, "1", "F3").offset_s, None);
    }

    #[test]
    fn too_few_clips_borrow_from_the_nearest_day_that_agrees() {
        let mut starts = shoot("DAY 1", &TAKES, |_| 900.0);
        starts.extend(shoot("DAY 4", &TAKES, |_| 77.0));
        starts.extend(shoot("DAY 5", &TAKES[..2], |_| 77.0));
        let rows = device_clocks(&starts);
        let borrowed = of(&rows, "DAY 5", "F3");
        assert_eq!(borrowed.source, "nearest day");
        assert_eq!(borrowed.offset_s, of(&rows, "DAY 4", "F3").offset_s);
        assert_eq!(borrowed.value["nearest_day"]["day"], "DAY 4");
    }

    #[test]
    fn a_nearby_day_is_not_borrowed_when_the_files_speak_against_it() {
        let mut starts = shoot("DAY 4", &TAKES, |_| 77.0);
        starts.extend(shoot("DAY 5", &TAKES[..2], |_| 9000.0));
        assert_eq!(of(&device_clocks(&starts), "DAY 5", "F3").offset_s, None);
    }

    #[test]
    fn a_device_without_a_clock_is_listed_without_an_offset() {
        let mut starts = shoot("1", &TAKES, |_| 0.0);
        starts.push(recorder("1", "LAV 1", None));
        let rows = device_clocks(&starts);
        assert_eq!(
            (
                of(&rows, "1", "LAV 1").offset_s,
                of(&rows, "1", "LAV 1").source
            ),
            (None, "no clock")
        );
    }

    #[test]
    fn a_day_without_a_camera_has_nothing_to_compare_with() {
        let rows = device_clocks(&[recorder("1", "F3", Some(5.0))]);
        assert_eq!((rows[0].offset_s, rows[0].source), (None, "no camera"));
    }

    #[test]
    fn dates_carry_a_night_shoot_past_midnight() {
        let rows = device_clocks(&shoot("1", &TAKES.map(|t| t + 85_000.0), |_| 3.0 * HOUR));
        assert!((of(&rows, "1", "F3").offset_s.unwrap() - 3.0 * HOUR).abs() <= 2.0);
    }

    #[test]
    fn timecode_comes_round_again_at_midnight() {
        let day = 86400.0;
        let evening = 23.8 * HOUR;
        let mut starts = Vec::new();
        for t in TAKES {
            let at = (evening + t).rem_euclid(day);
            starts.push(camera("1", Some(Clock::Timecode { at, day })));
            starts.push(recorder(
                "1",
                "F3",
                Some(20_000.0 * day + evening + t - 4.0 * HOUR),
            ));
        }
        let rows = device_clocks(&starts);
        // Most of the clips are after midnight, when the camera's clock reads a day less.
        assert_eq!(of(&rows, "1", "F3").offset_s, Some(4.0 * HOUR - day));
        assert_eq!(of(&rows, "1", "F3").value["agreed"], json!(9));
        assert_eq!(of(&rows, "1", "F3").value["camera_clock"], "timecode");
    }

    #[test]
    fn timecode_at_23_976_runs_slower_than_the_clock() {
        let Some(Clock::Timecode { at, day }) = timecode("01:00:00:12", 24000.0 / 1001.0) else {
            panic!("no timecode");
        };
        assert!((at - (3603.6 + 0.5005)).abs() < 1e-6, "{at}");
        assert!((day - 86486.4).abs() < 1e-6);
        let drop_frame = timecode("01:00:00;00", 30000.0 / 1001.0);
        assert_eq!(
            drop_frame,
            Some(Clock::Timecode {
                at: 3600.0,
                day: 86400.0
            })
        );
        assert_eq!(timecode("1:00", 24.0), None);
    }

    #[test]
    fn tracks_in_separate_files_count_once() {
        let mut starts = shoot("1", &TAKES, |_| 0.0);
        starts.extend(
            shoot("1", &TAKES, |_| 0.0)
                .into_iter()
                .filter(|s| !s.is_camera),
        );
        assert_eq!(of(&device_clocks(&starts), "1", "F3").value["of"], json!(9));
    }

    #[test]
    fn rounds_are_not_neighbours() {
        assert_eq!(days_apart("R2 DAY 19", "R2 DAY 21"), Some(2));
        assert_eq!(days_apart("R1 DAY 19", "R2 DAY 19"), None);
        assert_eq!(days_apart("monday", "tuesday"), None);
    }
}
