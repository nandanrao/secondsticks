//! The timestamp that names a run and marks every row it writes (plan §3.6).

use anyhow::{bail, Context, Result};
use jiff::{Timestamp, ToSpan};
use std::fmt;
use std::str::FromStr;

/// A moment in whole milliseconds. Its text form sorts in time order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunTime(Timestamp);

impl RunTime {
    pub fn from_millis(ms: i64) -> Result<Self> {
        Ok(Self(
            Timestamp::from_millisecond(ms).context("time is out of range")?,
        ))
    }

    /// To the minute, for people.
    pub fn to_minute(self) -> String {
        format!("{} UTC", self.0.strftime("%Y-%m-%d %H:%M"))
    }

    /// The time for a run starting `now`, always after the `last` one. Two runs in the same
    /// millisecond, or a computer clock that was set back, must not share a time or change order.
    pub fn after(now: Self, last: Option<Self>) -> Result<Self> {
        match last {
            Some(last) if now <= last => Ok(Self(last.0.checked_add(1.millisecond())?)),
            _ => Ok(now),
        }
    }
}

impl fmt::Display for RunTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}", self.0)
    }
}

impl FromStr for RunTime {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let time = text.parse::<Timestamp>().ok().map(Self);
        match time {
            Some(t) if t.to_string() == text => Ok(t),
            _ => bail!("`{text}` is not a run; expected a time like 2026-12-26T18:04:11.220Z"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_has_milliseconds_and_round_trips() {
        for text in ["2026-12-26T18:04:11.220Z", "2026-12-26T18:04:11.000Z"] {
            assert_eq!(text.parse::<RunTime>().unwrap().to_string(), text);
        }
        let time: RunTime = "2026-12-26T18:04:11.220Z".parse().unwrap();
        assert_eq!(time.to_minute(), "2026-12-26 18:04 UTC");
        for bad in [
            "",
            "2026-12-26",
            "2026-12-26T18:04:11Z",
            "2026-12-26T18:04:11.2204Z",
        ] {
            assert!(bad.parse::<RunTime>().is_err(), "{bad}");
        }
    }

    #[test]
    fn run_times_always_increase() {
        let t = |ms| RunTime::from_millis(ms).unwrap();
        assert_eq!(RunTime::after(t(50), None).unwrap(), t(50));
        assert_eq!(RunTime::after(t(50), Some(t(40))).unwrap(), t(50));
        assert_eq!(RunTime::after(t(50), Some(t(50))).unwrap(), t(51));
        assert_eq!(RunTime::after(t(10), Some(t(50))).unwrap(), t(51));
    }
}
