//! Finding where one recording lies inside another, from the sound itself (plan §9.5).
//!
//! Phase correlation over the band of speech: every frequency counts the same, so loudness and the character of
//! each microphone do not matter. Two recordings of one moment give a single sharp peak; two takes of the same lines
//! do not, because no one says a line twice in exactly the same way.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::ops::RangeInclusive;
use std::sync::Arc;

pub const RATE: f64 = 4000.0;
const LOW_HZ: f64 = 150.0;
const HIGH_HZ: f64 = 1800.0;
/// The best peak's own shoulders, left out when looking for the next best.
const SHOULDER_S: f64 = 0.05;

/// The best place for one recording in another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// How far into the first the second starts. Negative if the second started earlier.
    pub offset_s: f64,
    /// How far the peak stands above the rest, in units of the usual height.
    pub height: f64,
    /// Against the next best place.
    pub clear_of_next: f64,
}

/// A recording ready to be compared, for one size of transform.
pub struct Prepared {
    spectrum: Vec<Complex<f32>>,
    seconds: f64,
}

/// Compares recordings whose lengths together fit in one size.
pub struct Matcher {
    planner: RealFftPlanner<f32>,
    size: usize,
    forward: Arc<dyn RealToComplex<f32>>,
}

/// The size of transform needed for two recordings of these lengths.
pub fn size_for(a: usize, b: usize) -> usize {
    (a + b).max(2).next_power_of_two()
}

impl Matcher {
    pub fn new(size: usize) -> Matcher {
        let mut planner = RealFftPlanner::new();
        let forward = planner.plan_fft_forward(size);
        Matcher {
            planner,
            size,
            forward,
        }
    }

    pub fn prepare(&self, samples: &[f32]) -> Prepared {
        let mut input = vec![0.0; self.size];
        input[..samples.len()].copy_from_slice(samples);
        let mut spectrum = self.forward.make_output_vec();
        self.forward
            .process(&mut input, &mut spectrum)
            .expect("both buffers were made for this size");
        Prepared {
            spectrum,
            seconds: samples.len() as f64 / RATE,
        }
    }

    /// The best place for `b` in `a` with an offset in `within`, where they overlap by at least a second.
    pub fn fit(&mut self, a: &Prepared, b: &Prepared, within: RangeInclusive<f64>) -> Option<Fit> {
        let bin_hz = RATE / self.size as f64;
        let band = (LOW_HZ / bin_hz) as usize..(HIGH_HZ / bin_hz) as usize;
        let backward = self.planner.plan_fft_inverse(self.size);
        let mut cross = backward.make_input_vec();
        for i in band {
            let product = a.spectrum[i] * b.spectrum[i].conj();
            let size = product.norm();
            if size > 1e-12 {
                cross[i] = product / size;
            }
        }
        let mut fits = backward.make_output_vec();
        backward.process(&mut cross, &mut fits).ok()?;

        let from = within.start().max(1.0 - b.seconds);
        let to = within.end().min(a.seconds - 1.0);
        let (from, to) = ((from * RATE).ceil() as i64, (to * RATE).floor() as i64);
        let size = self.size as i64;
        let at = |lag: i64| f64::from(fits[lag.rem_euclid(size) as usize].abs());
        let best = (from..=to).max_by(|x, y| at(*x).total_cmp(&at(*y)))?;
        let peak = at(best);
        let shoulder = (SHOULDER_S * RATE) as i64;
        let next = (from..=to)
            .filter(|lag| (lag - best).abs() > shoulder)
            .map(at)
            .fold(0.0, f64::max);
        let power: f64 = fits.iter().map(|v| f64::from(*v).powi(2)).sum();
        let usual = (power / self.size as f64).sqrt();
        (usual > 0.0 && next > 0.0).then_some(Fit {
            offset_s: best as f64 / RATE,
            height: peak / usual,
            clear_of_next: peak / next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYWHERE: RangeInclusive<f64> = f64::NEG_INFINITY..=f64::INFINITY;

    /// The same noise for the same seed.
    fn noise(mut seed: u64, count: usize) -> Vec<f32> {
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1 << 23) as f32 - 1.0
        };
        (0..count).map(|_| next()).collect()
    }

    fn fit(a: &[f32], b: &[f32], within: RangeInclusive<f64>) -> Fit {
        let mut matcher = Matcher::new(size_for(a.len(), b.len()));
        let (a, b) = (matcher.prepare(a), matcher.prepare(b));
        matcher.fit(&a, &b, within).unwrap()
    }

    #[test]
    fn finds_the_same_moment_in_two_noisy_recordings() {
        let room = noise(1, 80_000);
        let mix = |from: usize, seed, loud: f32| -> Vec<f32> {
            let own = noise(seed, 40_000);
            (0..40_000)
                .map(|i| room[from + i] * loud + own[i] * loud)
                .collect()
        };
        let (a, b) = (mix(0, 2, 1.0), mix(12_000, 3, 0.01));
        let found = fit(&a, &b, EVERYWHERE);
        assert_eq!(found.offset_s, 3.0);
        assert!(
            found.height > 20.0 && found.clear_of_next > 2.0,
            "{found:?}"
        );
        assert_eq!(fit(&b, &a, EVERYWHERE).offset_s, -3.0);
        assert!(fit(&a, &b, 5.0..=8.0).height < 8.0, "it is not there");
    }

    #[test]
    fn two_different_recordings_have_no_clear_place() {
        let found = fit(&noise(1, 40_000), &noise(2, 60_000), EVERYWHERE);
        assert!(found.height < 8.0 && found.clear_of_next < 1.5, "{found:?}");
    }
}
