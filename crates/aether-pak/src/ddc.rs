//! Local derived-data cache (DDC): content-addressed blobs in a directory, size-bounded LRU.
//!
//! A key is the SHA-256 of everything that influences a derived result (source bytes, import
//! settings, cooker version, target). A blob file is `sha256(payload) || payload`, so a torn or
//! bit-rotted file is detected on read, deleted, and treated as a miss. Writes go to a unique
//! temporary name and are renamed into place, which makes concurrent writers safe. Recency is the
//! file modification time, refreshed on every hit; [`Ddc::trim`] evicts the oldest blobs until
//! the directory fits the budget.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Derive a cache key from ordered parts. Each part is length-prefixed so `("ab","c")` and
/// `("a","bc")` cannot collide.
pub fn derive_key(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().into()
}

fn hex(key: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in key {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Result of a [`Ddc::trim`] pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrimReport {
    pub blobs_before: usize,
    pub bytes_before: u64,
    pub blobs_evicted: usize,
    pub bytes_evicted: u64,
    pub bytes_after: u64,
}

/// Hit/miss counters for one cook run.
#[derive(Debug, Default)]
pub struct DdcCounters {
    pub hits: AtomicU64,
    pub misses: AtomicU64,
    pub corrupt: AtomicU64,
}

pub struct Ddc {
    root: PathBuf,
    max_bytes: u64,
    tmp_seq: AtomicU64,
    pub counters: DdcCounters,
}

impl Ddc {
    /// Open (creating if needed) a cache rooted at `root` holding at most `max_bytes`.
    pub fn open(root: &Path, max_bytes: u64) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self {
            root: root.to_path_buf(),
            max_bytes,
            tmp_seq: AtomicU64::new(0),
            counters: DdcCounters::default(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn blob_path(&self, key: &[u8; 32]) -> PathBuf {
        let h = hex(key);
        self.root.join(&h[0..2]).join(&h[2..])
    }

    /// Fetch a blob. Corrupt blobs are removed and reported as a miss.
    pub fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let path = self.blob_path(key);
        let data = match fs::read(&path) {
            Ok(d) => d,
            Err(_) => {
                self.counters.misses.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        };
        if data.len() < 32 || Sha256::digest(&data[32..]).as_slice() != &data[..32] {
            let _ = fs::remove_file(&path);
            self.counters.corrupt.fetch_add(1, Ordering::Relaxed);
            self.counters.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        // Refresh recency. Failure only makes eviction slightly less accurate.
        if let Ok(f) = fs::OpenOptions::new().write(true).open(&path) {
            let _ = f.set_modified(SystemTime::now());
        }
        self.counters.hits.fetch_add(1, Ordering::Relaxed);
        let mut data = data;
        data.drain(..32);
        Some(data)
    }

    /// True when a blob exists (no payload read, no integrity check, no recency refresh).
    pub fn contains(&self, key: &[u8; 32]) -> bool {
        self.blob_path(key).is_file()
    }

    /// Store a blob atomically.
    pub fn put(&self, key: &[u8; 32], payload: &[u8]) -> io::Result<()> {
        let path = self.blob_path(key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("tmp{}_{seq}", std::process::id()));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(Sha256::digest(payload).as_slice())?;
            f.write_all(payload)?;
        }
        match fs::rename(&tmp, &path) {
            Ok(()) => Ok(()),
            Err(e) => {
                // Another writer won the race (Windows refuses to replace an open file).
                let _ = fs::remove_file(&tmp);
                if path.is_file() {
                    Ok(())
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Evict least-recently-used blobs until the cache fits `max_bytes`.
    pub fn trim(&self) -> io::Result<TrimReport> {
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for shard in fs::read_dir(&self.root)? {
            let shard = shard?;
            if !shard.file_type()?.is_dir() {
                continue;
            }
            for f in fs::read_dir(shard.path())? {
                let f = f?;
                let md = f.metadata()?;
                if md.is_file() {
                    files.push((
                        md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        md.len(),
                        f.path(),
                    ));
                }
            }
        }
        let mut report = TrimReport {
            blobs_before: files.len(),
            bytes_before: files.iter().map(|f| f.1).sum(),
            ..Default::default()
        };
        let mut total = report.bytes_before;
        // Oldest first; ties broken by path so the result is deterministic.
        files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
        for (_, len, path) in files {
            if total <= self.max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
                report.blobs_evicted += 1;
                report.bytes_evicted += len;
            }
        }
        report.bytes_after = total;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tmp(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aether_ddc_{label}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn put_get_roundtrip_and_miss() {
        let dir = tmp("rt");
        let ddc = Ddc::open(&dir, 1 << 20).unwrap();
        let k = derive_key(&[b"src", b"settings"]);
        assert!(ddc.get(&k).is_none());
        ddc.put(&k, b"cooked bytes").unwrap();
        assert_eq!(ddc.get(&k).unwrap(), b"cooked bytes");
        assert_eq!(ddc.counters.hits.load(Ordering::Relaxed), 1);
        assert_eq!(ddc.counters.misses.load(Ordering::Relaxed), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_are_length_prefixed() {
        assert_ne!(derive_key(&[b"ab", b"c"]), derive_key(&[b"a", b"bc"]));
        assert_ne!(derive_key(&[b"a"]), derive_key(&[b"a", b""]));
    }

    #[test]
    fn corrupt_blob_is_dropped_as_a_miss() {
        let dir = tmp("corrupt");
        let ddc = Ddc::open(&dir, 1 << 20).unwrap();
        let k = derive_key(&[b"x"]);
        ddc.put(&k, b"hello world").unwrap();
        let p = ddc.blob_path(&k);
        let mut raw = fs::read(&p).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        fs::write(&p, raw).unwrap();
        assert!(ddc.get(&k).is_none());
        assert!(!p.exists(), "corrupt blob must be removed");
        assert_eq!(ddc.counters.corrupt.load(Ordering::Relaxed), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trim_evicts_least_recently_used_first() {
        let dir = tmp("lru");
        let ddc = Ddc::open(&dir, 250).unwrap();
        let keys: Vec<[u8; 32]> = (0u8..4).map(|i| derive_key(&[&[i]])).collect();
        for k in &keys {
            ddc.put(k, &[7u8; 68]).unwrap(); // 100 bytes on disk each
        }
        // Make recency explicit: key0 oldest .. key3 newest, then touch key0 via a hit.
        let now = SystemTime::now();
        for (i, k) in keys.iter().enumerate() {
            let f = fs::OpenOptions::new().write(true).open(ddc.blob_path(k)).unwrap();
            f.set_modified(now - Duration::from_secs(1000 - i as u64 * 100)).unwrap();
        }
        assert!(ddc.get(&keys[0]).is_some()); // key0 becomes the newest
        let r = ddc.trim().unwrap();
        assert_eq!(r.blobs_before, 4);
        assert_eq!(r.blobs_evicted, 2);
        assert!(r.bytes_after <= 250);
        assert!(ddc.contains(&keys[0]), "recently used blob must survive");
        assert!(ddc.contains(&keys[3]));
        assert!(!ddc.contains(&keys[1]));
        assert!(!ddc.contains(&keys[2]));
        let _ = fs::remove_dir_all(&dir);
    }
}
