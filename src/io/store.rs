//! The film's SQLite database (plan §3). The only module that knows its tables.
//!
//! Reading needs only a `Store`. Writing goes through a `Run`, which holds the project's write lock
//! and gives every row the same timestamp.

use crate::core::copies::{Check, CheckMethod, Checked, CurrentCopy};
use crate::core::drive::{Drive, DriveFolder, DriveId, DrivePath, DriveRole, KnownDrive, Scan};
use crate::core::hash::FullHash;
use crate::core::location::{
    changes_after_walk, FileId, FileRecord, Location, LocationChange, Presence, Walk,
};
use crate::core::media::TYPES_VERSION;
use crate::core::run::RunTime;
use anyhow::{bail, ensure, Context, Result};
use rusqlite::types::ToSqlOutput;
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Params, Row, ToSql, Transaction,
    TransactionBehavior,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SCHEMA: &str = include_str!("schema.sql");
const VIEWS: &str = include_str!("views.sql");
const SCHEMA_VERSION: i64 = 2;
const LOCK_TRIES: u32 = 10;
const TO_VERSION_2: &str = include_str!("store/to_version_2.sql");

/// Every table with the column holding its run, ordered so that no row is deleted before the rows
/// that refer to it.
const TABLES: [(&str, &str); 9] = [
    ("annotations", "created_at"),
    ("day_devices", "created_at"),
    ("checks", "checked_at"),
    ("scans", "started_at"),
    ("locations", "recorded_at"),
    ("drive_roles", "recorded_at"),
    ("drive_details", "recorded_at"),
    ("files", "created_at"),
    ("drives", "created_at"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Probe,
    SceneTake,
    ProxyOf,
    Transcript,
    SlateFound,
    SlateRead,
    Description,
}

impl Kind {
    const ALL: [Self; 7] = [
        Self::Probe,
        Self::SceneTake,
        Self::ProxyOf,
        Self::Transcript,
        Self::SlateFound,
        Self::SlateRead,
        Self::Description,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Probe => "probe",
            Self::SceneTake => "scene_take",
            Self::ProxyOf => "proxy_of",
            Self::Transcript => "transcript",
            Self::SlateFound => "slate_found",
            Self::SlateRead => "slate_read",
            Self::Description => "description",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == text)
            .with_context(|| format!("unknown kind of annotation `{text}`"))
    }
}

/// Seconds from the start of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub start_s: f64,
    pub end_s: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub file: FileId,
    pub kind: Kind,
    pub source: String,
    /// `None` means the whole file.
    pub span: Option<Span>,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedAnnotation {
    pub row: i64,
    pub run: RunTime,
    pub annotation: Annotation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DayDevice {
    pub day: String,
    pub device: String,
    /// Seconds to add to the device's clock; `None` means unknown.
    pub offset_s: Option<f64>,
    pub source: String,
    pub value: Value,
}

/// What one run added: a count per table, with annotations counted per kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    pub run: RunTime,
    pub rows: Vec<(String, u64)>,
}

impl RunSummary {
    pub fn total(&self) -> u64 {
        self.rows.iter().map(|(_, n)| n).sum()
    }
}

pub struct Store {
    conn: Connection,
    path: PathBuf,
}

impl Store {
    pub fn create(path: &Path) -> Result<()> {
        File::create_new(path).with_context(|| format!("creating {}", path.display()))?;
        create_schema(path).or_else(|e| {
            std::fs::remove_file(path).context("removing a database that could not be set up")?;
            Err(e).with_context(|| format!("setting up {}", path.display()))
        })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let conn = connect(path).with_context(|| format!("opening {}", path.display()))?;
        let mut store = Self {
            conn,
            path: path.to_path_buf(),
        };
        match store.version()? {
            SCHEMA_VERSION => Ok(store),
            1 => {
                store
                    .update_from_version_1()
                    .with_context(|| format!("updating {} to version 2", path.display()))?;
                Ok(store)
            }
            0 => bail!("{} is not a secondsticks database", path.display()),
            v => bail!(
                "{} has database version {v}, but this secondsticks uses version {SCHEMA_VERSION}",
                path.display()
            ),
        }
    }

