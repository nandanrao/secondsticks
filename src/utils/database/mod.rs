//! The film's database (plan §3). The connection never leaves this folder.
//!
//! A process reads with [`Store::query`] and saves with [`Batch::insert`]. There is no way to change or
//! delete a row, except [`Writer::undo`].

pub mod runs;

use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params_from_iter, Connection, OpenFlags, Row, ToSql, Transaction};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SCHEMA: &str = include_str!("schema.sql");
const SCHEMA_VERSION: i64 = 2;
/// Turns a version 1 database into version 2.
const TO_VERSION_2: &str = include_str!("version_2.sql");

/// A program being started, such as ffmpeg, holds a copy of our lock for an instant, even after we let go of it.
const LOCK_TRIES: u32 = 10;
const LOCK_WAIT: Duration = Duration::from_millis(30);

/// Every table. Undo and the list of runs go through this list, so a new table must be added here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    Files,
    Locations,
    Annotations,
    DayDevices,
    Pairs,
}

impl Table {
    /// Tables that refer to others come first, so rows can be deleted in this order.
    const ALL: [Table; 5] = [
        Table::Pairs,
        Table::Annotations,
        Table::DayDevices,
        Table::Locations,
        Table::Files,
    ];

    fn name(self) -> &'static str {
        match self {
            Table::Files => "files",
            Table::Locations => "locations",
            Table::Annotations => "annotations",
            Table::DayDevices => "day_devices",
            Table::Pairs => "pairs",
        }
    }

    /// The column holding the run that added the row.
    fn run_column(self) -> &'static str {
        match self {
            Table::Locations => "recorded_at",
            Table::Files | Table::Annotations | Table::DayDevices | Table::Pairs => "created_at",
        }
    }
}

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

/// Rows being saved together.
pub struct Batch<'a> {
    tx: Transaction<'a>,
    run: &'a str,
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
        upgrade(path)?;
        Store::connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }

    fn connect(path: &Path, flags: OpenFlags) -> Result<Store> {
        let conn = Connection::open_with_flags(path, flags)
            .with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let version = version(&conn)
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

    pub fn query<T, C: FromIterator<T>>(
        &self,
        sql: &str,
        values: &[&dyn ToSql],
        read: impl FnMut(&Row<'_>) -> Result<T>,
    ) -> Result<C> {
        query(&self.conn, sql, values, read)
    }

    /// The size of every known file, by its ID.
    pub fn file_sizes<C: FromIterator<(String, u64)>>(&self) -> Result<C> {
        self.query("SELECT id, size FROM files", &[], |r| {
            Ok((r.get(0)?, r.get::<_, i64>(1)? as u64))
        })
    }

    pub fn copy_to(&self, target: &Path) -> Result<()> {
        ensure!(!target.exists(), "{} already exists", target.display());
        self.conn
            .backup("main", target, None::<fn(rusqlite::backup::Progress)>)
            .with_context(|| format!("copying the database to {}", target.display()))
    }
}

fn version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

/// Bring a database made by an older program up to date. This only adds tables.
fn upgrade(path: &Path) -> Result<()> {
    let is_old = || -> Result<bool> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
        let conn = Connection::open_with_flags(path, flags)
            .with_context(|| format!("opening {}", path.display()))?;
        Ok(version(&conn).is_ok_and(|v| v == 1))
    };
    if !is_old()? {
        return Ok(());
    }
    let _lock = lock_for(path)?;
    if is_old()? {
        let mut conn = Connection::open(path)?;
        let tx = conn.transaction()?;
        tx.execute_batch(TO_VERSION_2)?;
        tx.commit()?;
    }
    Ok(())
}

