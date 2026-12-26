//! The film's database (plan §3). Everything that touches SQLite is here.
//!
//! Rows are only ever added, except by [`Store::undo`].

use crate::core::annotation::{Annotation, Kind, ProxyOf};
use crate::core::undo::RunSummary;
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row, Transaction};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SCHEMA: &str = include_str!("schema.sql");
const SCHEMA_VERSION: i64 = 1;

pub struct Store {
    conn: Connection,
    path: PathBuf,
}

/// The one command allowed to write. All its rows carry `run`, the moment it started.
pub struct Writer {
    store: Store,
    run: String,
    _lock: File,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    pub file_id: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocationEvent {
    pub file_id: String,
    pub path: String,
    pub missing: bool,
    pub recorded_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewAnnotation {
    pub file_id: String,
    pub kind: Kind,
    pub source: String,
    pub span: Option<(f64, f64)>,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DayDevice {
    pub day: String,
    pub device: String,
    pub offset_s: Option<f64>,
    pub source: String,
    pub value: Value,
}

impl Store {
    pub fn create(path: &Path) -> Result<()> {
        ensure!(!path.exists(), "{} already exists", path.display());
        let mut conn = Connection::open(path)?;
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.commit()?;
        Ok(())
    }

    /// Open for reading only. Works while another command is writing.
    pub fn open(path: &Path) -> Result<Store> {
        Store::connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }

    fn connect(path: &Path, flags: OpenFlags) -> Result<Store> {
        let conn = Connection::open_with_flags(path, flags)
            .with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .with_context(|| format!("{} is not a secondsticks database", path.display()))?;
        ensure!(
            version == SCHEMA_VERSION,
            "{} has database version {version}; this program needs {SCHEMA_VERSION}",
            path.display()
        );
        Ok(Store {
            conn,
            path: path.to_path_buf(),
        })
    }

    pub fn file_sizes(&self) -> Result<BTreeMap<String, u64>> {
        self.collect("SELECT id, size FROM files", |r| {
            Ok((r.get(0)?, r.get::<_, i64>(1)? as u64))
        })
    }

    pub fn current_locations(&self) -> Result<Vec<Location>> {
        self.collect(
            "SELECT file_id, path FROM current_locations ORDER BY path",
            |r| {
                Ok(Location {
                    file_id: r.get(0)?,
                    path: r.get(1)?,
                })
            },
        )
    }

    /// Every place any file has been, oldest first.
    pub fn location_history(&self) -> Result<Vec<LocationEvent>> {
        self.collect(
            "SELECT file_id, path, missing, recorded_at FROM locations ORDER BY rowid",
            |r| {
                Ok(LocationEvent {
                    file_id: r.get(0)?,
                    path: r.get(1)?,
                    missing: r.get(2)?,
                    recorded_at: r.get(3)?,
                })
            },
        )
    }

    /// Proxy to original.
    pub fn proxies(&self) -> Result<BTreeMap<String, String>> {
        self.collect("SELECT proxy_id, original_id FROM proxies", |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
    }

    pub fn has_any(&self, file_id: &str, kind: Kind) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM annotations WHERE file_id = ?1 AND kind = ?2)",
            params![file_id, kind.name()],
            |r| r.get(0),
        )?)
    }

    pub fn files_with(&self, kind: Kind) -> Result<HashSet<String>> {
        let mut query = self
            .conn
            .prepare("SELECT DISTINCT file_id FROM annotations WHERE kind = ?1")?;
        let ids = query.query_map([kind.name()], |r| r.get(0))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    /// All rows about one file, oldest first.
    pub fn annotations(&self, file_id: &str) -> Result<Vec<Annotation>> {
        let mut query = self.conn.prepare(
            "SELECT id, kind, source, start_s, end_s, value, created_at
             FROM annotations WHERE file_id = ?1 ORDER BY id",
        )?;
        let mut rows = query.query([file_id])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            found.push(read_annotation(row)?);
        }
        Ok(found)
    }

