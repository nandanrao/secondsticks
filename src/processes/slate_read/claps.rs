//! Finding claps in sound (plan §5.13, part 6). A clap starts at once, is brief, and has a lot of high sound.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::Clap;

const HIGH_PASS_HZ: f64 = 2000.0;
const ATTACK_S: f64 = 0.0003;
const RELEASE_S: f64 = 0.010;
/// The loudest moment within this time of a peak is the peak.
const APART_S: f64 = 0.080;
/// Quieter than this next to the loudest: not worth listing.
const FAINTEST: f64 = 0.05;
const AT_MOST: usize = 6;
/// A score from here up is taken for a clap.
const STRONG: f64 = 0.4;
/// A slate usually closes from this long before it is last seen or heard to this long after. The score halves with
/// each second outside. Measured on the first film.
const BEFORE_END_S: f64 = 2.0;
const AFTER_END_S: f64 = 0.5;

/// Possible claps, best first. Times are from the start of `samples`.
pub fn claps(samples: &[f32], rate: f64) -> Vec<Clap> {
    let high = high_pass(samples, rate);
    let envelope = envelope(&high, rate);
    let at = |s: f64| (s * rate) as usize;
    let loudest = envelope.iter().copied().fold(0.0, f64::max);
    let typical = median(&envelope).max(1e-9);
    if loudest <= 1e-7 {
        return vec![];
    }
    let mut found: Vec<Clap> = peaks(&envelope, at(APART_S), loudest * FAINTEST)
        .into_iter()
        .map(|peak| {
            let top = envelope[peak];
            let start = onset(&envelope, peak, at(0.010));
            let before = mean(&envelope, start.saturating_sub(at(0.100)), start);
            let after = mean(&envelope, peak + at(0.040), peak + at(0.090));
            let from = start.saturating_sub(at(0.002));
            let until = (start + at(0.015)).min(samples.len());
            let all = energy(samples[from..until].iter().map(|s| f64::from(*s)));
            let highs = energy(high[from..until].iter().copied());
            // Each from 0 to 1.
            let sudden = step(ratio_db(top, before), 10.0, 30.0);
            let brief = step(ratio_db(top, after), 4.0, 18.0);
            let bright = step(highs / all.max(1e-12), 0.05, 0.4);
            let stands_out = step(ratio_db(top, typical), 15.0, 40.0);
            let loud = step(ratio_db(top, loudest), -24.0, -3.0);
            let fast = 1.0 - step((peak - start) as f64 / rate, 0.002, 0.010);
            let parts = [sudden, brief, bright, stands_out, loud, fast];
            // The weakest quality counts most: speech fails at least one of them.
            let product: f64 = parts.iter().map(|p| p.max(0.02).ln()).sum();
            Clap {
                at_s: start as f64 / rate,
                score: (product / parts.len() as f64).exp(),
            }
        })
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    found.truncate(AT_MOST);
    found
}

/// The one that marks the take, for a slate last seen or heard at `end_s`. Later sticks replace earlier ones, so
/// those nearer the end count for more. `None` if no clap is strong.
pub fn marking(claps: &[Clap], end_s: f64) -> Option<f64> {
    let score = |clap: &Clap| {
        let outside = (end_s - BEFORE_END_S - clap.at_s).max(clap.at_s - end_s - AFTER_END_S);
        clap.score * 0.5_f64.powf(outside.max(0.0))
    };
    let best = claps.iter().max_by(|a, b| score(a).total_cmp(&score(b)))?;
    (score(best) >= STRONG).then_some(best.at_s)
}

/// A second-order high-pass filter, from the RBJ cookbook.
fn high_pass(samples: &[f32], rate: f64) -> Vec<f64> {
    let w = std::f64::consts::TAU * HIGH_PASS_HZ / rate;
    let (sin, cos) = w.sin_cos();
    let alpha = sin / std::f64::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    let (b0, b1) = ((1.0 + cos) / 2.0 / a0, -(1.0 + cos) / a0);
    let (a1, a2) = (-2.0 * cos / a0, (1.0 - alpha) / a0);
    let (mut z1, mut z2) = (0.0, 0.0);
    samples
        .iter()
        .map(|&x| {
            let x = f64::from(x);
            let y = b0 * x + z1;
            z1 = b1 * x - a1 * y + z2;
            z2 = b0 * x - a2 * y;
            y
        })
        .collect()
}

