//! Which frames of a clip to look at. Frames are always named by number, never by seconds.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

/// Frames in a second, from `24000/1001`.
pub fn per_second(fps: &str) -> Option<f64> {
    let (frames, seconds) = fps.split_once('/')?;
    let rate = frames.parse::<f64>().ok()? / seconds.parse::<f64>().ok()?;
    (rate.is_finite() && rate > 0.0).then_some(rate)
}

/// One frame for each `every_s` seconds between two times, within the clip.
pub fn between(start_s: f64, end_s: f64, every_s: f64, fps: f64, frames: u64) -> Vec<u64> {
    let step = ((every_s * fps).round() as usize).max(1);
    let first = (start_s.max(0.0) * fps).round() as u64;
    let last = ((end_s * fps).round() as u64).min(frames.saturating_sub(1));
    (first..=last).step_by(step).collect()
}

/// Frames in ffmpeg's words, counted from `first`. `frames` must be in order.
pub fn choose(frames: &[u64], first: u64) -> String {
    let mut parts = Vec::new();
    let mut rest = frames;
    while let [a, others @ ..] = rest {
        let from = a - first;
        let Some(b) = others.first() else {
            parts.push(format!("eq(n,{from})"));
            break;
        };
        let step = b - a;
        let steady = rest.windows(2).take_while(|w| w[1] - w[0] == step).count();
        let to = rest[steady] - first;
        parts.push(format!("between(n,{from},{to})*not(mod(n-{from},{step}))"));
        rest = &rest[steady + 1..];
    }
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_one_frame_a_second_and_stays_in_the_clip() {
        let fps = per_second("24000/1001").unwrap();
        assert_eq!(between(0.0, 99.0, 1.0, fps, 60), [0, 24, 48]);
        assert_eq!(between(-2.0, 0.1, 0.0, 24.0, 60), [0, 1, 2]);
        assert!(per_second("0/0").is_none());
    }

    #[test]
    fn puts_steady_runs_together() {
        assert_eq!(
            choose(&[10, 20, 30], 10),
            "between(n,0,20)*not(mod(n-0,10))"
        );
        assert_eq!(choose(&[5], 0), "eq(n,5)");
        assert_eq!(
            choose(&[1, 2, 9], 0),
            "between(n,1,2)*not(mod(n-1,1))+eq(n,9)"
        );
    }
}