    fn version(&self) -> Result<i64> {
        self.conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .with_context(|| format!("reading {}", self.path.display()))
    }

    /// Changes all of the database or none of it, after copying it into `backups`.
    fn update_from_version_1(&mut self) -> Result<()> {
        let _lock = self.lock()?;
        if self.version()? == SCHEMA_VERSION {
            return Ok(()); // another command did it while this one was opening the database
        }
        let folder = self.path.with_file_name("backups");
        let copy = self.back_up("secondsticks-version-1", clock()?, &folder)?;
        let copied: String =
            connect(&copy)?.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(
            copied == "ok",
            "the copy {} is damaged: {copied}",
            copy.display()
        );

        let tx = write_transaction(&mut self.conn)?;
        tx.execute_batch(TO_VERSION_2).context(
            "a saved check may be of a copy that is not in the catalog; nothing was changed",
        )?;
        tx.execute_batch(VIEWS)?;
        ensure!(
            !tx.prepare("PRAGMA foreign_key_check")?.exists([])?,
            "some rows refer to others that do not exist; nothing was changed"
        );
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        Ok(())
    }

    /// Starts a run. Fails if another command is writing. Commands that find nothing to do can start
    /// one freely: a run leaves no trace until it saves a row.
    pub fn start_run(&mut self, now: RunTime) -> Result<Run<'_>> {
        let lock = self.lock()?;
        let time = RunTime::after(now, self.last_run()?)?;
        Ok(Run {
            store: self,
            time,
            _lock: lock,
        })
    }

    pub fn file(&self, id: &FileId) -> Result<Option<FileRecord>> {
        file(&self.conn, id)
    }

    /// Every file ever cataloged, whether or not it is anywhere now.
    pub fn files(&self) -> Result<Vec<FileRecord>> {
        collect(
            &self.conn,
            "SELECT id, size FROM files ORDER BY id",
            [],
            |r| {
                Ok(FileRecord {
                    id: FileId::new(&r.get::<_, String>(0)?)?,
                    size: u64::try_from(r.get::<_, i64>(1)?)?,
                })
            },
        )
    }

    /// The path each file was last given in the log, on any drive, whether or not it is still there.
    pub fn last_paths(&self) -> Result<BTreeMap<FileId, DrivePath>> {
        let rows = collect(
            &self.conn,
            "SELECT file_id, path FROM locations
             WHERE id IN (SELECT max(id) FROM locations GROUP BY file_id)",
            [],
            |r| {
                Ok((
                    FileId::new(&r.get::<_, String>(0)?)?,
                    DrivePath::new(&r.get::<_, String>(1)?)?,
                ))
            },
        )?;
        Ok(rows.into_iter().collect())
    }

    /// Every drive ever seen, plugged in or not, as it was last seen.
    pub fn drives(&self) -> Result<Vec<KnownDrive>> {
        collect(
            &self.conn,
            "SELECT drive_id, label, filesystem, capacity, role, last_full_scan
             FROM current_drives ORDER BY drive_id",
            [],
            |r| {
                Ok(KnownDrive {
                    drive: Drive {
                        id: DriveId::new(&r.get::<_, String>(0)?)?,
                        label: r.get(1)?,
                        filesystem: r.get(2)?,
                        capacity: u64::try_from(r.get::<_, i64>(3)?)?,
                    },
                    role: role(r.get(4)?)?,
                    last_full_scan: r
                        .get::<_, Option<String>>(5)?
                        .map(|t| t.parse())
                        .transpose()?,
                })
            },
        )
    }

    /// Every place a file is now, on every drive, plugged in or not.
    pub fn current_locations(&self) -> Result<Vec<Location>> {
        collect(
            &self.conn,
            "SELECT file_id, drive_id, path FROM current_locations ORDER BY drive_id, path, file_id",
            [],
            location,
        )
    }

    /// Whether a file is at a place now.
    pub fn is_at(&self, place: &Location) -> Result<bool> {
        Ok(current_row(&self.conn, place)?.is_some())
    }

    pub fn current_locations_on(&self, drive: &DriveId) -> Result<Vec<Location>> {
        locations_on(&self.conn, drive)
    }

    /// `current_locations` with each file's size, its drive's name and role, and its last check.
    pub fn current_copies(&self) -> Result<Vec<CurrentCopy>> {
        collect(
            &self.conn,
            "SELECT file_id, drive_id, path, size, label, role, full_hash, method, checked_at
             FROM current_copies ORDER BY drive_id, path, file_id",
            [],
            |r| {
                let hash: Option<String> = r.get(6)?;
                Ok(CurrentCopy {
                    location: location(r)?,
                    size: u64::try_from(r.get::<_, i64>(3)?)?,
                    label: r.get(4)?,
                    role: role(r.get(5)?)?,
                    checked: hash.map(|_| checked(r, 6)).transpose()?,
                })
            },
        )
    }

    /// Every check of a file, oldest first, each with the place the copy was at when it was read.
    pub fn checks(&self, file: &FileId) -> Result<Vec<Check>> {
        collect(
            &self.conn,
            "SELECT file_id, drive_id, path, full_hash, method, checked_at FROM checked_files
             WHERE file_id = ?1 ORDER BY id",
            [file.as_str()],
            check,
        )
    }

    /// Every different full hash a file has had, on any drive. More than one is a conflict.
    pub fn full_hashes(&self, file: &FileId) -> Result<Vec<FullHash>> {
        collect(
            &self.conn,
            "SELECT DISTINCT full_hash FROM checked_files WHERE file_id = ?1",
            [file.as_str()],
            |r| FullHash::new(&r.get::<_, String>(0)?),
        )
    }

    /// Every check of every file whose checks do not all agree, now or in the past. Either a copy
    /// was damaged, or two different files share a fingerprint.
    pub fn full_hash_conflicts(&self) -> Result<Vec<Check>> {
        collect(
            &self.conn,
            "SELECT file_id, drive_id, path, full_hash, method, checked_at
             FROM full_hash_conflicts ORDER BY file_id, checked_at, drive_id, path",
            [],
            check,
        )
    }

    /// Every scan that ended by itself, oldest first. One that was killed is not here at all.
    pub fn scans(&self) -> Result<Vec<Scan>> {
        collect(
            &self.conn,
            "SELECT drive_id, folder, started_at, finished_at, completed, types FROM scans ORDER BY id",
            [],
            |r| {
                Ok(Scan {
                    drive: DriveId::new(&r.get::<_, String>(0)?)?,
                    folder: DriveFolder::new(&r.get::<_, String>(1)?)?,
                    started: r.get::<_, String>(2)?.parse()?,
                    finished: r.get::<_, String>(3)?.parse()?,
                    completed: r.get(4)?,
                    types: r.get(5)?,
                })
            },
        )
    }

    /// Every annotation of one kind on a file, oldest first. Which of them is the current answer
    /// depends on the kind (plan §3.4).
    pub fn annotations(&self, file: &FileId, kind: Kind) -> Result<Vec<SavedAnnotation>> {
        collect(
            &self.conn,
            "SELECT id, created_at, source, start_s, end_s, value FROM annotations
             WHERE file_id = ?1 AND kind = ?2 ORDER BY id",
            [file.as_str(), kind.as_str()],
            |r| {
                let row: i64 = r.get(0)?;
                let span = match (r.get(3)?, r.get(4)?) {
                    (Some(start_s), Some(end_s)) => Some(Span { start_s, end_s }),
                    (None, None) => None,
                    _ => bail!("annotation {row} has only one of its two times"),
                };
                Ok(SavedAnnotation {
                    row,
                    run: r.get::<_, String>(1)?.parse()?,
                    annotation: Annotation {
                        file: file.clone(),
                        kind,
                        source: r.get(2)?,
                        span,
                        value: serde_json::from_str(&r.get::<_, String>(5)?)
                            .with_context(|| format!("annotation {row} is not valid JSON"))?,
                    },
                })
            },
        )
    }

    /// Every `day_devices` row, oldest first; the newest for a day and device is the current one.
    pub fn day_devices(&self) -> Result<Vec<DayDevice>> {
        collect(
            &self.conn,
            "SELECT day, device, offset_s, source, value FROM day_devices ORDER BY id",
            [],
            |r| {
                Ok(DayDevice {
                    day: r.get(0)?,
                    device: r.get(1)?,
                    offset_s: r.get(2)?,
                    source: r.get(3)?,
                    value: serde_json::from_str(&r.get::<_, String>(4)?)
                        .context("a day_devices row is not valid JSON")?,
                })
            },
        )
    }

    /// Every run that saved something, newest first.
    pub fn runs(&self) -> Result<Vec<RunSummary>> {
        let mut query = self.conn.prepare(
            "SELECT created_at AS run, 1 AS part, 'files' AS what, count(*) FROM files GROUP BY run
             UNION ALL
             SELECT recorded_at AS run, 2, 'locations', count(*) FROM locations GROUP BY run
             UNION ALL
             SELECT created_at AS run, 3, 'drives', count(*) FROM drives GROUP BY run
             UNION ALL
             SELECT recorded_at AS run, 4, 'drive_details', count(*) FROM drive_details GROUP BY run
             UNION ALL
             SELECT recorded_at AS run, 5, 'drive_roles', count(*) FROM drive_roles GROUP BY run
             UNION ALL
             SELECT started_at AS run, 6, 'scans', count(*) FROM scans GROUP BY run
             UNION ALL
             SELECT checked_at AS run, 7, 'checks', count(*) FROM checks GROUP BY run
             UNION ALL
             SELECT created_at AS run, 8, kind, count(*) FROM annotations GROUP BY run, kind
             UNION ALL
             SELECT created_at AS run, 9, 'day_devices', count(*) FROM day_devices GROUP BY run
             ORDER BY run DESC, part, what",
        )?;
        let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(2)?, r.get(3)?)))?;
        let mut runs: Vec<RunSummary> = Vec::new();
        for row in rows {
            let (run, what, count): (String, String, i64) = row?;
            let run: RunTime = run.parse()?;
            let entry = (what, u64::try_from(count)?);
            match runs.last_mut() {
                Some(last) if last.run == run => last.rows.push(entry),
                _ => runs.push(RunSummary {
                    run,
                    rows: vec![entry],
                }),
            }
        }
        Ok(runs)
    }

    /// What undoing a run would remove. Fails if there is no such run, it changed files on a drive, or
    /// later rows depend on it.
    pub fn undoable(&self, run: RunTime) -> Result<RunSummary> {
        let summary = self
            .runs()?
            .into_iter()
            .find(|r| r.run == run)
            .with_context(|| format!("no run at {run}; `secondsticks undo` lists them"))?;
        let changed: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM locations WHERE recorded_at = ?1 AND renamed_from IS NOT NULL)
                 OR EXISTS (SELECT 1 FROM checks WHERE checked_at = ?1 AND method = ?2)",
            params![run, CheckMethod::CopyReadback.as_str()],
            |r| r.get(0),
        )?;
        ensure!(
            !changed,
            "{run} copied or renamed files on a drive. Undo only takes back what the catalog says, and would \
             leave it wrong about them, so it is refused. The files themselves have to be changed back by hand, \
             followed by a scan"
        );
        let dependents = self.dependents(run)?;
        ensure!(
            dependents.is_empty(),
            "later runs depend on {run}; undo these first:\n  {}",
            dependents.join("\n  ")
        );
        Ok(summary)
    }

    /// Takes back a run, after copying the database into `backups`. Returns what was removed and
    /// where the copy is.
    pub fn undo(
        &mut self,
        run: RunTime,
        now: RunTime,
        backups: &Path,
    ) -> Result<(RunSummary, PathBuf)> {
        let _lock = self.lock()?;
        let summary = self.undoable(run)?;
        let copy = self.back_up("secondsticks", now, backups)?;
        let tx = write_transaction(&mut self.conn)?;
        for (table, column) in TABLES {
            tx.execute(
                &format!("DELETE FROM {table} WHERE {column} = ?1"),
                [run.to_string()],
            )
            .with_context(|| format!("undoing {run} in {table}"))?;
        }
        tx.commit()?;
        Ok((summary, copy))
    }

    /// Other runs with rows that would lose what they refer to, newest first. Besides rows about
    /// this run's files and drives, that is anything later which relied on its locations: a later
    /// row or check of the same copy, or a completed scan that found the log to be right.
    fn dependents(&self, run: RunTime) -> Result<Vec<String>> {
        let mut query = self.conn.prepare(
            "WITH file_rows (file_id, run) AS (
               SELECT file_id, recorded_at FROM locations
               UNION ALL SELECT file_id, checked_at FROM checked_files
               UNION ALL SELECT file_id, created_at FROM annotations
               UNION ALL SELECT value ->> 'original', created_at FROM annotations
                 WHERE kind = 'proxy_of'
             ),
             drive_rows (drive_id, run) AS (
               SELECT drive_id, recorded_at FROM locations
               UNION ALL SELECT drive_id, recorded_at FROM drive_details
               UNION ALL SELECT drive_id, recorded_at FROM drive_roles
               UNION ALL SELECT drive_id, started_at FROM scans
               UNION ALL SELECT drive_id, checked_at FROM checked_files
             )
             SELECT r.run AS dependent FROM file_rows r JOIN files f ON f.id = r.file_id
               WHERE f.created_at = ?1
             UNION
             SELECT r.run FROM drive_rows r JOIN drives d ON d.id = r.drive_id
               WHERE d.created_at = ?1
             UNION
             SELECT later.recorded_at FROM locations later JOIN locations l
               ON l.file_id = later.file_id AND l.drive_id = later.drive_id AND l.path = later.path
               WHERE l.recorded_at = ?1 AND later.id > l.id
             UNION
             SELECT c.checked_at FROM checks c JOIN locations l ON l.id = c.location_id
               WHERE l.recorded_at = ?1
             UNION
             SELECT s.started_at FROM scans s JOIN locations l ON l.drive_id = s.drive_id
               WHERE l.recorded_at = ?1 AND s.started_at > ?1 AND s.completed = 1
                 AND (s.folder = '' OR substr(l.path, 1, length(s.folder) + 1) = s.folder || '/')
             UNION
             SELECT r.created_at FROM annotations r, json_each(r.value, '$.finds') find
               JOIN annotations f ON f.id = find.value
               WHERE r.kind = 'slate_read' AND f.created_at = ?1
             EXCEPT SELECT ?1
             ORDER BY dependent DESC",
        )?;
        let rows = query.query_map([run.to_string()], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn last_run(&self) -> Result<Option<RunTime>> {
        let newest: Vec<Option<String>> = TABLES
            .iter()
            .map(|(table, column)| {
                self.conn
                    .query_row(&format!("SELECT max({column}) FROM {table}"), [], |r| {
                        r.get(0)
                    })
            })
            .collect::<rusqlite::Result<_>>()?;
        newest
            .into_iter()
            .flatten()
            .max()
            .map(|t| t.parse())
            .transpose()
    }

    fn back_up(&self, name: &str, now: RunTime, folder: &Path) -> Result<PathBuf> {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("creating {}", folder.display()))?;
        // Finder shows a colon in a name as a slash.
        let name = format!("{name}-{now}.db").replace(':', "-");
        let copy = folder.join(name);
        ensure!(!copy.exists(), "{} already exists", copy.display());
        self.conn
            .backup("main", &copy, None)
            .with_context(|| format!("copying the database to {}", copy.display()))?;
        Ok(copy)
    }

    /// The write lock, held until the returned file is dropped or the program ends, however it ends.
    /// It is on the project folder rather than the database, so other commands can still read.
    fn lock(&self) -> Result<File> {
        let folder = self
            .path
            .parent()
            .context("the database is not in a folder")?;
        let handle = File::open(folder).with_context(|| format!("opening {}", folder.display()))?;
        let mut tries = 0;
        let error = loop {
            // SAFETY: the descriptor belongs to `handle`, which is open for the whole call.
            if unsafe { libc::flock(handle.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(handle);
            }
            // A program that is just being started, such as diskutil, shares its parent's lock for a
            // moment, even if the parent has let go of it.
            if tries == LOCK_TRIES {
                break std::io::Error::last_os_error();
            }
            tries += 1;
            std::thread::sleep(Duration::from_millis(20));
        };
        if error.kind() == std::io::ErrorKind::WouldBlock {
            bail!(
                "another secondsticks command is writing to this project, and only one can at a time. \
                 `scan` and `verify` write for as long as they run, so they cannot run together. \
                 Wait for it to finish, or stop it with Ctrl-C: run again, it carries on from there"
            );
        }
        Err(error).with_context(|| format!("locking {}", folder.display()))
    }
}

