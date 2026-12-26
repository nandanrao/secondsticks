//! Turning what a model gives into phrases with times.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::Phrase;

/// A silence this long between two words starts a new phrase.
const PAUSE_S: f64 = 1.0;
/// Times may run over the end of the file by this much, for rounding.
const OVERRUN_S: f64 = 1.0;

/// A word, and where it is in the full text.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedWord {
    pub start: f64,
    pub end: f64,
    pub speaker: Option<String>,
    pub bytes: std::ops::Range<usize>,
}

/// Group words at pauses and changes of speaker. The text of each phrase is cut from the full text, so it keeps
/// its punctuation.
pub fn group(text: &str, words: &[TimedWord]) -> Result<Vec<Phrase>, String> {
    let same_phrase =
        |a: &TimedWord, b: &TimedWord| a.speaker == b.speaker && b.start - a.end < PAUSE_S;
    words
        .chunk_by(same_phrase)
        .map(|phrase| {
            let (first, last) = (&phrase[0], &phrase[phrase.len() - 1]);
            let range = first.bytes.start..last.bytes.end;
            let said = text
                .get(range.clone())
                .ok_or_else(|| format!("a word is at {range:?}, outside the text"))?;
            Ok(Phrase {
                start: first.start,
                end: last.end,
                speaker: first.speaker.clone(),
                text: said.trim().to_string(),
            })
        })
        .collect()
}

/// `1:02.5` or `1:02:03.5`, in seconds.
pub fn clock_time(text: &str) -> Result<f64, String> {
    let wrong = || format!("`{text}` is not a time such as 01:02.5");
    let parts: Vec<&str> = text.trim().split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return Err(wrong());
    }
    parts.iter().enumerate().try_fold(0.0, |total, (i, part)| {
        let is_plain = part.chars().all(|c| c.is_ascii_digit() || c == '.');
        let value: f64 = part.parse().map_err(|_| wrong())?;
        if !is_plain || (i > 0 && value >= 60.0) {
            return Err(wrong());
        }
        Ok(total * 60.0 + value)
    })
}

/// A model can make up times. One that is backwards or past the end of the file shows it did.
pub fn check_times(
    times: impl IntoIterator<Item = (f64, f64)>,
    duration_s: f64,
) -> Result<(), String> {
    for (start, end) in times {
        if !(0.0 <= start && start <= end && end <= duration_s + OVERRUN_S) {
            return Err(format!(
                "it gave the times {start:.1}–{end:.1} s in a file of {duration_s:.1} s"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(start: f64, end: f64, speaker: &str, bytes: std::ops::Range<usize>) -> TimedWord {
        TimedWord {
            start,
            end,
            speaker: Some(speaker.into()),
            bytes,
        }
    }

    #[test]
    fn a_pause_or_another_speaker_starts_a_new_phrase() {
        let text = "Take one. ¿Dónde estás? Here.";
        let words = [
            word(1.0, 1.3, "1", 0..4),
            word(1.4, 1.8, "1", 5..9),
            word(9.0, 9.4, "1", 10..18),
            word(9.5, 9.9, "1", 19..26),
            word(10.0, 10.2, "2", 27..32),
        ];
        let phrases = group(text, &words).unwrap();
        let said: Vec<&str> = phrases.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(said, ["Take one.", "¿Dónde estás?", "Here."]);
        assert_eq!((phrases[1].start, phrases[1].end), (9.0, 9.9));
        assert!(group("short", &words).is_err());
    }

    #[test]
    fn reads_clock_times() {
        assert_eq!(clock_time("01:02.5"), Ok(62.5));
        assert_eq!(clock_time("1:00:01"), Ok(3601.0));
        for wrong in ["62.5", "0:75", "a:10", "-1:10", "1:inf"] {
            assert!(clock_time(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn made_up_times_are_refused() {
        assert!(check_times([(0.0, 10.4)], 10.0).is_ok());
        assert!(check_times([(5.0, 4.0)], 10.0).is_err());
        assert!(check_times([(70.0, 71.0)], 10.0).is_err());
    }
}
