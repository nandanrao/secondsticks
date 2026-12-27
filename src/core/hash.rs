//! The quick fingerprint that names a file, and the full hash that proves a copy (plan §3.2, §3.8).
//!
//! The recipe is fixed: changing anything in it changes the ID of every file. A different recipe
//! needs a new version prefix.

use crate::core::location::FileId;
use anyhow::{bail, Result};
use std::fmt;

pub const CHUNK: usize = 64 * 1024;
const CHUNKS: usize = 10;
pub const SAMPLED_BYTES: u64 = (CHUNK * CHUNKS) as u64;
/// Smaller files are read whole.
const SAMPLED_FROM: u64 = 1024 * 1024;
/// Of the eight chunks between the first and last, how many must hold more than one byte value.
/// Silent recordings of one length would otherwise all look the same.
const VARIED_NEEDED: usize = 4;

const VERSION: &str = "q1:";
const TAG: &[u8; 16] = b"secondsticks q1\n";
const WHOLE: u8 = b'W';
const SAMPLED: u8 = b'S';

/// What to read for a quick fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadPlan {
    Whole,
    /// Read `CHUNK` bytes at each offset.
    Sampled([u64; CHUNKS]),
}

pub fn read_plan(size: u64) -> ReadPlan {
    if size < SAMPLED_FROM {
        return ReadPlan::Whole;
    }
    let last = u128::from(size - CHUNK as u64);
    ReadPlan::Sampled(std::array::from_fn(|i| {
        (i as u128 * last / (CHUNKS as u128 - 1)) as u64
    }))
}

/// The fingerprint from the planned chunks, or `None` if they say too little and the whole file must
/// be read.
pub fn fingerprint_samples(size: u64, chunks: &[Vec<u8>; CHUNKS]) -> Option<FileId> {
    let varied = chunks[1..CHUNKS - 1]
        .iter()
        .filter(|chunk| chunk.iter().any(|byte| *byte != chunk[0]))
        .count();
    if varied < VARIED_NEEDED {
        return None;
    }
    let mut hasher = start(SAMPLED, size);
    for chunk in chunks {
        hasher.update(chunk);
    }
    Some(finish(&hasher))
}

/// The fingerprint of a file read from start to end.
pub struct WholeFingerprint(blake3::Hasher);

impl WholeFingerprint {
    pub fn new(size: u64) -> Self {
        Self(start(WHOLE, size))
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub fn finish(&self) -> FileId {
        finish(&self.0)
    }
}

fn start(mode: u8, size: u64) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TAG);
    hasher.update(&[mode]);
    hasher.update(&size.to_le_bytes());
    hasher
}

fn finish(hasher: &blake3::Hasher) -> FileId {
    FileId::from_fingerprint(format!("{VERSION}{}", hasher.finalize().to_hex()))
}

/// Plain BLAKE3 of a file's whole contents, as `b3sum` prints it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FullHash(String);

impl FullHash {
    pub fn new(hex: &str) -> Result<Self> {
        let valid = hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !valid {
            bail!("`{hex}` is not a BLAKE3 hash");
        }
        Ok(Self(hex.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<blake3::Hash> for FullHash {
    fn from(hash: blake3::Hash) -> Self {
        Self(hash.to_hex().to_string())
    }
}

impl fmt::Display for FullHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_run_from_the_first_byte_to_the_last() {
        assert_eq!(read_plan(0), ReadPlan::Whole);
        assert_eq!(read_plan(1_048_575), ReadPlan::Whole);
        assert_eq!(
            read_plan(1_048_576),
            ReadPlan::Sampled([
                0, 109_226, 218_453, 327_680, 436_906, 546_133, 655_360, 764_586, 873_813, 983_040
            ])
        );
        for size in [3_000_001, 703_000_000_000, u64::MAX] {
            let ReadPlan::Sampled(offsets) = read_plan(size) else {
                panic!("{size} should be sampled");
            };
            assert_eq!(offsets[0], 0);
            assert_eq!(offsets[9], size - CHUNK as u64);
            assert!(offsets.windows(2).all(|w| w[1] - w[0] > CHUNK as u64));
        }
    }

    #[test]
    fn the_same_bytes_read_whole_or_sampled_never_match() {
        let chunks: [Vec<u8>; CHUNKS] = std::array::from_fn(|i| {
            let mut chunk = vec![0; CHUNK];
            chunk[i] = 1;
            chunk
        });
        let size = (CHUNK * CHUNKS) as u64;
        let mut whole = WholeFingerprint::new(size);
        whole.update(&chunks.concat());
        assert_ne!(
            Some(whole.finish()),
            fingerprint_samples(size, &chunks),
            "the mode byte must tell them apart"
        );
    }

    #[test]
    fn full_hashes_have_one_spelling() {
        assert!(FullHash::new(&"0a".repeat(32)).is_ok());
        for bad in ["", "0a", &"0A".repeat(32), &"zz".repeat(32)] {
            assert!(FullHash::new(bad).is_err(), "{bad}");
        }
    }
}