    /// The latest row of a kind for every file that has one.
    pub fn latest(&self, kind: Kind) -> Result<BTreeMap<String, Value>> {
        let mut query = self.conn.prepare(
            "SELECT id, file_id, value FROM annotations
             WHERE kind = ?1 AND id IN (SELECT max(id) FROM annotations WHERE kind = ?1 GROUP BY file_id)",
        )?;
        let mut rows = query.query([kind.name()])?;
        let mut found = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            found.insert(
                row.get(1)?,
                read_value(id, kind, &row.get::<_, String>(2)?)?,
            );
        }
        Ok(found)
    }

    /// The latest row for each day and device.
    pub fn day_devices(&self) -> Result<Vec<DayDevice>> {
        let rows: Vec<(DayDevice, String)> = self.collect(
            "SELECT day, device, offset_s, source, value FROM day_devices
             WHERE id IN (SELECT max(id) FROM day_devices GROUP BY day, device) ORDER BY id",
            |r| {
                let device = DayDevice {
                    day: r.get(0)?,
                    device: r.get(1)?,
                    offset_s: r.get(2)?,
                    source: r.get(3)?,
                    value: Value::Null,
                };
                Ok((device, r.get(4)?))
            },
        )?;
        rows.into_iter()
            .map(|(device, value)| {
                Ok(DayDevice {
                    value: serde_json::from_str(&value)?,
                    ..device
                })
            })
            .collect()
    }

    /// Every run still in the database, newest first.
    pub fn runs(&self) -> Result<Vec<RunSummary>> {
        let mut runs: BTreeMap<String, RunSummary> = BTreeMap::new();
        let counts: Vec<(String, usize, usize, usize)> = self.collect(
            "SELECT run, sum(f), sum(l), sum(d) FROM (
               SELECT created_at AS run, 1 AS f, 0 AS l, 0 AS d FROM files
               UNION ALL SELECT recorded_at, 0, 1, 0 FROM locations
               UNION ALL SELECT created_at, 0, 0, 1 FROM day_devices
             ) GROUP BY run",
            |r| Ok((r.get(0)?, count(r, 1)?, count(r, 2)?, count(r, 3)?)),
        )?;
        for (run, files, locations, day_devices) in counts {
            let entry = runs.entry(run).or_default();
            (entry.files, entry.locations, entry.day_devices) = (files, locations, day_devices);
        }
        let annotations: Vec<(String, String, String, usize)> = self.collect(
            "SELECT created_at, kind, source, count(*) FROM annotations GROUP BY 1, 2, 3",
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, count(r, 3)?)),
        )?;
        for (run, kind, source, rows) in annotations {
            let entry = runs.entry(run).or_default();
            entry.annotations.insert((kind, source), rows);
        }
        let files: Vec<(String, usize)> = self.collect(
            "SELECT created_at, count(DISTINCT file_id) FROM annotations GROUP BY 1",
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
        const DEPENDENTS: [&str; 6] = [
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
            // Corrections of its answers, and slates read from its finds.
            "SELECT later.created_at FROM annotations a JOIN annotations later ON later.file_id = a.file_id
             WHERE a.created_at = ?1 AND later.created_at > ?1
               AND ((later.kind = a.kind AND later.source IN ('human', 'agent'))
                 OR (later.kind = 'slate_read' AND a.kind = 'slate_found')
                 OR (later.kind = 'slate_found' AND a.kind = 'transcript'))",
            // Offsets are worked out from every file's place and clock.
            "SELECT d.created_at FROM day_devices d WHERE d.created_at > ?1
               AND (EXISTS (SELECT 1 FROM locations WHERE recorded_at = ?1)
                 OR EXISTS (SELECT 1 FROM annotations WHERE created_at = ?1 AND kind IN ('probe', 'proxy_of')))",
        ];
        let mut found = BTreeSet::new();
        for sql in DEPENDENTS {
            let mut query = self.conn.prepare(sql)?;
            for later in query.query_map([run], |r| r.get(0))? {
                found.insert(later?);
            }
        }
        Ok(found)
    }

    pub fn copy_to(&self, target: &Path) -> Result<()> {
        ensure!(!target.exists(), "{} already exists", target.display());
        self.conn
            .backup("main", target, None::<fn(rusqlite::backup::Progress)>)
            .with_context(|| format!("copying the database to {}", target.display()))
    }

    fn collect<T, C: FromIterator<T>>(
        &self,
        sql: &str,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<C> {
        let mut query = self.conn.prepare(sql)?;
        let rows = query.query_map([], read)?;
        Ok(rows.collect::<rusqlite::Result<C>>()?)
    }
}