/// How loud it is at each moment: quick to rise, slow to fall.
fn envelope(samples: &[f64], rate: f64) -> Vec<f64> {
    let follow = |seconds: f64| 1.0 - (-1.0 / (seconds * rate)).exp();
    let (attack, release) = (follow(ATTACK_S), follow(RELEASE_S));
    let mut level = 0.0;
    samples
        .iter()
        .map(|x| {
            let x = x.abs();
            level += (x - level) * if x > level { attack } else { release };
            level
        })
        .collect()
}

/// Moments louder than everything within `apart` of them.
fn peaks(envelope: &[f64], apart: usize, least: f64) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for (i, level) in envelope.iter().enumerate().filter(|(_, l)| **l >= least) {
        match found.last_mut() {
            Some(last) if i - *last <= apart => {
                if *level > envelope[*last] {
                    *last = i;
                }
            }
            _ => found.push(i),
        }
    }
    found
}

/// Where the rise to `peak` began, looking back at most `reach`.
fn onset(envelope: &[f64], peak: usize, reach: usize) -> usize {
    let low = envelope[peak] * 0.1;
    let from = peak.saturating_sub(reach);
    let quiet = envelope[from..peak].iter().rposition(|l| *l < low);
    quiet.map_or(from, |i| from + i + 1)
}

fn energy(samples: impl Iterator<Item = f64>) -> f64 {
    samples.map(|s| s * s).sum()
}

fn mean(values: &[f64], from: usize, to: usize) -> f64 {
    let some = &values[from.min(values.len())..to.min(values.len())];
    some.iter().sum::<f64>() / some.len().max(1) as f64
}

fn median(values: &[f64]) -> f64 {
    let mut values: Vec<f64> = values.iter().copied().step_by(16).collect();
    let middle = values.len() / 2;
    if values.is_empty() {
        return 0.0;
    }
    *values.select_nth_unstable_by(middle, f64::total_cmp).1
}

fn ratio_db(a: f64, b: f64) -> f64 {
    20.0 * (a / b.max(1e-12)).log10()
}

/// 0 up to `low`, 1 from `high`, and in between a straight line.
fn step(value: f64, low: f64, high: f64) -> f64 {
    ((value - low) / (high - low)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;

    /// The same noise every time.
    fn noise(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0
    }

    /// Room noise and a low voice, with a clap at each sample in `at`.
    fn recording(at: &[(usize, f64)]) -> Vec<f32> {
        let mut seed = 7;
        (0..(4.0 * RATE) as usize)
            .map(|i| {
                let t = i as f64 / RATE;
                let voice =
                    (t * 220.0 * std::f64::consts::TAU).sin() * 0.2 * (t * 3.0).sin().max(0.0);
                let claps = at
                    .iter()
                    .filter(|(from, _)| i >= *from)
                    .map(|(from, loud)| loud * (-((i - from) as f64) / (0.008 * RATE)).exp());
                let claps: f64 = claps.sum();
                (voice + noise(&mut seed) * (0.001 + claps)) as f32
            })
            .collect()
    }

    #[test]
    fn finds_a_clap_at_the_moment_it_starts() {
        let found = claps(&recording(&[(96_000, 0.8)]), RATE);
        assert!((found[0].at_s - 2.0).abs() < 0.0005, "{:?}", found[0]);
        assert!(found[0].score > STRONG);
        assert_eq!(marking(&found, 2.0), Some(found[0].at_s));
    }

    #[test]
    fn second_sticks_are_the_ones_that_count() {
        let found = claps(&recording(&[(24_000, 0.8), (144_000, 0.7)]), RATE);
        assert!((marking(&found, 3.2).unwrap() - 3.0).abs() < 0.0005);
    }

    #[test]
    fn a_door_long_after_the_slate_is_not_its_clap() {
        let found = claps(&recording(&[(168_000, 0.8)]), RATE);
        assert_eq!(marking(&found, 0.5), None);
    }

    #[test]
    fn a_voice_or_silence_is_not_a_clap() {
        assert_eq!(marking(&claps(&recording(&[]), RATE), 2.0), None);
        assert!(claps(&vec![0.0; 48_000], RATE).is_empty());
        assert!(claps(&[], RATE).is_empty());
    }
}
