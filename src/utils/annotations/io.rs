//! Reading and saving annotations. Every value is checked on the way in and on the way out.

use super::shapes::ProxyOf;
use super::{Annotation, Kind};
use crate::utils::database::{Batch, Store, Table};
use anyhow::{ensure, Context, Result};
use rusqlite::Row;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub struct NewAnnotation {
    pub file_id: String,
    pub kind: Kind,
    pub source: String,
    pub span: Option<(f64, f64)>,
    pub value: Value,
}

pub fn files_with(store: &Store, kind: Kind) -> Result<HashSet<String>> {
    let sql = "SELECT DISTINCT file_id FROM annotations WHERE kind = ?1";
    store.query(sql, &[&kind.name()], |r| Ok(r.get(0)?))
}

/// Files with an answer from this source, even if there is a newer one from another.
pub fn files_with_source(store: &Store, kind: Kind, source: &str) -> Result<HashSet<String>> {
    let sql = "SELECT DISTINCT file_id FROM annotations WHERE kind = ?1 AND source = ?2";
    store.query(sql, &[&kind.name(), &source], |r| Ok(r.get(0)?))
}

/// All rows about one file, oldest first.
pub fn of_file(store: &Store, file_id: &str) -> Result<Vec<Annotation>> {
    store.query(
        "SELECT id, kind, source, start_s, end_s, value, created_at
         FROM annotations WHERE file_id = ?1 ORDER BY id",
        &[&file_id],
        read_annotation,
    )
}

/// Every row of a kind, by file, oldest first.
pub fn of_kind(store: &Store, kind: Kind) -> Result<BTreeMap<String, Vec<Annotation>>> {
    let rows: Vec<(String, Annotation)> = store.query(
        "SELECT id, kind, source, start_s, end_s, value, created_at, file_id
         FROM annotations WHERE kind = ?1 ORDER BY id",
        &[&kind.name()],
        |r| Ok((r.get(7)?, read_annotation(r)?)),
    )?;
    let mut files: BTreeMap<String, Vec<Annotation>> = BTreeMap::new();
    for (file, row) in rows {
        files.entry(file).or_default().push(row);
    }
    Ok(files)
}

/// The latest row of a kind for every file that has one.
pub fn latest(store: &Store, kind: Kind) -> Result<BTreeMap<String, Value>> {
    store.query(
        "SELECT id, file_id, value FROM annotations
         WHERE kind = ?1 AND id IN (SELECT max(id) FROM annotations WHERE kind = ?1 GROUP BY file_id)",
        &[&kind.name()],
        |r| Ok((r.get(1)?, read_value(r.get(0)?, kind, &r.get::<_, String>(2)?)?)),
    )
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

pub fn has_any(batch: &Batch, file_id: &str, kind: Kind) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM annotations WHERE file_id = ?1 AND kind = ?2)";
    batch.exists(sql, &[&file_id, &kind.name()])
}

/// Save an annotation. Returns its row number.
pub fn add(batch: &Batch, new: &NewAnnotation) -> Result<i64> {
    new.kind.check(&new.value)?;
    if new.kind == Kind::ProxyOf {
        check_link(batch, &new.file_id, &new.value)?;
    }
    batch.insert(
        Table::Annotations,
        &[
            ("file_id", &new.file_id),
            ("kind", &new.kind.name()),
            ("source", &new.source),
            ("start_s", &new.span.map(|s| s.0)),
            ("end_s", &new.span.map(|s| s.1)),
            ("value", &new.value.to_string()),
        ],
    )
}

/// SQLite cannot check a link held inside JSON. Checked here so that no process can skip it.
fn check_link(batch: &Batch, proxy: &str, value: &Value) -> Result<()> {
    let link: ProxyOf = serde_json::from_value(value.clone())?;
    let original = &link.original;
    ensure!(original != proxy, "a file cannot be a proxy of itself");
    let known = "SELECT EXISTS (SELECT 1 FROM files WHERE id = ?1)";
    ensure!(
        batch.exists(known, &[original])?,
        "no file has the ID {original}"
    );
    let is_proxy = "SELECT EXISTS (SELECT 1 FROM proxies WHERE proxy_id = ?1)";
    ensure!(
        !batch.exists(is_proxy, &[original])?,
        "{original} is itself a proxy"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::database::Writer;
    use serde_json::json;
    use tempfile::TempDir;

    #[test]
    fn a_value_needs_a_real_file_and_the_right_shape() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secondsticks.db");
        Store::create(&path).unwrap();
        let mut writer = Writer::open(&path, "2026-12-26T10:00:00.000Z").unwrap();
        writer.save(|b| b.add_file("a", 1)).unwrap();
        let mut save = |file: &str, value: Value| {
            let new = NewAnnotation {
                file_id: file.into(),
                kind: Kind::SlateFound,
                source: "human".into(),
                span: None,
                value,
            };
            writer.save(|b| add(b, &new))
        };
        assert!(save("a", json!({"none": true})).is_ok());
        assert!(save("a", json!({"bad": 1})).is_err());
        assert!(save("nobody", json!({"none": true})).is_err());
    }
}