fn count(row: &Row<'_>, column: usize) -> rusqlite::Result<usize> {
    Ok(row.get::<_, i64>(column)? as usize)
}

fn read_annotation(row: &Row<'_>) -> Result<Annotation> {
    let id: i64 = row.get(0)?;
    let kind = Kind::parse(&row.get::<_, String>(1)?)
        .with_context(|| format!("reading annotation {id}"))?;
    Ok(Annotation {
        row: id,
        kind,
        source: row.get(2)?,
        start_s: row.get(3)?,
        end_s: row.get(4)?,
        value: read_value(id, kind, &row.get::<_, String>(5)?)?,
        run: row.get(6)?,
    })
}

fn read_value(id: i64, kind: Kind, text: &str) -> Result<Value> {
    let read = || -> Result<Value> {
        let value = serde_json::from_str(text)?;
        kind.check(&value)?;
        Ok(value)
    };
    read().with_context(|| format!("reading annotation {id}"))
}

impl Writer {
    /// Open for writing, or fail at once if another command already is. `now` stamps every row.
    pub fn open(path: &Path, now: &str) -> Result<Writer> {
        let lock = lock_for(path)?;
        let store = Store::connect(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let run = after_every_run(&store, now)?;
        Ok(Writer {
            store,
            run,
            _lock: lock,
        })
    }

    pub fn run(&self) -> &str {
        &self.run
    }

    pub fn read(&self) -> &Store {
        &self.store
    }

    /// Everything `write` saves is saved together or not at all.
    pub fn save<T>(&mut self, write: impl FnOnce(&Batch<'_>) -> Result<T>) -> Result<T> {
        let batch = Batch {
            tx: self.store.conn.transaction()?,
            run: &self.run,
        };
        let result = write(&batch)?;
        batch.tx.commit()?;
        Ok(result)
    }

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
        for sql in [
            "DELETE FROM annotations WHERE created_at  = ?1",
            "DELETE FROM day_devices WHERE created_at  = ?1",
            "DELETE FROM locations   WHERE recorded_at = ?1",
            "DELETE FROM files       WHERE created_at  = ?1",
        ] {
            tx.execute(sql, [run])?;
        }
        tx.commit()?;
        Ok(copy)
    }
}

fn lock_for(database: &Path) -> Result<File> {
    let path = database.with_extension("lock");
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => {
            bail!("another secondsticks command is writing to this film; try again when it is done")
        }
        Err(TryLockError::Error(e)) => Err(e).context("locking the database"),
    }
}

/// No two runs may share a timestamp, even if the computer's clock was set back.
fn after_every_run(store: &Store, now: &str) -> Result<String> {
    let last: Option<String> = store
        .conn
        .query_row(
            "SELECT max(run) FROM (
               SELECT max(created_at) AS run FROM files
               UNION ALL SELECT max(recorded_at) FROM locations
               UNION ALL SELECT max(created_at) FROM annotations
               UNION ALL SELECT max(created_at) FROM day_devices)",
            [],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    match last {
        Some(last) if last.as_str() >= now => crate::io::now::next_millisecond(&last),
        _ => Ok(now.to_string()),
    }
}

/// Rows being saved together.
pub struct Batch<'a> {
    tx: Transaction<'a>,
    run: &'a str,
}

