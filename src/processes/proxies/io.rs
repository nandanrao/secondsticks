//! Reading and saving the links.

use super::rules;
use crate::processes::locations;
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::shapes::{Probe, ProxyOf};
use crate::utils::annotations::Kind;
use crate::utils::database::{Store, Writer};
use anyhow::Result;
use serde_json::json;
use std::collections::BTreeMap;

/// Proxy to original. Only the latest link counts, so a new one replaces the first.
pub fn linked(store: &Store) -> Result<BTreeMap<String, String>> {
    let sql = "SELECT proxy_id, original_id FROM proxies";
    store.query(sql, &[], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// Link every proxy whose original is known. Returns how many, and the ones left alone.
pub fn link_new_proxies(writer: &mut Writer) -> Result<(usize, Vec<(String, &'static str)>)> {
    let store = writer.read();
    let probes: BTreeMap<String, Probe> = annotations::latest(store, Kind::Probe)?
        .into_iter()
        .map(|(id, value)| Ok((id, serde_json::from_value(value)?)))
        .collect::<Result<_>>()?;
    let matches = rules::match_proxies(
        &locations::io::current(store)?,
        &locations::io::history(store)?,
        &linked(store)?,
        &probes,
    );
    writer.save(|batch| {
        matches.new.iter().try_for_each(|(proxy, original)| {
            let link = NewAnnotation {
                file_id: proxy.clone(),
                kind: Kind::ProxyOf,
                source: "scan".into(),
                span: None,
                value: json!(ProxyOf {
                    original: original.clone(),
                    preset: None
                }),
            };
            annotations::add(batch, &link).map(drop)
        })
    })?;
    Ok((matches.new.len(), matches.left_alone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn links_are_checked_and_a_new_one_replaces_the_first() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secondsticks.db");
        Store::create(&path).unwrap();
        let mut writer = Writer::open(&path, "2026-12-26T10:00:00.000Z").unwrap();
        writer
            .save(|b| {
                ["o1", "o2", "p"]
                    .iter()
                    .try_for_each(|id| b.add_file(id, 1))
            })
            .unwrap();
        let mut link = |proxy: &str, original: &str| {
            let new = NewAnnotation {
                file_id: proxy.into(),
                kind: Kind::ProxyOf,
                source: "human".into(),
                span: None,
                value: json!({"original": original, "preset": null}),
            };
            writer.save(|b| annotations::add(b, &new))
        };
        assert!(link("p", "nobody").is_err());
        assert!(link("p", "p").is_err());
        link("p", "o1").unwrap();
        link("p", "o2").unwrap();
        assert!(link("o1", "p").is_err(), "p is itself a proxy");
        let expected = BTreeMap::from([("p".to_string(), "o2".to_string())]);
        assert_eq!(linked(writer.read()).unwrap(), expected);
    }
}
