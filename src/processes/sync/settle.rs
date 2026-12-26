//! Choosing among matches that cannot all be true. A recording was made at one time only, and one recorder makes one
//! recording at a time.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

/// Tracks of one recording start together, give or take this.
pub const TOGETHER_S: f64 = 2.0;

/// One file, as far as this needs to know it.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub seconds: f64,
    /// Files with the same number come from the same device.
    pub device: usize,
    /// When it started, by its own clock.
    pub started_s: Option<f64>,
}

/// A clip and a sound file that seem to belong together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match {
    pub clip: usize,
    pub sound: usize,
    pub offset_s: f64,
    /// How far to trust it, next to the others.
    pub strength: f64,
}

/// Whether two matches cannot both be true.
pub fn contradict(files: &[Recording], a: &Match, b: &Match) -> bool {
    let (clip_a, clip_b) = (&files[a.clip], &files[b.clip]);
    let (sound_a, sound_b) = (&files[a.sound], &files[b.sound]);
    if a.sound == b.sound && a.clip != b.clip && clip_a.device == clip_b.device {
        if let (Some(x), Some(y)) = (clip_a.started_s, clip_b.started_s) {
            return ((x + a.offset_s) - (y + b.offset_s)).abs() > TOGETHER_S;
        }
        let covered = |m: &Match, clip: &Recording| (-m.offset_s, clip.seconds - m.offset_s);
        return shared(covered(a, clip_a), covered(b, clip_b)) > TOGETHER_S;
    }
    if a.clip == b.clip && a.sound != b.sound && sound_a.device == sound_b.device {
        let covered = |m: &Match, sound: &Recording| (m.offset_s, m.offset_s + sound.seconds);
        return (a.offset_s - b.offset_s).abs() > TOGETHER_S
            && shared(covered(a, sound_a), covered(b, sound_b)) > TOGETHER_S;
    }
    false
}

/// Where a file already matched with one clip must lie in another clip of the same camera.
pub fn elsewhere(files: &[Recording], known: &Match, clip: usize) -> Option<f64> {
    let (from, to) = (&files[known.clip], &files[clip]);
    if from.device != to.device {
        return None;
    }
    Some(known.offset_s + from.started_s? - to.started_s?)
}

fn shared(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.1.min(b.1) - a.0.max(b.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(device: usize, seconds: f64, started_s: Option<f64>) -> Recording {
        Recording {
            seconds,
            device,
            started_s,
        }
    }

    /// Each match is a clip, a sound file and an offset.
    fn clash(files: &[Recording], a: (usize, usize, f64), b: (usize, usize, f64)) -> bool {
        let one = |(clip, sound, offset_s)| Match {
            clip,
            sound,
            offset_s,
            strength: 1.0,
        };
        assert_eq!(
            contradict(files, &one(a), &one(b)),
            contradict(files, &one(b), &one(a))
        );
        contradict(files, &one(a), &one(b))
    }

    #[test]
    fn a_recording_was_made_at_one_time() {
        let files = [
            file(0, 60.0, Some(1000.0)),
            file(0, 60.0, Some(2000.0)),
            file(1, 5000.0, None),
        ];
        // One long recording holds both clips.
        assert!(!clash(&files, (0, 2, -100.0), (1, 2, -1100.0)));
        assert!(clash(&files, (0, 2, -100.0), (1, 2, -400.0)));
        let where_else = Match {
            clip: 0,
            sound: 2,
            offset_s: -100.0,
            strength: 1.0,
        };
        assert_eq!(elsewhere(&files, &where_else, 1), Some(-1100.0));
    }

    #[test]
    fn without_clocks_two_clips_cannot_share_the_same_part() {
        let files = [
            file(0, 60.0, None),
            file(0, 60.0, None),
            file(1, 500.0, None),
        ];
        assert!(clash(&files, (0, 2, -100.0), (1, 2, -130.0)));
        assert!(!clash(&files, (0, 2, -100.0), (1, 2, -200.0)));
    }

    #[test]
    fn a_recorder_makes_one_recording_at_a_time_but_it_can_have_several_tracks() {
        let files = [
            file(0, 60.0, None),
            file(1, 50.0, None),
            file(1, 50.0, None),
            file(2, 50.0, None),
        ];
        assert!(!clash(&files, (0, 1, 3.0), (0, 2, 3.0)));
        assert!(!clash(&files, (0, 1, 3.0), (0, 3, 9.0)));
        assert!(clash(&files, (0, 1, 3.0), (0, 2, 20.0)));
        assert!(!clash(&files, (0, 1, -48.0), (0, 2, 5.0)));
    }
}