impl Batch<'_> {
    /// Record a file. Returns false if it was already known.
    pub fn add_file(&self, id: &str, size: u64) -> Result<bool> {
        let added = self.tx.execute(
            "INSERT INTO files (id, size, created_at) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![id, size as i64, self.run],
        )?;
        Ok(added == 1)
    }

    pub fn add_location(&self, file_id: &str, path: &str) -> Result<()> {
        self.log_location(file_id, path, false)
    }

    pub fn mark_missing(&self, file_id: &str, path: &str) -> Result<()> {
        self.log_location(file_id, path, true)
    }

    fn log_location(&self, file_id: &str, path: &str, missing: bool) -> Result<()> {
        self.tx.execute(
            "INSERT INTO locations (file_id, path, missing, recorded_at) VALUES (?1, ?2, ?3, ?4)",
            params![file_id, path, missing, self.run],
        )?;
        Ok(())
    }

    pub fn has_any(&self, file_id: &str, kind: Kind) -> Result<bool> {
        Ok(self.tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM annotations WHERE file_id = ?1 AND kind = ?2)",
            params![file_id, kind.name()],
            |r| r.get(0),
        )?)
    }

    pub fn annotate(&self, new: &NewAnnotation) -> Result<i64> {
        new.kind.check(&new.value)?;
        if new.kind == Kind::ProxyOf {
            self.check_link(&new.file_id, &new.value)?;
        }
        self.tx.execute(
            "INSERT INTO annotations (file_id, kind, source, start_s, end_s, value, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                new.file_id,
                new.kind.name(),
                new.source,
                new.span.map(|s| s.0),
                new.span.map(|s| s.1),
                new.value.to_string(),
                self.run
            ],
        )?;
        Ok(self.tx.last_insert_rowid())
    }

    /// SQLite cannot check a link held inside JSON.
    fn check_link(&self, proxy: &str, value: &Value) -> Result<()> {
        let link: ProxyOf = serde_json::from_value(value.clone())?;
        ensure!(link.original != proxy, "a file cannot be a proxy of itself");
        let known: bool = self.tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM files WHERE id = ?1)",
            [&link.original],
            |r| r.get(0),
        )?;
        ensure!(known, "no file has the ID {}", link.original);
        let is_proxy: bool = self.tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM proxies WHERE proxy_id = ?1)",
            [&link.original],
            |r| r.get(0),
        )?;
        ensure!(!is_proxy, "{} is itself a proxy", link.original);
        Ok(())
    }

    pub fn add_day_device(&self, new: &DayDevice) -> Result<()> {
        self.tx.execute(
            "INSERT INTO day_devices (day, device, offset_s, source, value, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                new.day,
                new.device,
                new.offset_s,
                new.source,
                new.value.to_string(),
                self.run
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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

    fn note(file: &str, kind: Kind, source: &str, value: Value) -> NewAnnotation {
        NewAnnotation {
            file_id: file.into(),
            kind,
            source: source.into(),
            span: None,
            value,
        }
    }

    fn add_file(path: &Path, now: &str, id: &str, at: &str) {
        let mut writer = Writer::open(path, now).unwrap();
        writer
            .save(|b| {
                b.add_file(id, 1)?;
                b.add_location(id, at)
            })
            .unwrap();
    }

    fn current(path: &Path) -> Vec<(String, String)> {
        let found = Store::open(path).unwrap().current_locations().unwrap();
        found.into_iter().map(|l| (l.file_id, l.path)).collect()
    }

    #[test]
    fn a_path_is_current_until_its_newest_row_says_missing() {
        let (_dir, path) = film();
        add_file(&path, T1, "a", "/1/A");
        add_file(&path, T2, "a", "/2/A");
        let mut writer = Writer::open(&path, T3).unwrap();
        writer
            .save(|b| {
                b.mark_missing("a", "/2/A")?;
                b.add_location("a", "/2/B")
            })
            .unwrap();
        let expected = [("a", "/1/A"), ("a", "/2/B")].map(|(f, p)| (f.to_string(), p.to_string()));
        assert_eq!(current(&path), expected);
    }

    #[test]
    fn only_one_command_writes_at_a_time_and_reading_still_works() {
        let (_dir, path) = film();
        let first = Writer::open(&path, T1).unwrap();
        assert!(Writer::open(&path, T2).is_err());
        assert!(Store::open(&path).unwrap().runs().unwrap().is_empty());
        drop(first);
        assert!(Writer::open(&path, T2).is_ok());
    }

    #[test]
    fn two_runs_never_share_a_timestamp() {
        let (_dir, path) = film();
        add_file(&path, T2, "a", "/A");
        assert_eq!(
            Writer::open(&path, T2).unwrap().run(),
            "2026-12-26T11:00:00.001Z"
        );
        assert_eq!(
            Writer::open(&path, T1).unwrap().run(),
            "2026-12-26T11:00:00.001Z"
        );
    }

    #[test]
    fn a_failed_save_leaves_nothing() {
        let (_dir, path) = film();
        let mut writer = Writer::open(&path, T1).unwrap();
        let result = writer.save(|b| {
            b.add_file("a", 1)?;
            b.annotate(&note("a", Kind::SceneTake, "recorder", json!({"bad": 1})))
        });
        assert!(result.is_err());
        assert!(writer.read().file_sizes().unwrap().is_empty());
    }

    #[test]
    fn annotations_need_a_real_file() {
        let (_dir, path) = film();
        let mut writer = Writer::open(&path, T1).unwrap();
        let orphan = note("nobody", Kind::SlateFound, "human", json!({"none": true}));
        assert!(writer.save(|b| b.annotate(&orphan)).is_err());
    }

    #[test]
    fn proxy_links_are_checked_and_a_corrected_one_replaces_the_first() {
        let (_dir, path) = film();
        for (id, at) in [("o1", "/O1"), ("o2", "/O2"), ("p", "/P")] {
            add_file(&path, T1, id, at);
        }
        let link = |to: &str| {
            note(
                "p",
                Kind::ProxyOf,
                "human",
                json!({"original": to, "preset": null}),
            )
        };
        let mut writer = Writer::open(&path, T3).unwrap();
        assert!(writer.save(|b| b.annotate(&link("nobody"))).is_err());
        assert!(writer.save(|b| b.annotate(&link("p"))).is_err());
        writer.save(|b| b.annotate(&link("o1"))).unwrap();
        writer.save(|b| b.annotate(&link("o2"))).unwrap();
        let expected = BTreeMap::from([("p".to_string(), "o2".to_string())]);
        assert_eq!(writer.read().proxies().unwrap(), expected);
    }

    #[test]
    fn undo_takes_back_one_run_and_keeps_a_copy() {
        let (_dir, path) = film();
        add_file(&path, T1, "a", "/A");
        add_file(&path, T2, "b", "/B");
        let copy = Writer::open(&path, T3).unwrap().undo(T2).unwrap();
        assert_eq!(current(&path), vec![("a".to_string(), "/A".to_string())]);
        assert_eq!(current(&copy).len(), 2);
        assert!(
            Writer::open(&path, T3).unwrap().undo(T2).is_err(),
            "already undone"
        );
    }

    #[test]
    fn undo_is_refused_while_later_runs_depend_on_it() {
        let (_dir, path) = film();
        add_file(&path, T1, "a", "/A");
        let mut writer = Writer::open(&path, T2).unwrap();
        let correction = note("a", Kind::SlateFound, "human", json!({"none": true}));
        writer.save(|b| b.annotate(&correction)).unwrap();
        drop(writer);

        let mut writer = Writer::open(&path, T3).unwrap();
        let refusal = writer.undo(T1).unwrap_err().to_string();
        assert!(refusal.contains(T2), "{refusal}");
        writer.undo(T2).unwrap();
        writer.undo(T1).unwrap();
        assert!(writer.read().runs().unwrap().is_empty());
    }

    #[test]
    fn offsets_depend_on_the_scan_they_came_from() {
        let (_dir, path) = film();
        add_file(&path, T1, "a", "/A");
        let mut writer = Writer::open(&path, T2).unwrap();
        let device = DayDevice {
            day: "1".into(),
            device: "Camera A".into(),
            offset_s: Some(0.0),
            source: "reference".into(),
            value: json!({}),
        };
        writer.save(|b| b.add_day_device(&device)).unwrap();
        assert_eq!(writer.read().day_devices().unwrap(), vec![device]);
        assert!(writer.undo(T1).is_err());
    }
}
