//! Making the small copy of the sound that is sent: 16 kHz, mono, FLAC.

use crate::utils::annotations::shapes::Probe;
use crate::utils::ffprobe;
use anyhow::{bail, ensure, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The loudest moment is turned down to this, so that nothing is distorted. Recorders that save 32-bit float
/// often go far above full scale, and so can several tracks added together.
const LOUDEST_DB: f64 = -1.0;
/// ffmpeg can say it worked after writing only part of a file (plan §6.6).
const ONE_FRAME_S: f64 = 1.0 / 24.0;
/// Never louder than this: nothing was plugged in. Models make up words for such files.
const SILENT_DB: f64 = -80.0;

/// Mix every track of `source` into one small file in `folder`. `None` if it is silent from start to end.
pub fn small_copy(source: &Path, probe: &Probe, folder: &Path) -> Result<Option<PathBuf>> {
    let mixed = folder.join("mixed.wav");
    let small = folder.join("small.flac");
    let said = ffmpeg(
        Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-y", "-v", "info", "-i"])
            .arg(source)
            .args(["-filter_complex", &mix(probe), "-map", "[out]"])
            .args(["-c:a", "pcm_f32le"])
            .arg(&mixed),
    )?;
    let peak = peak_db(&said)?;
    let gain = (LOUDEST_DB - peak).min(0.0);
    ffmpeg(
        Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-i"])
            .arg(&mixed)
            .args(["-af", &format!("volume={gain:.2}dB:precision=double")])
            .args(["-c:a", "flac", "-sample_fmt", "s16"])
            .arg(&small),
    )?;
    let expected = sound_length(probe);
    let output = ffprobe::output(&small)?;
    let length = seconds(&output["format"]["duration"]).context("the copy has no length")?;
    ensure!(
        (length - expected).abs() <= ONE_FRAME_S,
        "its sound is {expected:.3} s long, but only {length:.3} s could be copied; it may be damaged"
    );
    Ok((peak > SILENT_DB).then_some(small))
}

/// Every channel added together. Naming them stops ffmpeg from taking six microphones for surround sound,
/// and dropping the one it thinks is a subwoofer.
fn mix(probe: &Probe) -> String {
    let count = probe.audio.len();
    let tracks: Vec<String> = probe
        .audio
        .iter()
        .enumerate()
        .map(|(i, track)| {
            let channels: Vec<String> = (0..track.channels).map(|c| format!("c{c}")).collect();
            format!("[0:a:{i}]pan=mono|c0={}[t{i}];", channels.join("+"))
        })
        .collect();
    let names: String = (0..count).map(|i| format!("[t{i}]")).collect();
    format!(
        "{}{names}amix=inputs={count}:normalize=0,aresample=16000,\
         astats=measure_perchannel=none:measure_overall=Peak_level[out]",
        tracks.concat()
    )
}

fn peak_db(said: &str) -> Result<f64> {
    let peak = said
        .lines()
        .rev()
        .find_map(|l| {
            l.split_once("Peak level dB: ")
                .map(|(_, value)| value.trim())
        })
        .context("ffmpeg did not say how loud it is")?;
    match peak {
        "-inf" => Ok(f64::NEG_INFINITY),
        peak => peak
            .parse()
            .with_context(|| format!("a loudness of {peak}")),
    }
}

/// The sound can be a little shorter than the picture.
fn sound_length(probe: &Probe) -> f64 {
    let streams = probe.ffprobe["streams"].as_array();
    let tracks = streams.into_iter().flatten();
    tracks
        .filter(|s| s["codec_type"] == "audio")
        .filter_map(|s| seconds(&s["duration"]))
        .reduce(f64::max)
        .unwrap_or(probe.duration_s)
}

fn seconds(value: &serde_json::Value) -> Option<f64> {
    value.as_str()?.parse().ok()
}

fn ffmpeg(command: &mut Command) -> Result<String> {
    let out = command.output().context("running ffmpeg")?;
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        bail!(
            "ffmpeg cannot copy its sound: {}",
            said.lines().last().unwrap_or("no reason given")
        );
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::facts;

    fn make(folder: &Path, name: &str, args: &[&str]) -> (PathBuf, Probe) {
        let path = folder.join(name);
        ffmpeg(
            Command::new("ffmpeg")
                .args(["-v", "error", "-y"])
                .args(args)
                .arg(&path),
        )
        .unwrap();
        let probe = facts::probe(ffprobe::output(&path).unwrap()).unwrap();
        (path, probe)
    }

    fn loudest(path: &Path) -> f64 {
        let filter = "astats=measure_perchannel=none:measure_overall=Peak_level";
        let mut command = Command::new("ffmpeg");
        command.args(["-hide_banner", "-i"]).arg(path);
        command.args(["-af", filter, "-f", "null", "-"]);
        peak_db(&ffmpeg(&mut command).unwrap()).unwrap()
    }

    #[test]
    fn sound_above_full_scale_is_turned_down() {
        let dir = tempfile::tempdir().unwrap();
        let tone = "aevalsrc=8*sin(440*2*PI*t):d=1:s=48000";
        let args = ["-f", "lavfi", "-i", tone, "-c:a", "pcm_f32le"];
        let (path, probe) = make(dir.path(), "loud.wav", &args);
        assert!(loudest(&path) > 17.0);
        let copy = small_copy(&path, &probe, dir.path()).unwrap().unwrap();
        assert!((loudest(&copy) - LOUDEST_DB).abs() < 0.2);
    }

    #[test]
    fn a_microphone_on_any_channel_is_heard() {
        let dir = tempfile::tempdir().unwrap();
        for speaking in 0..6 {
            let channels: Vec<&str> = (0..6)
                .map(|c| {
                    if c == speaking {
                        "0.5*sin(440*2*PI*t)"
                    } else {
                        "0"
                    }
                })
                .collect();
            let source = format!("aevalsrc={}:d=1:s=48000", channels.join("|"));
            let args = ["-f", "lavfi", "-i", &source, "-c:a", "pcm_s24le"];
            let (path, probe) = make(dir.path(), "six.wav", &args);
            assert_eq!(probe.audio[0].channels, 6);
            let copy = small_copy(&path, &probe, dir.path()).unwrap().unwrap();
            assert!(loudest(&copy) > -7.0, "channel {speaking}");
        }
    }

    #[test]
    fn silence_is_not_sent_and_a_short_copy_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let args = ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono:d=1"];
        let (path, mut probe) = make(dir.path(), "silent.wav", &args);
        assert_eq!(small_copy(&path, &probe, dir.path()).unwrap(), None);
        probe.ffprobe["streams"][0]["duration"] = serde_json::json!("2.0");
        assert!(small_copy(&path, &probe, dir.path()).is_err());
    }
}
