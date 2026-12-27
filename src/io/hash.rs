//! Reads files to fingerprint or hash them (plan §3.2, §3.8). The recipe is in `core::hash`.

use crate::core::hash::{
    fingerprint_samples, read_plan, FullHash, ReadPlan, WholeFingerprint, CHUNK, SAMPLED_BYTES,
};
use crate::core::location::{FileId, FileRecord};
use crate::io::uncached::read_from_drive;
use anyhow::{ensure, Context, Result};
use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const BUFFER: usize = 1024 * 1024;
/// How much a full read asks the drive for at once, and how many of those it keeps in memory.
const READ: usize = 4 * 1024 * 1024;
const AHEAD: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprinted {
    pub file: FileRecord,
    pub bytes_read: u64,
}

/// The file's ID and size. Reads about 640 KB, or all of a small or mostly blank file.
pub fn quick_fingerprint(path: &Path) -> Result<Fingerprinted> {
    read_unchanged(path, |file, size| {
        let sampled = fingerprint_sampled(file, size)?;
        let (id, bytes_read) = match sampled {
            Sampled::Enough(id) => (id, SAMPLED_BYTES),
            Sampled::TooBlank => (fingerprint_whole(file, size)?, SAMPLED_BYTES + size),
            Sampled::TooSmall => (fingerprint_whole(file, size)?, size),
        };
        Ok(Fingerprinted {
            file: FileRecord { id, size },
            bytes_read,
        })
    })
}

/// The ID and size of an open file, read from the drive itself.
pub fn fingerprint_open(file: &File) -> Result<FileRecord> {
    let size = file.metadata()?.len();
    read_from_drive(file, size)?;
    let id = match fingerprint_sampled(file, size)? {
        Sampled::Enough(id) => id,
        Sampled::TooBlank | Sampled::TooSmall => {
            let mut whole = WholeFingerprint::new(size);
            let total = read_ahead(file, u64::MAX, |bytes| whole.update(bytes), |_| Ok(()))?;
            check_length(total, size)?;
            whole.finish()
        }
    };
    Ok(FileRecord { id, size })
}

/// The full hash of an open file, read from the drive itself. `progress` is told of each part read,
/// and can stop the reading by failing.
pub fn hash_open(file: &File, progress: impl FnMut(u64) -> Result<()>) -> Result<FullHash> {
    let size = file.metadata()?.len();
    read_from_drive(file, size)?;
    let mut hasher = blake3::Hasher::new();
    let hash = |bytes: &[u8]| {
        hasher.update(bytes);
    };
    let total = read_ahead(file, u64::MAX, hash, progress)?;
    check_length(total, size)?;
    Ok(hasher.finalize().into())
}

/// Reads a whole copy from the drive itself, and gives its full hash if it is still the file the
/// catalog says, or `None` if it has changed. `progress` is told of each part read, and can stop the
/// reading by failing.
pub fn check_copy(
    path: &Path,
    expected: &FileRecord,
    progress: impl FnMut(u64) -> Result<()>,
) -> Result<Option<FullHash>> {
    read_unchanged(path, |file, size| {
        if size != expected.size {
            return Ok(None);
        }
        read_from_drive(file, size)?;
        let mut whole = match fingerprint_sampled(file, size)? {
            Sampled::Enough(id) if id != expected.id => return Ok(None),
            Sampled::Enough(_) => None,
            Sampled::TooBlank | Sampled::TooSmall => Some(WholeFingerprint::new(size)),
        };
        let mut full = blake3::Hasher::new();
        let hash = |bytes: &[u8]| {
            full.update(bytes);
            if let Some(whole) = &mut whole {
                whole.update(bytes);
            }
        };
        let total = read_ahead(file, u64::MAX, hash, progress)?;
        check_length(total, size)?;
        let same = whole.map_or(true, |whole| whole.finish() == expected.id);
        Ok(same.then(|| full.finalize().into()))
    })
}

/// How fast a file can be read from its drive and hashed, in bytes and time, going by its first part.
pub fn measure_speed(path: &Path, limit: u64) -> Result<(u64, Duration)> {
    read_unchanged(path, |file, size| {
        read_from_drive(file, size)?;
        let mut hasher = blake3::Hasher::new();
        let started = Instant::now();
        let hash = |bytes: &[u8]| {
            hasher.update(bytes);
        };
        let total = read_ahead(file, limit, hash, |_| Ok(()))?;
        Ok((total, started.elapsed()))
    })
}

