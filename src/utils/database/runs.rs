//! Which runs there have been, which rest on which, and taking one back (plan §3.6).
//!
//! This stays with the database, not in a process, because undoing a run covers every table.

use super::{Store, Table, Writer};
use anyhow::{bail, ensure, Result};
use rusqlite::Row;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Everything one run saved, counted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunSummary {
    pub run: String,
    pub files: usize,
    pub locations: usize,
    /// (kind, source) → rows
    pub annotations: BTreeMap<(String, String), usize>,
    pub annotated_files: usize,
    pub day_devices: usize,
    pub pairs: usize,
    /// Whether the pairs are what a person or an agent said.
    pub pairs_said: bool,
}

impl Store {
    /// Every run still in the database, newest first.
    pub fn runs(&self) -> Result<Vec<RunSummary>> {
        let mut runs: BTreeMap<String, RunSummary> = BTreeMap::new();
        let counts: Vec<(String, usize, usize, usize, usize)> = self.query(
            "SELECT run, sum(f), sum(l), sum(d), sum(p) FROM (
               SELECT created_at AS run, 1 AS f, 0 AS l, 0 AS d, 0 AS p FROM files
               UNION ALL SELECT recorded_at, 0, 1, 0, 0 FROM locations
               UNION ALL SELECT created_at, 0, 0, 1, 0 FROM day_devices
               UNION ALL SELECT created_at, 0, 0, 0, 1 FROM pairs
             ) GROUP BY run",
            &[],
            |r| {
                Ok((
                    r.get(0)?,
                    count(r, 1)?,
                    count(r, 2)?,
                    count(r, 3)?,
                    count(r, 4)?,
                ))
            },
        )?;
        for (run, files, locations, day_devices, pairs) in counts {
            let entry = runs.entry(run).or_default();
            (entry.files, entry.locations, entry.day_devices, entry.pairs) =
                (files, locations, day_devices, pairs);
        }
        let said: Vec<String> = self.query(
            "SELECT DISTINCT created_at FROM pairs WHERE source IN ('human', 'agent')",
            &[],
            |r| Ok(r.get(0)?),
        )?;
        for run in said {
            runs.entry(run).or_default().pairs_said = true;
        }
        let annotations: Vec<(String, String, String, usize)> = self.query(
            "SELECT created_at, kind, source, count(*) FROM annotations GROUP BY 1, 2, 3",
            &[],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, count(r, 3)?)),
        )?;
        for (run, kind, source, rows) in annotations {
            let entry = runs.entry(run).or_default();
            entry.annotations.insert((kind, source), rows);
        }
        let files: Vec<(String, usize)> = self.query(
            "SELECT created_at, count(DISTINCT file_id) FROM annotations GROUP BY 1",
            &[],
            |r| Ok((r.get(0)?, count(r, 1)?)),
        )?;
        for (run, annotated) in files {
            runs.entry(run).or_default().annotated_files = annotated;
        }
        Ok(runs
            .into_iter()
            .rev()
            .map(|(run, summary)| RunSummary { run, ..summary })
            .collect())
    }

    /// Later runs that rest on what `run` saved, oldest first.
    pub fn runs_depending_on(&self, run: &str) -> Result<BTreeSet<String>> {
        const DEPENDENTS: [&str; 7] = [
            // About a file that run added.
            "SELECT l.recorded_at FROM locations l JOIN files f ON f.id = l.file_id
             WHERE f.created_at = ?1 AND l.recorded_at > ?1",
            "SELECT a.created_at FROM annotations a JOIN files f ON f.id = a.file_id
             WHERE f.created_at = ?1 AND a.created_at > ?1",
            // A proxy linked to an original that run added.
            "SELECT a.created_at FROM annotations a JOIN files f ON f.id = a.value ->> 'original'
             WHERE a.kind = 'proxy_of' AND f.created_at = ?1 AND a.created_at > ?1",
            // What later happened at a place that run recorded.
            "SELECT later.recorded_at FROM locations l JOIN locations later
               ON later.file_id = l.file_id AND later.path = l.path
             WHERE l.recorded_at = ?1 AND later.recorded_at > ?1",
            // Slates read from its finds, and finds made from its transcripts.
            "SELECT later.created_at FROM annotations a JOIN annotations later ON later.file_id = a.file_id
             WHERE a.created_at = ?1 AND later.created_at > ?1
               AND ((later.kind = 'slate_read' AND a.kind = 'slate_found')
                 OR (later.kind = 'slate_found' AND a.kind = 'transcript'))",
            // Offsets are worked out from every file's place and clock.
            "SELECT d.created_at FROM day_devices d WHERE d.created_at > ?1
               AND (EXISTS (SELECT 1 FROM locations WHERE recorded_at = ?1)
                 OR EXISTS (SELECT 1 FROM annotations WHERE created_at = ?1 AND kind IN ('probe', 'proxy_of')))",
            // Pairs are worked out from places, clocks and slates.
            "SELECT p.created_at FROM pairs p WHERE p.created_at > ?1 AND p.source NOT IN ('human', 'agent')
               AND (EXISTS (SELECT 1 FROM locations WHERE recorded_at = ?1)
                 OR EXISTS (SELECT 1 FROM day_devices WHERE created_at = ?1)
                 OR EXISTS (SELECT 1 FROM annotations WHERE created_at = ?1
                            AND kind IN ('probe', 'proxy_of', 'slate_read'))
                 OR EXISTS (SELECT 1 FROM pairs WHERE created_at = ?1))",
        ];
        let mut found = BTreeSet::new();
        for sql in DEPENDENTS {
            let later: Vec<String> = self.query(sql, &[&run], |r| Ok(r.get(0)?))?;
            found.extend(later);
        }
        Ok(found)
    }
}