fn current_row(conn: &Connection, copy: &Location) -> Result<Option<i64>> {
    let row = conn
        .prepare_cached(
            "SELECT id FROM current_locations WHERE file_id = ?1 AND drive_id = ?2 AND path = ?3",
        )?
        .query_row(
            [copy.file.as_str(), copy.drive.as_str(), copy.path.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row)
}

/// One command's writing. Only one can exist at a time in a project.
pub struct Run<'a> {
    store: &'a mut Store,
    time: RunTime,
    _lock: File,
}

impl Run<'_> {
    /// For reading while writing: nothing can change between the two.
    pub fn store(&self) -> &Store {
        self.store
    }

    pub fn time(&self) -> RunTime {
        self.time
    }

    /// Saves everything `write` records, or nothing if it fails. A command calls this once per file,
    /// so an interrupted run keeps the files it finished.
    pub fn save<T>(&mut self, write: impl FnOnce(&Writer) -> Result<T>) -> Result<T> {
        let writer = Writer {
            tx: write_transaction(&mut self.store.conn)?,
            time: self.time,
        };
        let result = write(&writer)?;
        writer.tx.commit()?;
        Ok(result)
    }
}

pub struct Writer<'a> {
    tx: Transaction<'a>,
    time: RunTime,
}

impl Writer<'_> {
    /// Adds the drive if it is new, and its details if they changed. Returns whether it wrote.
    pub fn record_drive(&self, drive: &Drive) -> Result<bool> {
        self.tx.execute(
            "INSERT INTO drives (id, created_at) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
            params![drive.id.as_str(), self.time],
        )?;
        let written = self.tx.execute(
            "INSERT INTO drive_details (drive_id, label, filesystem, capacity, recorded_at)
             SELECT ?1, ?2, ?3, ?4, ?5
             WHERE NOT EXISTS (SELECT 1 FROM current_drives WHERE drive_id = ?1
                               AND label = ?2 AND filesystem = ?3 AND capacity = ?4)",
            params![
                drive.id.as_str(),
                drive.label,
                drive.filesystem,
                i64::try_from(drive.capacity)?,
                self.time
            ],
        )?;
        Ok(written > 0)
    }

    /// Says what a drive is for, if that is not already its role. Returns whether it wrote.
    pub fn set_drive_role(&self, drive: &DriveId, role: DriveRole) -> Result<bool> {
        let written = self
            .tx
            .execute(
                "INSERT INTO drive_roles (drive_id, role, recorded_at) SELECT ?1, ?2, ?3
                 WHERE NOT EXISTS (SELECT 1 FROM current_drives WHERE drive_id = ?1 AND role = ?2)",
                params![drive.as_str(), role.as_str(), self.time],
            )
            .with_context(|| format!("saving the role of drive {drive}"))?;
        Ok(written > 0)
    }

    /// Ends a scan: adds the locations the walk changed, including files now missing, and the scan
    /// itself, all in this save. This is the only way to record a completed scan, so one that was
    /// interrupted cannot look complete. A walk with unreadable files is recorded as not completed.
    pub fn finish_scan(&self, walk: &Walk, finished: RunTime) -> Result<Vec<LocationChange>> {
        let changes = changes_after_walk(walk, &locations_on(&self.tx, walk.drive())?);
        self.record_locations(&changes)?;
        let completed = !walk.has_unreadable();
        self.insert_scan(walk.drive(), walk.folder(), finished, completed)?;
        Ok(changes)
    }

    /// Records a scan that had to stop, such as when a folder could not be read.
    pub fn record_stopped_scan(
        &self,
        drive: &DriveId,
        folder: &DriveFolder,
        finished: RunTime,
    ) -> Result<()> {
        self.insert_scan(drive, folder, finished, false)
    }

    fn insert_scan(
        &self,
        drive: &DriveId,
        folder: &DriveFolder,
        finished: RunTime,
        completed: bool,
    ) -> Result<()> {
        self.tx
            .execute(
                "INSERT INTO scans (drive_id, folder, started_at, finished_at, completed, types)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    drive.as_str(),
                    folder.as_str(),
                    self.time,
                    finished.max(self.time),
                    completed,
                    TYPES_VERSION
                ],
            )
            .with_context(|| format!("saving the scan of drive {drive}"))?;
        Ok(())
    }

    /// Adds the full hash read from one copy. The copy's location must be recorded first.
    pub fn record_check(
        &self,
        copy: &Location,
        hash: &FullHash,
        method: CheckMethod,
    ) -> Result<()> {
        let row = self.current_row(copy)?.with_context(|| {
            format!(
                "cannot save a check of {:?}: file {} is not recorded there",
                copy.path.as_str(),
                copy.file
            )
        })?;
        self.tx.execute(
            "INSERT INTO checks (location_id, full_hash, method, checked_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![row, hash.as_str(), method.as_str(), self.time],
        )?;
        Ok(())
    }

    /// The row that says this copy is there now, or `None` if none does.
    fn current_row(&self, copy: &Location) -> Result<Option<i64>> {
        current_row(&self.tx, copy)
    }

    /// Adds the file if it is new. Returns whether it wrote.
    pub fn record_file(&self, new: &FileRecord) -> Result<bool> {
        match file(&self.tx, &new.id)? {
            Some(known) if known == *new => return Ok(false),
            Some(known) => bail!(
                "file {} is {} bytes, but was recorded as {}; one ID cannot have two sizes",
                new.id,
                new.size,
                known.size
            ),
            None => {}
        }
        self.tx.execute(
            "INSERT INTO files (id, size, created_at) VALUES (?1, ?2, ?3)",
            params![new.id.as_str(), i64::try_from(new.size)?, self.time],
        )?;
        Ok(true)
    }

    /// Adds one row per change. Its file and drive must be recorded first.
    pub fn record_locations(&self, changes: &[LocationChange]) -> Result<()> {
        let mut insert = self.tx.prepare_cached(
            "INSERT INTO locations (file_id, drive_id, path, missing, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for LocationChange { location, presence } in changes {
            insert
                .execute(params![
                    location.file.as_str(),
                    location.drive.as_str(),
                    location.path.as_str(),
                    *presence == Presence::Missing,
                    self.time
                ])
                .with_context(|| format!("recording {:?}", location.path.as_str()))?;
        }
        Ok(())
    }

    /// Notes that secondsticks itself renamed a copy on its drive. The new row points at the old one, so
    /// what was proven about the copy still counts, and still says when and where it was read.
    pub fn record_rename(&self, from: &Location, to: &DrivePath) -> Result<()> {
        let old = self.current_row(from)?.with_context(|| {
            format!(
                "{:?} was renamed, but is not in the catalog",
                from.path.as_str()
            )
        })?;
        self.record_locations(&[LocationChange {
            location: from.clone(),
            presence: Presence::Missing,
        }])?;
        self.tx.execute(
            "INSERT INTO locations (file_id, drive_id, path, missing, recorded_at, renamed_from)
             VALUES (?1, ?2, ?3, 0, ?4, ?5)",
            params![
                from.file.as_str(),
                from.drive.as_str(),
                to.as_str(),
                self.time,
                old
            ],
        )?;
        Ok(())
    }

    /// Adds an annotation and returns its row. The caller decides whether it is needed.
    pub fn annotate(&self, a: &Annotation) -> Result<i64> {
        if a.kind == Kind::ProxyOf {
            let original = a.value["original"]
                .as_str()
                .context("proxy_of needs the ID of its original")?;
            ensure!(
                file(&self.tx, &FileId::new(original)?)?.is_some(),
                "proxy_of names an original that is not in the database: {original}"
            );
        }
        self.tx
            .execute(
                "INSERT INTO annotations (file_id, kind, source, start_s, end_s, value, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    a.file.as_str(),
                    a.kind.as_str(),
                    a.source,
                    a.span.map(|s| s.start_s),
                    a.span.map(|s| s.end_s),
                    a.value.to_string(),
                    self.time
                ],
            )
            .with_context(|| format!("saving {} for {}", a.kind.as_str(), a.file))?;
        Ok(self.tx.last_insert_rowid())
    }

    /// Adds a row for a device on a day. The caller decides whether it is needed.
    pub fn record_day_device(&self, d: &DayDevice) -> Result<()> {
        self.tx.execute(
            "INSERT INTO day_devices (day, device, offset_s, source, value, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                d.day,
                d.device,
                d.offset_s,
                d.source,
                d.value.to_string(),
                self.time
            ],
        )?;
        Ok(())
    }
}

