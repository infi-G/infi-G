//! Persistent disk cache for streamed audio.
//!
//! The loader normally spools a stream into a temporary file that is deleted
//! when playback lets go, so every replay downloads the same track again.
//! Completed downloads are copied here into `<data_dir>/cache/audio/<key>.m4a`
//! and later loads open the cached file directly: no resolve, no network.
//!
//! The cache is bounded by [`MAX_CACHE_BYTES`]. When a write pushes it over
//! the cap, the least recently used files are removed until it fits.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Total bytes the audio cache may hold before old files are evicted.
pub const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
/// The cache is pruned down to this size once it passes the cap.
const PRUNE_TO_BYTES: u64 = MAX_CACHE_BYTES / 4 * 3;

/// A directory of completed stream downloads keyed by track id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioCache {
    dir: PathBuf,
}

impl AudioCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Path of the cached file for `track_id`, whether or not it exists.
    pub fn path_for(&self, track_id: &str) -> PathBuf {
        self.dir.join(format!("{}.m4a", cache_key(track_id)))
    }

    /// Return the cached file for `track_id` when it exists and is not empty.
    /// A hit refreshes the file's timestamp so eviction is least-recently-used.
    pub fn get(&self, track_id: &str) -> Option<PathBuf> {
        let path = self.path_for(track_id);
        let meta = fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() == 0 {
            return None;
        }
        touch(&path);
        Some(path)
    }

    /// Copy a completed spool into the cache. The write is atomic: the bytes
    /// go to a temporary file first and only replace the target after a full
    /// copy. Best effort pruning runs after the file is in place.
    pub fn store_copy(&self, track_id: &str, source: &Path) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.dir)?;
        let key = cache_key(track_id);
        let target = self.dir.join(format!("{key}.m4a"));
        let tmp = self.dir.join(format!(
            ".{key}.{}.{}.tmp",
            std::process::id(),
            nanos()
        ));
        if let Err(error) = fs::copy(source, &tmp) {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        // Windows refuses to rename over an existing file.
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        if let Err(error) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        let _ = self.prune();
        Ok(target)
    }

    pub fn remove(&self, track_id: &str) {
        let _ = fs::remove_file(self.path_for(track_id));
    }

    /// Evict least-recently-used files until the directory fits [`MAX_CACHE_BYTES`].
    pub fn prune(&self) -> io::Result<usize> {
        self.prune_to(MAX_CACHE_BYTES, PRUNE_TO_BYTES)
    }

    fn prune_to(&self, max_bytes: u64, target_bytes: u64) -> io::Result<usize> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error),
        };

        let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
        let mut total = 0u64;

        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.ends_with(".m4a") || name.starts_with('.') {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(meta.len());
            files.push((path, modified, meta.len()));
        }

        if total <= max_bytes {
            return Ok(0);
        }

        files.sort_by_key(|(_, modified, _)| *modified);
        let mut removed = 0;
        for (path, _, len) in files {
            if total <= target_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Stable 64-bit FNV-1a hash of the track id, used as the file name. Track ids
/// contain `:` and arbitrary characters and a hash always gives a safe path.
fn cache_key(track_id: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in track_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn touch(path: &Path) {
    let _ = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()));
}

fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_cache(name: &str) -> (AudioCache, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "infi-g-audio-cache-{name}-{}-{}",
            std::process::id(),
            nanos()
        ));
        (AudioCache::new(dir.join("audio")), dir)
    }

    #[test]
    fn stored_bytes_are_returned_and_removed() {
        let (cache, root) = temp_cache("roundtrip");
        let source = root.join("source.m4a");
        fs::create_dir_all(&root).expect("dir");
        fs::write(&source, b"audio-bytes").expect("write");

        let stored = cache.store_copy("yt:abc", &source).expect("store");
        assert_eq!(fs::read(&stored).expect("read"), b"audio-bytes");
        assert_eq!(cache.get("yt:abc"), Some(stored));
        assert_eq!(cache.get("yt:missing"), None);

        cache.remove("yt:abc");
        assert_eq!(cache.get("yt:abc"), None);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn different_tracks_get_different_files_and_the_same_track_reuses_one() {
        let (cache, root) = temp_cache("keys");
        let source = root.join("source.m4a");
        fs::create_dir_all(&root).expect("dir");
        fs::write(&source, b"one").expect("write");

        let a = cache.store_copy("yt:abc", &source).expect("store a");
        let b = cache.store_copy("yt:def", &source).expect("store b");
        assert_ne!(a, b);

        fs::write(&source, b"two").expect("rewrite");
        let again = cache.store_copy("yt:abc", &source).expect("replace");
        assert_eq!(again, a);
        assert_eq!(fs::read(&a).expect("read"), b"two");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_evicts_the_oldest_files_first() {
        let (cache, root) = temp_cache("prune");
        let source = root.join("source.m4a");
        fs::create_dir_all(&root).expect("dir");
        fs::write(&source, b"1234").expect("write");

        let oldest = cache.store_copy("yt:old", &source).expect("old");
        let middle = cache.store_copy("yt:mid", &source).expect("mid");
        let newest = cache.store_copy("yt:new", &source).expect("new");

        let base = SystemTime::UNIX_EPOCH;
        for (path, seconds) in [(&oldest, 100), (&middle, 200), (&newest, 300)] {
            let file = fs::OpenOptions::new().write(true).open(path).expect("open");
            file.set_modified(base + Duration::from_secs(seconds)).expect("mtime");
        }

        // Three 4-byte files = 12 bytes; cap 8 evicts the oldest one only.
        let removed = cache.prune_to(8, 8).expect("prune");
        assert_eq!(removed, 1);
        assert!(!oldest.exists());
        assert!(middle.exists());
        assert!(newest.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
