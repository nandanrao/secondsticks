//! Putting every microphone in a file together.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::{AudioFacts, Probe};
use serde_json::Value;

/// The start of an ffmpeg filter that adds every channel of every track. Naming the channels stops ffmpeg from
/// taking six microphones for surround sound, and dropping the one it thinks is a subwoofer.
pub fn mix(tracks: &[AudioFacts]) -> String {
    let count = tracks.len();
    let one = |(i, track): (usize, &AudioFacts)| {
        let channels: Vec<String> = (0..track.channels).map(|c| format!("c{c}")).collect();
        format!("[0:a:{i}]pan=mono|c0={}[t{i}];", channels.join("+"))
    };
    let each: String = tracks.iter().enumerate().map(one).collect();
    let names: String = (0..count).map(|i| format!("[t{i}]")).collect();
    format!("{each}{names}amix=inputs={count}:normalize=0")
}

/// How long its sound is, which can be a little shorter than its picture.
pub fn length_s(probe: &Probe) -> f64 {
    let streams = probe.ffprobe["streams"].as_array();
    let tracks = streams.into_iter().flatten();
    tracks
        .filter(|s| s["codec_type"] == "audio")
        .filter_map(|s| seconds(&s["duration"]))
        .reduce(f64::max)
        .unwrap_or(probe.duration_s)
}

/// ffprobe writes numbers as text.
pub fn seconds(value: &Value) -> Option<f64> {
    value.as_str()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_every_channel_of_every_track() {
        let track = |channels| AudioFacts {
            sample_rate: 48000,
            channels,
            codec: String::new(),
        };
        assert_eq!(
            mix(&[track(2), track(1)]),
            "[0:a:0]pan=mono|c0=c0+c1[t0];[0:a:1]pan=mono|c0=c0[t1];[t0][t1]amix=inputs=2:normalize=0"
        );
    }
}