fn count(row: &Row<'_>, column: usize) -> Result<usize> {
    Ok(row.get::<_, i64>(column)? as usize)
}

impl Writer {
    /// Copy the database, then delete every row that `run` added. Returns the copy's path.
    pub fn undo(&mut self, run: &str) -> Result<PathBuf> {
        let depending = self.store.runs_depending_on(run)?;
        if !depending.is_empty() {
            let list: Vec<&str> = depending.iter().rev().map(String::as_str).collect();
            bail!(
                "later runs depend on {run}; undo these first:\n  {}",
                list.join("\n  ")
            );
        }
        ensure!(
            self.store.runs()?.iter().any(|known| known.run == run),
            "no run {run}"
        );
        let folder = self.store.path.with_file_name("backups");
        std::fs::create_dir_all(&folder)?;
        let name = format!("{}-before-undoing-{run}.db", self.run).replace(':', "-");
        let copy = folder.join(name);
        self.store.copy_to(&copy)?;

        let tx = self.store.conn.transaction()?;
        for table in Table::ALL {
            let (table, column) = (table.name(), table.run_column());
            tx.execute(&format!("DELETE FROM {table} WHERE {column} = ?1"), [run])?;
        }
        tx.commit()?;
        Ok(copy)
    }
}

/// No two runs may share a timestamp, even if the computer's clock was set back.
pub(super) fn after_every_run(store: &Store, now: &str) -> Result<String> {
    let mut last: Option<String> = None;
    for table in Table::ALL {
        let sql = format!("SELECT max({}) FROM {}", table.run_column(), table.name());
        let newest: Vec<Option<String>> = store.query(&sql, &[], |r| Ok(r.get(0)?))?;
        last = last.max(newest.into_iter().flatten().next());
    }
    match last {
        Some(last) if last.as_str() >= now => crate::utils::now::next_millisecond(&last),
        _ => Ok(now.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::database::Batch;
    use std::path::Path;
    use tempfile::TempDir;

    const T1: &str = "2026-12-26T10:00:00.000Z";
    const T2: &str = "2026-12-26T11:00:00.000Z";
    const T3: &str = "2026-12-26T12:00:00.000Z";

    fn film() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secondsticks.db");
        Store::create(&path).unwrap();
        (dir, path)
    }

    fn add_file(path: &Path, now: &str, id: &str) {
        let mut writer = Writer::open(path, now).unwrap();
        writer
            .save(|b| {
                b.add_file(id, 1)?;
                b.insert(Table::Locations, &[("file_id", &id), ("path", &"/A")])
            })
            .unwrap();
    }

    fn annotate(batch: &Batch, file: &str) -> Result<i64> {
        batch.insert(
            Table::Annotations,
            &[
                ("file_id", &file),
                ("kind", &"slate_found"),
                ("source", &"human"),
                ("value", &"{}"),
            ],
        )
    }

    fn located(path: &Path) -> Vec<String> {
        let store = Store::open(path).unwrap();
        let sql = "SELECT file_id FROM current_locations";
        store.query(sql, &[], |r| Ok(r.get(0)?)).unwrap()
    }

    #[test]
    fn two_runs_never_share_a_timestamp() {
        let (_dir, path) = film();
        add_file(&path, T2, "a");
        for now in [T2, T1] {
            assert_eq!(
                Writer::open(&path, now).unwrap().run(),
                "2026-12-26T11:00:00.001Z"
            );
        }
    }

    #[test]
    fn undo_takes_back_one_run_and_keeps_a_copy() {
        let (_dir, path) = film();
        add_file(&path, T1, "a");
        add_file(&path, T2, "b");
        let copy = Writer::open(&path, T3).unwrap().undo(T2).unwrap();
        assert_eq!(located(&path), ["a"]);
        assert_eq!(located(&copy).len(), 2);
        assert!(
            Writer::open(&path, T3).unwrap().undo(T2).is_err(),
            "already undone"
        );
    }

    #[test]
    fn undo_is_refused_while_later_runs_depend_on_it() {
        let (_dir, path) = film();
        add_file(&path, T1, "a");
        let mut writer = Writer::open(&path, T2).unwrap();
        writer.save(|b| annotate(b, "a")).unwrap();
        drop(writer);

        let mut writer = Writer::open(&path, T3).unwrap();
        let refusal = writer.undo(T1).unwrap_err().to_string();
        assert!(refusal.contains(T2), "{refusal}");
        writer.undo(T2).unwrap();
        writer.undo(T1).unwrap();
        assert!(writer.read().runs().unwrap().is_empty());
    }

    #[test]
    fn an_answer_can_be_undone_even_if_there_is_a_newer_one() {
        let (_dir, path) = film();
        add_file(&path, T1, "a");
        for now in [T2, T3] {
            let mut writer = Writer::open(&path, now).unwrap();
            writer.save(|b| annotate(b, "a")).unwrap();
        }
        let mut writer = Writer::open(&path, "2026-12-26T13:00:00.000Z").unwrap();
        writer.undo(T2).unwrap();
        assert_eq!(writer.read().runs().unwrap().len(), 2);
    }

    #[test]
    fn offsets_depend_on_the_scan_they_came_from() {
        let (_dir, path) = film();
        add_file(&path, T1, "a");
        let mut writer = Writer::open(&path, T2).unwrap();
        writer
            .save(|b| {
                b.insert(
                    Table::DayDevices,
                    &[
                        ("day", &"1"),
                        ("device", &"Camera A"),
                        ("source", &"reference"),
                        ("value", &"{}"),
                    ],
                )
            })
            .unwrap();
        assert!(writer.undo(T1).is_err());
    }
}
