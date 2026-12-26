//! What a command prints, in the one shape every command shares (plan §2.2).

use serde::Serialize;
use serde_json::{json, Map, Value};
use std::io::Write;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub file: Option<String>,
    pub path: Option<String>,
    pub error: String,
}

impl Failure {
    pub fn of(file: &str, path: &str, error: &anyhow::Error) -> Failure {
        Failure {
            file: Some(file.into()),
            path: Some(path.into()),
            error: format!("{error:#}"),
        }
    }
}

/// The result of a command. `text` is for people; everything else is for `--json`.
#[derive(Debug, Default)]
pub struct Report {
    pub command: &'static str,
    /// The time stamped on every row it saved. Empty if it saved none.
    pub run: Option<String>,
    pub done: usize,
    pub skipped: usize,
    pub failed: Vec<Failure>,
    pub cost_usd: f64,
    /// What only this command reports.
    pub details: Map<String, Value>,
    pub text: Vec<String>,
}

impl Report {
    pub fn new(command: &'static str) -> Report {
        Report {
            command,
            ..Default::default()
        }
    }

    pub fn detail(&mut self, name: &str, value: impl Serialize) {
        self.details.insert(name.into(), json!(value));
    }

    pub fn say(&mut self, line: impl Into<String>) {
        self.text.push(line.into());
    }

    /// A line now and then during a long paid run.
    pub fn progress(&self, total: usize, spent: f64) {
        let finished = self.done + self.failed.len();
        if finished.is_multiple_of(25) {
            eprintln!("{finished}/{total} files, ${spent:.2}");
        }
    }

    /// `not_tried`: files left when the account was refused.
    pub fn finish_paid(&mut self, did: &str, spent: f64, not_tried: usize) {
        self.cost_usd = spent;
        self.detail("not_tried", not_tried);
        self.say(format!(
            "{} {did}, {} already done, {} failed, ${spent:.2}",
            self.done,
            self.skipped,
            self.failed.len()
        ));
        if not_tried > 0 {
            self.say(format!(
                "STOPPED EARLY, because Google refused the account: {not_tried} files not tried"
            ));
        }
    }

    pub fn exit_code(&self) -> u8 {
        u8::from(!self.failed.is_empty())
    }

    fn json(&self) -> Value {
        let mut shape = Map::new();
        shape.insert("command".into(), json!(self.command));
        shape.insert("run".into(), json!(self.run));
        shape.insert("done".into(), json!(self.done));
        shape.insert("skipped".into(), json!(self.skipped));
        shape.insert("failed".into(), json!(self.failed));
        shape.insert("cost_usd".into(), json!(self.cost_usd));
        shape.extend(self.details.clone());
        Value::Object(shape)
    }

    pub fn print(&self, as_json: bool) {
        if as_json {
            print_line(&format!("{:#}", self.json()));
            return;
        }
        for line in &self.text {
            print_line(line);
        }
        for failure in &self.failed {
            let what = failure.path.as_ref().or(failure.file.as_ref());
            print_line(&format!(
                "FAILED  {}: {}",
                what.map_or("", |w| w),
                failure.error
            ));
        }
    }
}

/// The reader may stop early, as `head` does. That is not an error.
fn print_line(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// The first few of a long list, and how many more there are.
pub fn list(report: &mut Report, title: &str, items: &[String]) {
    const SHOWN: usize = 10;
    if items.is_empty() {
        return;
    }
    report.say(format!("{title}: {}", items.len()));
    for item in items.iter().take(SHOWN) {
        report.say(format!("  {item}"));
    }
    if items.len() > SHOWN {
        report.say(format!(
            "  … and {} more (--json lists them all)",
            items.len() - SHOWN
        ));
    }
}
