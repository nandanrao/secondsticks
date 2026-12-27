//! Numbers as people read them.

use std::time::Duration;

/// Bytes in the units Finder uses, where 1 GB is 1,000,000,000 bytes.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if n < 1_000 {
        return format!("{n} bytes");
    }
    let mut value = n as f64 / 1_000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1_000.0;
        unit += 1;
    }
    let decimals = if value < 9.995 {
        2
    } else if value < 99.95 {
        1
    } else {
        0
    };
    format!("{value:.decimals$} {}", UNITS[unit])
}

/// A count with commas: 12,345.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn files(n: u64) -> String {
    format!("{} file{}", count(n), if n == 1 { "" } else { "s" })
}

pub fn duration(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=59 => format!("{s} s"),
        60..=3_599 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3_600, s % 3_600 / 60),
    }
}

/// Always in MB/s, so that drives can be compared.
pub fn speed(bytes: u64, took: Duration) -> String {
    format!("{:.0} MB/s", mb_per_s(bytes, took))
}

/// 0 when no time has passed.
pub fn mb_per_s(bytes: u64, took: Duration) -> f64 {
    if took.is_zero() {
        return 0.0;
    }
    bytes as f64 / 1e6 / took.as_secs_f64()
}

/// Time left if the rest goes as fast as what is done, or `None` before there is anything to go by.
pub fn time_left(done: u64, total: u64, elapsed: Duration) -> Option<Duration> {
    if done == 0 || elapsed.is_zero() {
        return None;
    }
    let left = total.saturating_sub(done) as f64;
    Duration::try_from_secs_f64(elapsed.as_secs_f64() / done as f64 * left).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_finder() {
        let cases = [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1_000, "1.00 KB"),
            (999_999, "1.00 MB"),
            (12_340_000, "12.3 MB"),
            (703_000_000_000, "703 GB"),
            (6_000_796_983_296, "6.00 TB"),
        ];
        for (n, text) in cases {
            assert_eq!(bytes(n), text);
        }
        assert!(bytes(u64::MAX).ends_with(" PB"));
    }

    #[test]
    fn counts_have_commas() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1,000"),
            (1_234_567, "1,234,567"),
        ] {
            assert_eq!(count(n), text);
        }
        assert_eq!(files(1), "1 file");
    }

    #[test]
    fn speeds_are_in_megabytes() {
        let s = Duration::from_secs;
        assert_eq!(speed(1_500_000_000, s(1)), "1500 MB/s");
        assert_eq!(speed(500, s(0)), "0 MB/s");
    }

    #[test]
    fn time_left_follows_the_pace_so_far() {
        let s = Duration::from_secs;
        assert_eq!(time_left(0, 10, s(5)), None);
        assert_eq!(time_left(2, 10, s(5)), Some(s(20)));
        assert_eq!(time_left(10, 10, s(5)), Some(s(0)));
        assert_eq!(duration(s(59)), "59 s");
        assert_eq!(duration(s(3_599)), "59 min 59 s");
        assert_eq!(duration(s(7_260)), "2 h 01 min");
    }
}