/// Reads up to `limit` bytes from the start, while another thread uses what was read before, so that
/// neither waits for the other. Returns how many bytes there were.
fn read_ahead(
    file: &File,
    limit: u64,
    mut each: impl FnMut(&[u8]) + Send,
    mut progress: impl FnMut(u64) -> Result<()>,
) -> Result<u64> {
    std::thread::scope(|scope| {
        let (full, to_use) = mpsc::channel::<(Vec<u8>, usize)>();
        let (used, to_fill) = mpsc::channel();
        for _ in 0..AHEAD {
            used.send(vec![0; READ])?;
        }
        scope.spawn(move || {
            for (buffer, n) in to_use {
                each(&buffer[..n]);
                // Nobody is left to take it back once the whole file has been read.
                let _ = used.send(buffer);
            }
        });
        let mut total = 0;
        while total < limit {
            let mut buffer: Vec<u8> = to_fill.recv().context("the hashing stopped")?;
            let n = match file.read_at(&mut buffer, total) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => 0,
                Err(e) => return Err(e.into()),
            };
            full.send((buffer, n)).context("the hashing stopped")?;
            total += n as u64;
            progress(n as u64)?;
        }
        Ok(total)
    })
}

enum Sampled {
    Enough(FileId),
    TooBlank,
    TooSmall,
}

fn fingerprint_sampled(file: &File, size: u64) -> Result<Sampled> {
    let ReadPlan::Sampled(offsets) = read_plan(size) else {
        return Ok(Sampled::TooSmall);
    };
    let mut chunks = offsets.map(|_| vec![0; CHUNK]);
    for (chunk, offset) in chunks.iter_mut().zip(offsets) {
        file.read_exact_at(chunk, offset)?;
    }
    Ok(fingerprint_samples(size, &chunks).map_or(Sampled::TooBlank, Sampled::Enough))
}

fn fingerprint_whole(file: &File, size: u64) -> Result<FileId> {
    let mut whole = WholeFingerprint::new(size);
    read_all(file, size, |bytes| whole.update(bytes))?;
    Ok(whole.finish())
}

fn read_all(mut file: &File, size: u64, mut each: impl FnMut(&[u8])) -> Result<()> {
    let mut buffer = vec![0; BUFFER];
    let mut total = 0;
    loop {
        let n = match file.read(&mut buffer) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        if n == 0 {
            break;
        }
        each(&buffer[..n]);
        total += n as u64;
    }
    check_length(total, size)
}

fn check_length(total: u64, size: u64) -> Result<()> {
    ensure!(
        total == size,
        "read {total} bytes of a file that should have {size}"
    );
    Ok(())
}

/// Runs `read`, and fails if the file was changed or replaced meanwhile, such as one still being
/// copied in. A hash of a half-written file would be recorded as if it were the real one.
fn read_unchanged<T>(path: &Path, read: impl FnOnce(&File, u64) -> Result<T>) -> Result<T> {
    let context = || format!("reading {}", path.display());
    let file = File::open(path).with_context(context)?;
    let before = file.metadata().with_context(context)?;
    ensure!(before.is_file(), "{} is not a file", path.display());

    let result = read(&file, before.len());
    // Looked up by name, so that a new file put in its place is noticed too.
    let after = path.metadata().with_context(context)?;
    ensure!(
        state(&before) == state(&after),
        "{} changed while it was being read",
        path.display()
    );
    result.with_context(context)
}