fn query<T, C: FromIterator<T>>(
    conn: &Connection,
    sql: &str,
    values: &[&dyn ToSql],
    mut read: impl FnMut(&Row<'_>) -> Result<T>,
) -> Result<C> {
    let mut statement = conn.prepare_cached(sql)?;
    ensure!(
        statement.readonly(),
        "a query may not change anything: {sql}"
    );
    let mut rows = statement.query(values)?;
    std::iter::from_fn(|| {
        rows.next()
            .map_err(Into::into)
            .and_then(|row| row.map(&mut read).transpose())
            .transpose()
    })
    .collect()
}

impl Writer {
    /// Open for writing, or fail at once if another command already is. `now` stamps every row.
    pub fn open(path: &Path, now: &str) -> Result<Writer> {
        upgrade(path)?;
        let lock = lock_for(path)?;
        let store = Store::connect(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let run = runs::after_every_run(&store, now)?;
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
}

fn lock_for(database: &Path) -> Result<File> {
    let path = database.with_extension("lock");
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    for _ in 0..LOCK_TRIES {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_WAIT),
            Err(TryLockError::Error(e)) => return Err(e).context("locking the database"),
        }
    }
    bail!("another secondsticks command is writing to this film; try again when it is done")
}

impl Batch<'_> {
    pub fn query<T, C: FromIterator<T>>(
        &self,
        sql: &str,
        values: &[&dyn ToSql],
        read: impl FnMut(&Row<'_>) -> Result<T>,
    ) -> Result<C> {
        query(&self.tx, sql, values, read)
    }

    /// Whether `SELECT EXISTS (…)` is true.
    pub fn exists(&self, sql: &str, values: &[&dyn ToSql]) -> Result<bool> {
        let found: Vec<bool> = self.query(sql, values, |r| Ok(r.get(0)?))?;
        Ok(found == [true])
    }

    /// Add a row, stamped with this run. Returns its number.
    pub fn insert(&self, table: Table, columns: &[(&str, &dyn ToSql)]) -> Result<i64> {
        let names: Vec<&str> = columns.iter().map(|(name, _)| *name).collect();
        let marks = vec!["?"; columns.len() + 1].join(", ");
        let sql = format!(
            "INSERT INTO {} ({}, {}) VALUES ({marks})",
            table.name(),
            names.join(", "),
            table.run_column()
        );
        let run: &dyn ToSql = &self.run;
        let values = columns.iter().map(|(_, value)| *value).chain([run]);
        self.tx
            .prepare_cached(&sql)?
            .execute(params_from_iter(values))?;
        Ok(self.tx.last_insert_rowid())
    }

    /// Record a file, unless it is already known.
    pub fn add_file(&self, id: &str, size: u64) -> Result<()> {
        if !self.exists("SELECT EXISTS (SELECT 1 FROM files WHERE id = ?1)", &[&id])? {
            self.insert(Table::Files, &[("id", &id), ("size", &(size as i64))])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use tempfile::TempDir;

    const T1: &str = "2026-12-26T10:00:00.000Z";
    const T2: &str = "2026-12-26T11:00:00.000Z";

    fn film() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secondsticks.db");
        Store::create(&path).unwrap();
        (dir, path)
    }

    fn sizes(store: &Store) -> Vec<(String, u64)> {
        store.file_sizes().unwrap()
    }

    #[test]
    fn only_one_command_writes_at_a_time_and_reading_still_works() {
        let (_dir, path) = film();
        let first = Writer::open(&path, T1).unwrap();
        assert!(Writer::open(&path, T2).is_err());
        assert!(sizes(&Store::open(&path).unwrap()).is_empty());
        drop(first);
        assert!(Writer::open(&path, T2).is_ok());
    }

    #[test]
    fn a_failed_save_leaves_nothing() {
        let (_dir, path) = film();
        let mut writer = Writer::open(&path, T1).unwrap();
        let result = writer.save(|b| {
            b.add_file("a", 1)?;
            b.insert(Table::Locations, &[("file_id", &"nobody"), ("path", &"/A")])
        });
        assert!(result.is_err());
        assert!(sizes(writer.read()).is_empty());
    }

    #[test]
    fn a_query_cannot_change_anything() {
        let (_dir, path) = film();
        let mut writer = Writer::open(&path, T1).unwrap();
        writer.save(|b| b.add_file("a", 1)).unwrap();
        let sql = "DELETE FROM files RETURNING id";
        let read = |r: &Row<'_>| Ok(r.get(0)?);
        let from_the_store: Result<Vec<String>> = writer.read().query(sql, &[], read);
        assert!(from_the_store.is_err());
        let from_a_batch: Result<Vec<String>> = writer.save(|b| b.query(sql, &[], read));
        assert!(from_a_batch.is_err());
        assert_eq!(sizes(writer.read()).len(), 1);
    }

    #[test]
    fn an_older_database_is_brought_up_to_date() {
        let shape = |path: &Path| -> BTreeSet<String> {
            let store = Store::open(path).unwrap();
            let sql = "SELECT name || coalesce(sql, '') FROM sqlite_master";
            store.query(sql, &[], |r| Ok(r.get(0)?)).unwrap()
        };
        let (_dir, path) = film();
        let new = shape(&path);
        let conn = Connection::open(&path).unwrap();
        let to_version_1 = "DROP TABLE pairs; PRAGMA user_version = 1;";
        conn.execute_batch(to_version_1).unwrap();
        drop(conn);
        assert_eq!(shape(&path), new);
    }

    #[test]
    fn undo_knows_every_table() {
        let (_dir, path) = film();
        let sql =
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'";
        let store = Store::open(&path).unwrap();
        let tables: BTreeSet<String> = store.query(sql, &[], |r| Ok(r.get(0)?)).unwrap();
        assert_eq!(tables, Table::ALL.map(|t| t.name().to_string()).into());
    }
}