pub fn clock() -> Result<RunTime> {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("the computer's clock is set before 1970")?;
    RunTime::from_millis(i64::try_from(since.as_millis())?)
}

fn connect(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok(conn)
}

fn create_schema(path: &Path) -> Result<()> {
    let mut conn = connect(path)?;
    let tx = write_transaction(&mut conn)?;
    tx.execute_batch(SCHEMA)?;
    tx.execute_batch(VIEWS)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

fn write_transaction(conn: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
}

fn file(conn: &Connection, id: &FileId) -> Result<Option<FileRecord>> {
    let size: Option<i64> = conn
        .query_row("SELECT size FROM files WHERE id = ?1", [id.as_str()], |r| {
            r.get(0)
        })
        .optional()?;
    size.map(|size| {
        Ok(FileRecord {
            id: id.clone(),
            size: u64::try_from(size)?,
        })
    })
    .transpose()
}

fn locations_on(conn: &Connection, drive: &DriveId) -> Result<Vec<Location>> {
    collect(
        conn,
        "SELECT file_id, drive_id, path FROM current_locations WHERE drive_id = ?1
         ORDER BY path, file_id",
        [drive.as_str()],
        location,
    )
}

fn collect<T>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row) -> Result<T>,
) -> Result<Vec<T>> {
    conn.prepare(sql)?.query_and_then(params, read)?.collect()
}

/// Reads a row that starts with file, drive and path.
fn location(r: &Row) -> Result<Location> {
    Ok(Location {
        file: FileId::new(&r.get::<_, String>(0)?)?,
        drive: DriveId::new(&r.get::<_, String>(1)?)?,
        path: DrivePath::new(&r.get::<_, String>(2)?)?,
    })
}

/// Reads a hash, method and time starting at column `first`.
fn checked(r: &Row, first: usize) -> Result<Checked> {
    Ok(Checked {
        hash: FullHash::new(&r.get::<_, String>(first)?)?,
        method: CheckMethod::parse(&r.get::<_, String>(first + 1)?)?,
        at: r.get::<_, String>(first + 2)?.parse()?,
    })
}

fn check(r: &Row) -> Result<Check> {
    Ok(Check {
        location: location(r)?,
        checked: checked(r, 3)?,
    })
}

fn role(text: Option<String>) -> Result<Option<DriveRole>> {
    text.map(|t| DriveRole::parse(&t)).transpose()
}

/// Times are stored as text, which sorts in time order.
impl ToSql for RunTime {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(self.to_string().into())
    }
}

#[cfg(test)]
mod tests;
