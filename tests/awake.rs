//! Alone in its own program: starting `caffeinate` copies every open file for a moment, including the
//! project locks of any tests running beside it.

#[path = "../src/io/awake.rs"]
mod awake;

use awake::Awake;
use std::process::Command;

fn caffeinate_is_running() -> bool {
    let own = std::process::id().to_string();
    let found = Command::new("/usr/bin/pgrep")
        .args(["-P", &own, "-x", "caffeinate"])
        .output()
        .unwrap();
    found.status.success()
}

#[test]
fn caffeinate_runs_until_dropped() {
    assert!(!caffeinate_is_running());
    let awake = Awake::hold().unwrap();
    assert!(caffeinate_is_running());
    drop(awake);
    assert!(!caffeinate_is_running());
}
