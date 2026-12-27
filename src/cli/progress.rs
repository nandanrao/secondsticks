//! Progress on stderr, so that stdout holds only the result.

use crate::core::text;
use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

const LOG_EVERY: Duration = Duration::from_secs(10);
const LOG_EVERY_FOR_HOURS: Duration = Duration::from_secs(60);

pub struct Progress {
    started: Instant,
    last: Option<Instant>,
    /// How many lines are on the terminal, to be drawn over.
    drawn: usize,
    style: Style,
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// Lines that are rewritten.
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
            drawn: 0,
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
        self.show(LOG_EVERY, |_| {
            vec![format!("looking through folders: {}", text::files(found))]
        });
    }

    pub fn reading(&mut self, done: u64, total: u64, bytes_read: u64) {
        self.show(LOG_EVERY, |elapsed| {
            let left = text::time_left(done, total, elapsed)
                .map(|t| format!(", about {} left", text::duration(t)))
                .unwrap_or_default();
            vec![format!(
                "{} of {}, {} read{left}",
                text::count(done),
                text::files(total),
                text::bytes(bytes_read)
            )]
        });
    }

    /// One line for each drive, for work that takes hours.
    pub fn drives(&mut self, lines: impl FnOnce() -> Vec<String>) {
        self.show(LOG_EVERY_FOR_HOURS, |_| lines());
    }

    /// Prints something that must stay, whatever is drawn next.
    pub fn note(&mut self, text: &str) {
        self.clear();
        eprintln!("{text}");
    }

    fn show(&mut self, log_every: Duration, lines: impl FnOnce(Duration) -> Vec<String>) {
        let every = match self.style {
            Style::Terminal => Duration::from_millis(200),
            Style::Lines => log_every,
        };
        if self.last.unwrap_or(self.started).elapsed() < every {
            return;
        }
        self.last = Some(Instant::now());
        let lines = lines(self.started.elapsed());
        if self.style == Style::Terminal {
            // Without wrapping, so that each line takes up exactly one, however narrow the window.
            let text = lines.join("\n");
            eprint!("{}\x1b[?7l{text}\x1b[?7h", erase(self.drawn));
            self.drawn = lines.len();
            // Only a display: failing to draw it must not stop the work.
            let _ = std::io::stderr().flush();
        } else {
            for line in lines {
                eprintln!("{line}");
            }
        }
    }

    pub fn clear(&mut self) {
        if self.drawn > 0 {
            eprint!("{}", erase(self.drawn));
            self.drawn = 0;
        }
    }
}

/// Goes back to the start of the lines drawn last and empties the screen from there.
fn erase(lines: usize) -> String {
    match lines {
        0 | 1 => "\r\x1b[J".to_string(),
        _ => format!("\r\x1b[{}A\x1b[J", lines - 1),
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.clear();
    }
}
