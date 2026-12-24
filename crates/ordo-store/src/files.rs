//! Ids, random suffixes, timestamps and atomic writes (spec section 4.3).

use std::io::{self, Write};
use std::path::Path;

use jiff::Timestamp;

/// `n` random bytes from the OS RNG, as lowercase hex.
pub fn random_hex(n: usize) -> io::Result<String> {
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// A sortable id: `<prefix>-<UTC yyyymmddThhmmssZ>-<4 hex>` (`r` for runs, `s` for submissions).
pub fn new_id(prefix: char, now: Timestamp, suffix: &str) -> String {
    format!("{prefix}-{}-{suffix}", now.strftime("%Y%m%dT%H%M%SZ"))
}

/// The first id that `free` accepts, each with another suffix. An id has 16 random bits, so two of
/// one second can be the same.
pub fn free_id(
    prefix: char,
    suffix: &mut dyn FnMut() -> io::Result<String>,
    free: &mut dyn FnMut(&str) -> io::Result<bool>,
) -> io::Result<String> {
    for _ in 0..1000 {
        let id = new_id(prefix, Timestamp::now(), &suffix()?);
        if free(&id)? {
            return Ok(id);
        }
    }
    Err(io::Error::other("no free id in 1000 tries"))
}

/// A timestamp for journals and records: UTC, RFC 3339, milliseconds.
pub fn rfc3339(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Whether `id` has the shape of an ordo id with `prefix`.
pub fn is_id(prefix: char, id: &str) -> bool {
    let b = id.as_bytes();
    let shape = b.len() == 23 && b[0] == prefix as u8 && b[1] == b'-' && b[10] == b'T';
    shape
        && b[17] == b'Z'
        && b[18] == b'-'
        && id[2..10].bytes().all(|c| c.is_ascii_digit())
        && id[11..17].bytes().all(|c| c.is_ascii_digit())
        && id[19..]
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// Writes `bytes` to `target` atomically: `<tmp_dir>/<name>.<random>`, flushed to disk, then
/// renamed over the target.
pub fn write_atomic(tmp_dir: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(tmp_dir)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = target
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let tmp = tmp_dir.join(format!("{name}.{}", random_hex(4)?));
    let written = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_id_is_replaced_by_a_new_one() {
        let mut given = ["0001", "0001", "0002"].iter();
        let mut next = || Ok((*given.next().unwrap_or(&"ffff")).to_owned());
        let mut free = |id: &str| Ok(!id.ends_with("0001"));
        let id = free_id('r', &mut next, &mut free).unwrap_or_else(|e| panic!("{e}"));
        assert!(is_id('r', &id) && id.ends_with("-0002"), "{id}");
        assert!(free_id('r', &mut next, &mut |_| Ok(false)).is_err());
        let failed = free_id('r', &mut next, &mut |_| Err(io::Error::other("x")));
        assert!(failed.is_err_and(|e| e.to_string() == "x"));
    }

    #[test]
    fn ids_sort_by_time_and_have_the_documented_shape() {
        let t: Timestamp = "2026-12-18T22:15:03Z"
            .parse()
            .unwrap_or_else(|e| panic!("{e}"));
        let id = new_id('r', t, "7f3a");
        assert_eq!(id, "r-20261218T221503Z-7f3a");
        assert!(is_id('r', &id));
        assert!(!is_id('s', &id));
        assert!(!is_id('r', "r-20261218T221503Z-7F3A"));
        assert!(!is_id('r', "r-../../x"));
        assert_eq!(rfc3339(t), "2026-12-18T22:15:03.000Z");
        assert_eq!(random_hex(2).map(|h| h.len()).ok(), Some(4));
    }

    #[test]
    fn an_atomic_write_replaces_the_target_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("ordo-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tmp = dir.join("tmp");
        let target = dir.join("a").join("x.json");
        write_atomic(&tmp, &target, b"one").unwrap_or_else(|e| panic!("{e}"));
        write_atomic(&tmp, &target, b"two").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(std::fs::read(&target).ok(), Some(b"two".to_vec()));
        assert_eq!(std::fs::read_dir(&tmp).map(|d| d.count()).ok(), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