/// Device, file number, size and modified time.
fn state(m: &Metadata) -> (u64, u64, u64, i64, i64) {
    (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    fn pattern(size: u64) -> Vec<u8> {
        (0..size)
            .map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect()
    }

    /// Zeros, with a single 1 in the middle of the first chunk, the last, and `varied` between.
    fn mostly_silent(varied: usize) -> Vec<u8> {
        let size = 1_500_000;
        let ReadPlan::Sampled(offsets) = read_plan(size) else {
            panic!("large enough to sample");
        };
        let mut bytes = vec![0; size as usize];
        for i in (0..=varied).chain([9]) {
            bytes[offsets[i] as usize + CHUNK / 2] = 1;
        }
        bytes
    }

    fn write(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(bytes).unwrap();
        file
    }

    fn full_hash(bytes: &[u8]) -> FullHash {
        let file = write(bytes);
        let known = quick_fingerprint(file.path()).unwrap().file;
        let mut told = 0;
        let hash = check_copy(file.path(), &known, |n| {
            told += n;
            Ok(())
        });
        assert_eq!(told, bytes.len() as u64);
        hash.unwrap().expect("nothing changed")
    }

    fn id_of(bytes: &[u8]) -> String {
        let record = quick_fingerprint(write(bytes).path()).unwrap().file;
        assert_eq!(record.size, bytes.len() as u64);
        record.id.to_string()
    }

    /// Worked out by a separate program from the recipe in the plan. If this fails, the recipe
    /// changed and every ID in every film's database is wrong: fix the code, not the numbers.
    #[test]
    fn fingerprint_recipe_is_fixed() {
        let cases = [
            (
                "empty",
                vec![],
                "q1:f532a16f4c82fe213e5b3ca5024cc20aacf36b9a9dae37864fa0b6eddd9ca2b2",
            ),
            (
                "abc",
                b"abc".to_vec(),
                "q1:38f1fa463e539a2293aa85caf276cdf5aea75cfbf3816c37198db259d2e6569d",
            ),
            (
                "largest read whole",
                pattern(1_048_575),
                "q1:b01c8af1a7c223ef018481f4c8983a6899208204461898c2bb390cb1c0b0f6d5",
            ),
            (
                "smallest sampled",
                pattern(1_048_576),
                "q1:5b780013037a0b36393f8470099c7dcc3f33e975afefca9fc46434fc89b4d969",
            ),
            (
                "sampled",
                pattern(3_000_001),
                "q1:284370a6a1778594aa4ec2bf01e0cb85640d450632129088d77be4d5450e0273",
            ),
            (
                "silent",
                vec![0; 1_048_576],
                "q1:17fd61a3286725bdc7d030a9dbb43838121c788da9f314b4a427ab4d7bf38443",
            ),
            (
                "three varied chunks, read whole",
                mostly_silent(3),
                "q1:86e067709dba9ee131b96c1b90390905ba2c6fe6310128dda2c73e18359775a3",
            ),
            (
                "four varied chunks, sampled",
                mostly_silent(4),
                "q1:80c69edbf7234ed5f4487348b54e5cede69053c785a36ce43fcc04f2f32b4767",
            ),
        ];
        for (name, bytes, expected) in cases {
            assert_eq!(id_of(&bytes), expected, "{name}");
        }
    }

    #[test]
    fn full_hash_is_plain_blake3() {
        let cases = [
            (
                vec![],
                "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
            ),
            (
                pattern(3_000_001),
                "92735b94b606a5e589b3662bf921432ddc1c9a66fd106556ec49e94b517b3617",
            ),
        ];
        for (bytes, expected) in cases {
            assert_eq!(full_hash(&bytes).as_str(), expected);
        }
    }

    #[test]
    fn name_and_date_do_not_matter() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("A.MP4"), dir.path().join("B copy.MOV"));
        std::fs::write(&a, pattern(2_000_000)).unwrap();
        std::fs::write(&b, pattern(2_000_000)).unwrap();
        let old = SystemTime::now() - Duration::from_secs(1_000_000);
        File::options()
            .write(true)
            .open(&b)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(
            quick_fingerprint(&a).unwrap(),
            quick_fingerprint(&b).unwrap()
        );
    }

    #[test]
    fn damage_between_the_chunks_shows_only_in_the_full_hash() {
        let good = pattern(3_000_001);
        let mut damaged = good.clone();
        damaged[100_000] ^= 1;
        assert_eq!(id_of(&good), id_of(&damaged));
        assert_ne!(full_hash(&good), full_hash(&damaged));
    }

    #[test]
    fn silent_files_of_one_size_differ_if_any_byte_does() {
        let silent = vec![0; 1_500_000];
        let mut click = silent.clone();
        click[100_000] = 1;
        assert_ne!(id_of(&silent), id_of(&click));
    }

    #[test]
    fn a_file_changed_while_being_read_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.MP4");
        type Change = fn(&Path);
        let changes: [(&str, Change); 3] = [
            ("grown", |p| {
                File::options()
                    .append(true)
                    .open(p)
                    .unwrap()
                    .write_all(b"more")
                    .unwrap()
            }),
            ("modified time only", |p| {
                let file = File::options().write(true).open(p).unwrap();
                file.set_modified(SystemTime::UNIX_EPOCH).unwrap()
            }),
            ("replaced", |p| {
                let new = p.with_extension("new");
                std::fs::write(&new, "abc").unwrap();
                std::fs::rename(new, p).unwrap()
            }),
        ];
        for (name, change) in changes {
            std::fs::write(&path, "abc").unwrap();
            let result = read_unchanged(&path, |_, _| {
                change(&path);
                Ok(())
            });
            let error = result.unwrap_err().to_string();
            assert!(error.contains("changed while"), "{name}: {error}");
        }
        assert!(read_unchanged(&path, |_, size| Ok(size)).is_ok());
    }

    #[test]
    fn folders_and_absent_files_fail() {
        let dir = tempfile::tempdir().unwrap();
        assert!(quick_fingerprint(dir.path()).is_err());
        let known = quick_fingerprint(write(b"abc").path()).unwrap().file;
        assert!(check_copy(&dir.path().join("none"), &known, |_| Ok(())).is_err());
    }

    #[test]
    fn a_full_read_longer_than_its_buffers_matches_one_pass() {
        let bytes = pattern((READ * (AHEAD + 2) + 17) as u64);
        assert_eq!(full_hash(&bytes), blake3::hash(&bytes).into());
        let blank = vec![0; READ + 1];
        assert_eq!(full_hash(&blank), blake3::hash(&blank).into());
    }

    #[test]
    fn a_copy_that_is_no_longer_the_cataloged_file_gets_no_hash() {
        let file = write(&pattern(3_000_001));
        let known = quick_fingerprint(file.path()).unwrap().file;
        let mut other_end = pattern(3_000_001);
        other_end[3_000_000] ^= 1;
        let mut blank = vec![0; 3_000_001];
        blank[100_000] = 1;
        for changed in [pattern(3_000_000), other_end, blank, vec![]] {
            std::fs::write(file.path(), changed).unwrap();
            let got = check_copy(file.path(), &known, |_| Ok(())).unwrap();
            assert_eq!(got, None);
        }
        let small = write(b"abc");
        let known = quick_fingerprint(small.path()).unwrap().file;
        std::fs::write(small.path(), "abd").unwrap();
        assert_eq!(check_copy(small.path(), &known, |_| Ok(())).unwrap(), None);
    }

    #[test]
    fn a_full_read_stops_when_told_to() {
        let file = write(&pattern(3_000_001));
        let known = quick_fingerprint(file.path()).unwrap().file;
        let error = check_copy(file.path(), &known, |_| anyhow::bail!("enough")).unwrap_err();
        assert!(format!("{error:#}").contains("enough"));
    }

    #[test]
    #[ignore = "measures this Mac; run by hand with --release and SPEED_FILE set to a large file"]
    fn print_hashing_speed() {
        let path = std::env::var("SPEED_FILE").unwrap();
        let path = Path::new(&path);
        let mb_per_s = |bytes: u64, t: Duration| bytes as f64 / 1e6 / t.as_secs_f64();
        for _ in 0..3 {
            let (bytes, ahead) = measure_speed(path, u64::MAX).unwrap();
            let file = File::open(path).unwrap();
            read_from_drive(&file, bytes).unwrap();
            let mut read_only = Duration::ZERO;
            let started = Instant::now();
            let mut hasher = blake3::Hasher::new();
            let mut buffer = vec![0; READ];
            let mut at = 0;
            while at < bytes {
                let reading = Instant::now();
                let n = file.read_at(&mut buffer, at).unwrap();
                read_only += reading.elapsed();
                hasher.update(&buffer[..n]);
                at += n as u64;
            }
            let in_turn = started.elapsed();
            println!(
                "read {:.0}, hash {:.0}, in turn {:.0}, at the same time {:.0} MB/s",
                mb_per_s(bytes, read_only),
                mb_per_s(bytes, in_turn - read_only),
                mb_per_s(bytes, in_turn),
                mb_per_s(bytes, ahead)
            );
        }
    }
}
