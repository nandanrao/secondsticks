use crate::film::{count, Film};
use serde_json::Value;

#[test]
fn existing_proxies_are_linked_only_to_their_own_original() {
    let film = Film::new();
    let date = "2026-01-01T10:00:00Z";
    film.clip("proxies/A001C001_Proxy.mov", 24, "01:00:00:00", date);
    film.clip("proxies/A001C002_Proxy.mov", 24, "02:00:00:00", date);
    film.clip("A001C002.mp4", 30, "02:00:00:00", date);
    let report = film.scan();
    assert_eq!(
        (
            &report["proxies_linked"],
            count(&report, "proxies_unlinked")
        ),
        (&0.into(), 2)
    );

    film.clip("A001C001.mp4", 24, "01:00:00:00", date);
    let report = film.scan();
    assert_eq!(
        (
            &report["proxies_linked"],
            count(&report, "proxies_unlinked")
        ),
        (&1.into(), 1)
    );
    assert_eq!(count(&film.ok(&["show", "A001C001.mp4"]), "proxies"), 1);
    assert_eq!(film.scan()["run"], Value::Null);
}
