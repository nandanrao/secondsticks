//! A file's identity: the BLAKE3 hash of everything in it (plan §3.2).

use anyhow::{ensure, Context, Result};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const CHUNK: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Fingerprint {
    pub id: String,
    pub size: u64,
}

pub fn fingerprint(path: &Path) -> Result<Fingerprint> {
    let mut file = File::open(path).context("cannot be opened")?;
    let before = file.metadata()?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; CHUNK];
    let mut size = 0;
    loop {
        let read = file
            .read(&mut buffer)
            .context("cannot be read to the end")?;
        if read == 0 {
            break;
        }
        hasher.update_rayon(&buffer[..read]);
        size += read as u64;
    }
    let after = file.metadata()?;
    ensure!(
        before.modified()? == after.modified()? && after.len() == size,
        "it changed while being read; is it still being copied?"
    );
    Ok(Fingerprint {
        id: hasher.finalize().to_hex().to_string(),
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_the_contents_and_not_the_name() {
        let dir = tempfile::TempDir::new().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, "abc").unwrap();
        std::fs::write(&b, "abc").unwrap();
        let found = fingerprint(&a).unwrap();
        assert_eq!(found, fingerprint(&b).unwrap());
        assert_eq!(
            found.id,
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        assert_eq!(found.size, 3);
    }
}
