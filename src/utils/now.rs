//! The clock. A run's timestamp is taken once, when a command starts.

use anyhow::Result;
use jiff::{Timestamp, ToSpan};

pub fn now() -> String {
    format(Timestamp::now())
}

pub fn next_millisecond(timestamp: &str) -> Result<String> {
    Ok(format(
        timestamp
            .parse::<Timestamp>()?
            .checked_add(1.millisecond())?,
    ))
}

fn format(timestamp: Timestamp) -> String {
    timestamp.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_have_exactly_three_decimals_so_they_sort_as_text() {
        assert_eq!(
            next_millisecond("2026-12-26T10:00:00.999Z").unwrap(),
            "2026-12-26T10:00:01.000Z"
        );
        assert_eq!(now().len(), "2026-12-26T10:00:01.000Z".len());
    }
}
