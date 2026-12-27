//! Progress on stderr, so that stdout holds only the result.

use crate::core::text;
use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

pub struct Progress {
    started: Instant,
    last: Option<Instant>,
    style: Style,
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// One line that is rewritten.
    Terminal,
    /// A new line now and then, for a log or an agent.
    Lines,
}

impl Progress {
    pub fn new() -> Self {
        let style = if std::io::stderr().is_terminal() {
            Style::Terminal
        } else {
            Style::Lines
        };
        Self {
            started: Instant::now(),
            last: None,
            style,
        }
    }

    /// Starts timing again, for a new stage of the work.
    pub fn restart(&mut self) {
        self.clear();
        self.started = Instant::now();
        self.last = None;
    }

    pub fn listing(&mut self, found: u64) {
        self.show(|_| format!("looking through folders: {}", text::files(found)));
    }

    pub fn reading(&mut self, done: u64, total: u64, bytes_read: u64) {
        self.show(|elapsed| {
            let left = text::time_left(done, total, elapsed)
                .map(|t| format!(", about {} left", text::duration(t)))
                .unwrap_or_default();
            format!(
                "{} of {}, {} read{left}",
                text::count(done),
                text::files(total),
                text::bytes(bytes_read)
            )
        });
    }

    fn show(&mut self, line: impl FnOnce(Duration) -> String) {
        let every = match self.style {
            Style::Terminal => Duration::from_millis(200),
            Style::Lines => Duration::from_secs(10),
        };
        if self.last.unwrap_or(self.started).elapsed() < every {
            return;
        }
        self.last = Some(Instant::now());
        let line = line(self.started.elapsed());
        if self.style == Style::Terminal {
            eprint!("\r\x1b[K{line}");
            // Only a display: failing to draw it must not stop the work.
            let _ = std::io::stderr().flush();
        } else {
            eprintln!("{line}");
        }
    }

    pub fn clear(&mut self) {
        if self.style == Style::Terminal && self.last.is_some() {
            eprint!("\r\x1b[K");
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.clear();
    }
}
