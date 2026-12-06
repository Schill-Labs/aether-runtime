//! APAK v3 archive format.
//!
//! ```text
//! header (128 bytes)
//!    0  magic "APAK"            4  version = 3          8  flags (1 encrypted, 2 patch)
//!   12  entry_count u32        16  toc_offset u64      24  toc_stored_len u64
//!   32  toc_raw_len u64        40  toc_nonce [12]      52  reserved (0)
//!   56  toc_sha256 [32]        88  base_id [32] (patch paks: id of the pak this one mounts over)
//!  120  reserved (0)
//! payload: entries, each starting on a 64-byte boundary
//! toc: per entry  name_len u16, name, offset u64, stored_len u64, raw_len u64, codec u8,
//!                 flags u8 (1 = tombstone), nonce [12], sha256(raw) [32]
//! ```
//!
//! The pak id is `toc_sha256`. Integrity is SHA-256 over the raw bytes of every entry. When a key
//! is given, each entry is sealed with ChaCha20-Poly1305 (fresh random nonce, AAD = name plus raw
//! hash) and the table of contents is sealed too (AAD = header fields), so names and sizes leak
//! nothing. Unencrypted paks are integrity-checked, not tamper-proof: anyone can rewrite the
//! hashes. Use encryption (authenticated) when tamper-resistance matters.
//!
//! Reads go through a memory map: an unencrypted, uncompressed entry is returned as a borrowed
//! slice of the mapping with no copy.

use chacha20poly1305::aead::{Aead, Generate, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use memmap2::Mmap;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const PAK_MAGIC: &[u8; 4] = b"APAK";
pub const PAK_VERSION: u32 = 3;
const HEADER_LEN: usize = 128;
const FLAG_ENCRYPTED: u32 = 1;
const FLAG_PATCH: u32 = 2;
const ENTRY_ALIGN: u64 = 64;
const TAG_LEN: usize = 16;
const ENTRY_FLAG_TOMBSTONE: u8 = 1;

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompressionMode {
    /// Store everything raw (fastest to cook, maps zero-copy).
    None,
    /// LZ4 each entry when it shrinks by at least 6 percent, otherwise store raw.
    Lz4,
}

#[derive(Clone)]
pub struct WriterOptions {
    pub compression: CompressionMode,
    /// Title key. `Some` produces an encrypted pak.
    pub key: Option<[u8; 32]>,
    /// `Some(base_id)` marks this as a patch pak that mounts over the pak with that id.
    pub base_id: Option<[u8; 32]>,
    /// `fsync` the finished file. Off by default: a cook writes to a temp name and renames, so a
    /// crash just means recooking, and the sync costs seconds on a multi-hundred-MB pak.
    pub fsync: bool,
}

impl Default for WriterOptions {
    fn default() -> Self {
        Self {
            compression: CompressionMode::Lz4,
            key: None,
            base_id: None,
            fsync: false,
        }
    }
}

impl std::fmt::Debug for WriterOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriterOptions")
            .field("compression", &self.compression)
            .field("encrypted", &self.key.is_some())
            .field("patch", &self.base_id.is_some())
            .finish()
    }
}

/// An entry that is compressed, hashed and sealed, ready to be appended. Building these is pure
/// and can run on many threads; only [`PakWriter::append`] touches the file.
pub struct PreparedEntry {
    name: String,
    stored: Vec<u8>,
    raw_len: u64,
    codec: u8,
    flags: u8,
    nonce: [u8; 12],
    sha: [u8; 32],
}

impl PreparedEntry {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn stored_len(&self) -> usize {
        self.stored.len()
    }
}

fn entry_aad(name: &str, sha: &[u8; 32]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(name.len() + 32);
    aad.extend_from_slice(name.as_bytes());
    aad.extend_from_slice(sha);
    aad
}

fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], msg: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    cipher
        .encrypt(&Nonce::from(*nonce), Payload { msg, aad })
        .map_err(|_| "pak encryption failed".to_string())
}

fn open_sealed(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    msg: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    cipher
        .decrypt(&Nonce::from(*nonce), Payload { msg, aad })
        .map_err(|_| "pak authentication failed (wrong key or tampered data)".to_string())
}

/// A fresh 256-bit title key from the OS CSPRNG.
pub fn random_key() -> [u8; 32] {
    let k = Key::generate();
    let mut out = [0u8; 32];
    out.copy_from_slice(k.as_slice());
    out
}

fn fresh_nonce() -> [u8; 12] {
    let n = Nonce::generate();
    let mut out = [0u8; 12];
    out.copy_from_slice(n.as_slice());
    out
}

/// Compress, hash and (optionally) seal one entry.
pub fn prepare_entry(
    name: &str,
    raw: &[u8],
    opts: &WriterOptions,
) -> Result<PreparedEntry, String> {
    if name.is_empty() || name.len() > u16::MAX as usize {
        return Err(format!("invalid pak entry name length {}", name.len()));
    }
    let sha = sha256(raw);
    let (mut stored, codec) = match opts.compression {
        CompressionMode::Lz4 if raw.len() >= 64 => {
            let c = lz4_flex::block::compress(raw);
            if (c.len() as u64) * 100 <= (raw.len() as u64) * 94 {
                (c, 1u8)
            } else {
                (raw.to_vec(), 0u8)
            }
        }
        _ => (raw.to_vec(), 0u8),
    };
    let mut nonce = [0u8; 12];
    if let Some(key) = &opts.key {
        nonce = fresh_nonce();
        let sealed = seal(key, &nonce, &entry_aad(name, &sha), &stored)?;
        stored = sealed;
    }
    Ok(PreparedEntry {
        name: name.to_string(),
        stored,
        raw_len: raw.len() as u64,
        codec,
        flags: 0,
        nonce,
        sha,
    })
}

/// A patch-pak tombstone: hides `name` from the layers below.
pub fn tombstone_entry(name: &str) -> PreparedEntry {
    PreparedEntry {
        name: name.to_string(),
        stored: Vec::new(),
        raw_len: 0,
        codec: 0,
        flags: ENTRY_FLAG_TOMBSTONE,
        nonce: [0; 12],
        sha: [0; 32],
    }
}

#[derive(Clone, Debug)]
struct TocEntry {
    offset: u64,
    stored_len: u64,
    raw_len: u64,
    codec: u8,
    flags: u8,
    nonce: [u8; 12],
    sha: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PakSummary {
    pub path: PathBuf,
    pub id: [u8; 32],
    pub entries: usize,
    pub raw_bytes: u64,
    pub stored_bytes: u64,
    pub file_bytes: u64,
}

pub struct PakWriter {
    path: PathBuf,
    out: BufWriter<File>,
    pos: u64,
    opts: WriterOptions,
    toc: BTreeMap<String, TocEntry>,
    raw_bytes: u64,
    stored_bytes: u64,
}

fn pad_to_align(out: &mut BufWriter<File>, pos: &mut u64) -> std::io::Result<()> {
    let rem = *pos % ENTRY_ALIGN;
    if rem != 0 {
        let pad = (ENTRY_ALIGN - rem) as usize;
        out.write_all(&[0u8; ENTRY_ALIGN as usize][..pad])?;
        *pos += pad as u64;
    }
    Ok(())
}

impl PakWriter {
    pub fn create(path: &Path, opts: WriterOptions) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create '{}': {e}", parent.display()))?;
        }
        let file = File::create(path).map_err(|e| format!("create '{}': {e}", path.display()))?;
        let mut out = BufWriter::with_capacity(1 << 20, file);
        out.write_all(&[0u8; HEADER_LEN])
            .map_err(|e| format!("write '{}': {e}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            out,
            pos: HEADER_LEN as u64,
            opts,
            toc: BTreeMap::new(),
            raw_bytes: 0,
            stored_bytes: 0,
        })
    }

    pub fn options(&self) -> &WriterOptions {
        &self.opts
    }

    pub fn append(&mut self, e: PreparedEntry) -> Result<(), String> {
        if self.toc.contains_key(&e.name) {
            return Err(format!("duplicate pak entry '{}'", e.name));
        }
        let io = |err: std::io::Error| format!("write '{}': {err}", self.path.display());
        pad_to_align(&mut self.out, &mut self.pos).map_err(io)?;
        let offset = self.pos;
        self.out.write_all(&e.stored).map_err(io)?;
        self.pos += e.stored.len() as u64;
        self.raw_bytes += e.raw_len;
        self.stored_bytes += e.stored.len() as u64;
        self.toc.insert(
            e.name,
            TocEntry {
                offset,
                stored_len: e.stored.len() as u64,
                raw_len: e.raw_len,
                codec: e.codec,
                flags: e.flags,
                nonce: e.nonce,
                sha: e.sha,
            },
        );
        Ok(())
    }

    /// Prepare (single-threaded) and append.
    pub fn add(&mut self, name: &str, raw: &[u8]) -> Result<(), String> {
        let p = prepare_entry(name, raw, &self.opts)?;
        self.append(p)
    }

    pub fn add_tombstone(&mut self, name: &str) -> Result<(), String> {
        if self.opts.base_id.is_none() {
            return Err("tombstones are only valid in patch paks".to_string());
        }
        self.append(tombstone_entry(name))
    }

    pub fn finish(mut self) -> Result<PakSummary, String> {
        let io = |err: std::io::Error| format!("write '{}': {err}", self.path.display());
        pad_to_align(&mut self.out, &mut self.pos).map_err(io)?;
        let toc_offset = self.pos;

        let mut toc = Vec::new();
        for (name, e) in &self.toc {
            toc.extend_from_slice(&(name.len() as u16).to_le_bytes());
            toc.extend_from_slice(name.as_bytes());
            toc.extend_from_slice(&e.offset.to_le_bytes());
            toc.extend_from_slice(&e.stored_len.to_le_bytes());
            toc.extend_from_slice(&e.raw_len.to_le_bytes());
            toc.push(e.codec);
            toc.push(e.flags);
            toc.extend_from_slice(&e.nonce);
            toc.extend_from_slice(&e.sha);
        }
        let toc_raw_len = toc.len() as u64;

        let mut flags = 0u32;
        if self.opts.key.is_some() {
            flags |= FLAG_ENCRYPTED;
        }
        if self.opts.base_id.is_some() {
            flags |= FLAG_PATCH;
        }
        let base_id = self.opts.base_id.unwrap_or([0; 32]);
        let toc_nonce = if self.opts.key.is_some() { fresh_nonce() } else { [0; 12] };

        // Header fields that are known before the TOC is sealed (the TOC length changes by the
        // tag size when encrypted).
        let toc_stored_len = toc_raw_len + if self.opts.key.is_some() { TAG_LEN as u64 } else { 0 };
        let mut header = [0u8; HEADER_LEN];
        header[0..4].copy_from_slice(PAK_MAGIC);
        header[4..8].copy_from_slice(&PAK_VERSION.to_le_bytes());
        header[8..12].copy_from_slice(&flags.to_le_bytes());
        header[12..16].copy_from_slice(&(self.toc.len() as u32).to_le_bytes());
        header[16..24].copy_from_slice(&toc_offset.to_le_bytes());
        header[24..32].copy_from_slice(&toc_stored_len.to_le_bytes());
        header[32..40].copy_from_slice(&toc_raw_len.to_le_bytes());
        header[40..52].copy_from_slice(&toc_nonce);
        header[88..120].copy_from_slice(&base_id);

        let toc_stored = match &self.opts.key {
            Some(key) => seal(key, &toc_nonce, &toc_aad(&header), &toc)?,
            None => toc,
        };
        debug_assert_eq!(toc_stored.len() as u64, toc_stored_len);
        let id = sha256(&toc_stored);
        header[56..88].copy_from_slice(&id);

        self.out.write_all(&toc_stored).map_err(io)?;
        self.pos += toc_stored.len() as u64;
        let mut file = self
            .out
            .into_inner()
            .map_err(|e| format!("flush '{}': {}", self.path.display(), e.error()))?;
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.write_all(&header))
            .and_then(|_| if self.opts.fsync { file.sync_all() } else { file.flush() })
            .map_err(|e| format!("finalize '{}': {e}", self.path.display()))?;
        Ok(PakSummary {
            path: self.path,
            id,
            entries: self.toc.len(),
            raw_bytes: self.raw_bytes,
            stored_bytes: self.stored_bytes,
            file_bytes: self.pos,
        })
    }
}

/// AAD for the sealed TOC: every header field except the id (which is derived from the TOC).
fn toc_aad(header: &[u8; HEADER_LEN]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(56 + 32);
    aad.extend_from_slice(&header[0..56]);
    aad.extend_from_slice(&header[88..120]);
    aad
}

enum Backing {
    Mapped(Mmap),
    Owned(Vec<u8>),
}

impl Backing {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Mapped(m) => m,
            Self::Owned(v) => v,
        }
    }
}

/// How a name resolves inside one pak.
pub enum Lookup<'a> {
    Found(&'a EntryInfo),
    Deleted,
    Absent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryInfo {
    pub raw_len: u64,
    pub stored_len: u64,
    pub compressed: bool,
    pub sha256: [u8; 32],
    tombstone: bool,
    toc: TocKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TocKey {
    offset: u64,
    nonce: [u8; 12],
}

pub struct Pak {
    backing: Backing,
    entries: BTreeMap<String, EntryInfo>,
    key: Option<Zeroizing<[u8; 32]>>,
    id: [u8; 32],
    base_id: Option<[u8; 32]>,
}

impl Pak {
    /// Memory-map `path`. `key` is required for encrypted paks and ignored otherwise.
    pub fn open(path: &Path, key: Option<&[u8; 32]>) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open '{}': {e}", path.display()))?;
        // SAFETY: the mapping is read-only. Concurrent truncation of a shipped pak by another
        // process is outside the threat model (the same holds for any mmap-based loader).
        let map = unsafe { Mmap::map(&file) }
            .map_err(|e| format!("mmap '{}': {e}", path.display()))?;
        Self::from_backing(Backing::Mapped(map), key)
    }

    /// Parse an in-memory pak (tests, embedded paks).
    pub fn from_bytes(bytes: Vec<u8>, key: Option<&[u8; 32]>) -> Result<Self, String> {
        Self::from_backing(Backing::Owned(bytes), key)
    }

    /// True when `bytes` starts with an APAK v3 header.
    pub fn is_v3(bytes: &[u8]) -> bool {
        bytes.len() >= 8
            && &bytes[0..4] == PAK_MAGIC
            && u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) == PAK_VERSION
    }

    fn from_backing(backing: Backing, key: Option<&[u8; 32]>) -> Result<Self, String> {
        let bytes = backing.bytes();
        if bytes.len() < HEADER_LEN {
            return Err("pak shorter than its 128-byte header".to_string());
        }
        if &bytes[0..4] != PAK_MAGIC {
            return Err("invalid pak magic".to_string());
        }
        let mut header = [0u8; HEADER_LEN];
        header.copy_from_slice(&bytes[..HEADER_LEN]);
        let u32_at = |o: usize| u32::from_le_bytes(header[o..o + 4].try_into().expect("4 bytes"));
        let u64_at = |o: usize| u64::from_le_bytes(header[o..o + 8].try_into().expect("8 bytes"));
        let version = u32_at(4);
        if version != PAK_VERSION {
            return Err(format!("unsupported pak version {version} (expected {PAK_VERSION})"));
        }
        let flags = u32_at(8);
        if flags & !(FLAG_ENCRYPTED | FLAG_PATCH) != 0 {
            return Err(format!("unsupported pak flags {flags:#x}"));
        }
        if header[52..56] != [0; 4] || header[120..128] != [0; 8] {
            return Err("non-zero reserved header bytes".to_string());
        }
        let count = u32_at(12) as usize;
        let toc_offset = u64_at(16);
        let toc_stored_len = u64_at(24);
        let toc_raw_len = u64_at(32);
        let mut toc_nonce = [0u8; 12];
        toc_nonce.copy_from_slice(&header[40..52]);
        let mut id = [0u8; 32];
        id.copy_from_slice(&header[56..88]);
        let mut base = [0u8; 32];
        base.copy_from_slice(&header[88..120]);

        let toc_end = toc_offset
            .checked_add(toc_stored_len)
            .ok_or("pak TOC range overflows")?;
        if toc_offset < HEADER_LEN as u64 || toc_end > bytes.len() as u64 {
            return Err("pak TOC out of bounds (truncated file?)".to_string());
        }
        let toc_stored = &bytes[toc_offset as usize..toc_end as usize];
        if sha256(toc_stored) != id {
            return Err("pak table of contents hash mismatch (corrupt file)".to_string());
        }
        let encrypted = flags & FLAG_ENCRYPTED != 0;
        let toc: Cow<[u8]> = if encrypted {
            let key = key.ok_or("pak is encrypted: a key is required")?;
            Cow::Owned(open_sealed(key, &toc_nonce, &toc_aad(&header), toc_stored)?)
        } else {
            Cow::Borrowed(toc_stored)
        };
        if toc.len() as u64 != toc_raw_len {
            return Err("pak TOC length mismatch".to_string());
        }

        let mut entries = BTreeMap::new();
        let mut c = 0usize;
        let need = |c: usize, n: usize| -> Result<(), String> {
            if c + n > toc.len() {
                Err("truncated pak TOC".to_string())
            } else {
                Ok(())
            }
        };
        for _ in 0..count {
            need(c, 2)?;
            let name_len = u16::from_le_bytes([toc[c], toc[c + 1]]) as usize;
            c += 2;
            need(c, name_len + 8 * 3 + 2 + 12 + 32)?;
            let name = std::str::from_utf8(&toc[c..c + name_len])
                .map_err(|e| format!("invalid entry name: {e}"))?
                .to_string();
            c += name_len;
            let rd64 = |c: usize| u64::from_le_bytes(toc[c..c + 8].try_into().expect("8 bytes"));
            let offset = rd64(c);
            let stored_len = rd64(c + 8);
            let raw_len = rd64(c + 16);
            c += 24;
            let codec = toc[c];
            let eflags = toc[c + 1];
            c += 2;
            let mut nonce = [0u8; 12];
            nonce.copy_from_slice(&toc[c..c + 12]);
            c += 12;
            let mut sha = [0u8; 32];
            sha.copy_from_slice(&toc[c..c + 32]);
            c += 32;
            if codec > 1 || eflags & !ENTRY_FLAG_TOMBSTONE != 0 {
                return Err(format!("entry '{name}': unknown codec or flags"));
            }
            let end = offset
                .checked_add(stored_len)
                .ok_or_else(|| format!("entry '{name}': range overflows"))?;
            if end > toc_offset || (stored_len > 0 && offset < HEADER_LEN as u64) {
                return Err(format!("entry '{name}' exceeds the payload"));
            }
            if entries
                .insert(
                    name.clone(),
                    EntryInfo {
                        raw_len,
                        stored_len,
                        compressed: codec == 1,
                        sha256: sha,
                        tombstone: eflags & ENTRY_FLAG_TOMBSTONE != 0,
                        toc: TocKey { offset, nonce },
                    },
                )
                .is_some()
            {
                return Err(format!("duplicate entry '{name}' in pak TOC"));
            }
        }
        if c != toc.len() {
            return Err("trailing bytes in pak TOC".to_string());
        }
        Ok(Self {
            backing,
            entries,
            key: if encrypted { key.map(|k| Zeroizing::new(*k)) } else { None },
            id,
            base_id: (flags & FLAG_PATCH != 0).then_some(base),
        })
    }

    pub fn id(&self) -> [u8; 32] {
        self.id
    }

    pub fn id_hex(&self) -> String {
        to_hex(&self.id)
    }

    pub fn base_id(&self) -> Option<[u8; 32]> {
        self.base_id
    }

    pub fn is_patch(&self) -> bool {
        self.base_id.is_some()
    }

    pub fn is_encrypted(&self) -> bool {
        self.key.is_some()
    }

    pub fn is_mapped(&self) -> bool {
        matches!(self.backing, Backing::Mapped(_))
    }

    /// Number of live (non-tombstone) entries.
    pub fn len(&self) -> usize {
        self.entries.values().filter(|e| !e.tombstone).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|(_, e)| !e.tombstone)
            .map(|(n, _)| n.as_str())
    }

    pub fn tombstones(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|(_, e)| e.tombstone)
            .map(|(n, _)| n.as_str())
    }

    pub fn info(&self, name: &str) -> Option<&EntryInfo> {
        self.entries.get(name).filter(|e| !e.tombstone)
    }

    pub fn lookup(&self, name: &str) -> Lookup<'_> {
        match self.entries.get(name) {
            None => Lookup::Absent,
            Some(e) if e.tombstone => Lookup::Deleted,
            Some(e) => Lookup::Found(e),
        }
    }

    /// Read `name`, verifying its SHA-256. Unencrypted uncompressed entries borrow the mapping.
    pub fn get(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, String> {
        let Some(e) = self.info(name) else {
            return Ok(None);
        };
        self.read_entry(name, e, true).map(Some)
    }

    /// Like [`Pak::get`] but skips the SHA-256 check (still authenticates when encrypted).
    /// For hot paths that verified the pak at load with [`Pak::verify_all`].
    pub fn get_unverified(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, String> {
        let Some(e) = self.info(name) else {
            return Ok(None);
        };
        self.read_entry(name, e, false).map(Some)
    }

    fn read_entry(&self, name: &str, e: &EntryInfo, verify: bool) -> Result<Cow<'_, [u8]>, String> {
        let bytes = self.backing.bytes();
        let start = e.toc.offset as usize;
        let stored = &bytes[start..start + e.stored_len as usize];
        let sealed: Cow<[u8]> = match &self.key {
            Some(key) => Cow::Owned(open_sealed(
                key,
                &e.toc.nonce,
                &entry_aad(name, &e.sha256),
                stored,
            )?),
            None => Cow::Borrowed(stored),
        };
        let raw: Cow<[u8]> = if e.compressed {
            Cow::Owned(
                lz4_flex::block::decompress(&sealed, e.raw_len as usize)
                    .map_err(|err| format!("entry '{name}': lz4 decode failed: {err}"))?,
            )
        } else {
            sealed
        };
        if raw.len() as u64 != e.raw_len {
            return Err(format!("entry '{name}': size mismatch"));
        }
        if verify && sha256(&raw) != e.sha256 {
            return Err(format!("entry '{name}': SHA-256 mismatch (corrupt pak)"));
        }
        Ok(raw)
    }

    /// Verify every entry (decrypt, decompress, hash).
    pub fn verify_all(&self) -> Result<(), String> {
        for name in self.names() {
            self.get(name)?;
        }
        Ok(())
    }
}

/// A base pak with patch paks mounted over it. Later mounts win; tombstones delete.
pub struct PakStack {
    layers: Vec<Pak>,
}

impl PakStack {
    pub fn new(base: Pak) -> Result<Self, String> {
        if base.is_patch() {
            return Err("the bottom layer of a pak stack must be a base pak, not a patch".to_string());
        }
        Ok(Self { layers: vec![base] })
    }

    /// Mount a patch. It must declare the id of the layer currently on top.
    pub fn mount(&mut self, patch: Pak) -> Result<(), String> {
        let want = patch.base_id().ok_or("only patch paks can be mounted over a base")?;
        let top = self.layers.last().expect("stack has a base").id();
        if want != top {
            return Err(format!(
                "patch targets base {} but the top layer is {}",
                to_hex(&want),
                to_hex(&top)
            ));
        }
        self.layers.push(patch);
        Ok(())
    }

    pub fn layers(&self) -> usize {
        self.layers.len()
    }

    pub fn is_encrypted(&self) -> bool {
        self.layers.iter().any(Pak::is_encrypted)
    }

    pub fn get(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, String> {
        for layer in self.layers.iter().rev() {
            match layer.lookup(name) {
                Lookup::Found(_) => return layer.get(name),
                Lookup::Deleted => return Ok(None),
                Lookup::Absent => {}
            }
        }
        Ok(None)
    }

    /// Like [`PakStack::get`] without the SHA-256 check, for callers that ran
    /// [`PakStack::verify_all`] at load.
    pub fn get_unverified(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, String> {
        for layer in self.layers.iter().rev() {
            match layer.lookup(name) {
                Lookup::Found(_) => return layer.get_unverified(name),
                Lookup::Deleted => return Ok(None),
                Lookup::Absent => {}
            }
        }
        Ok(None)
    }

    /// Effective entry names (sorted), after patches and tombstones.
    pub fn names(&self) -> Vec<String> {
        let mut live: BTreeMap<&str, bool> = BTreeMap::new();
        for layer in &self.layers {
            for n in layer.names() {
                live.insert(n, true);
            }
            for n in layer.tombstones() {
                live.insert(n, false);
            }
        }
        live.into_iter().filter(|(_, v)| *v).map(|(n, _)| n.to_string()).collect()
    }

    /// SHA-256 of the effective content of `name` (None when absent or deleted).
    pub fn content_hash(&self, name: &str) -> Option<[u8; 32]> {
        for layer in self.layers.iter().rev() {
            match layer.lookup(name) {
                Lookup::Found(e) => return Some(e.sha256),
                Lookup::Deleted => return None,
                Lookup::Absent => {}
            }
        }
        None
    }

    pub fn verify_all(&self) -> Result<(), String> {
        for n in self.names() {
            self.get(&n)?;
        }
        Ok(())
    }
}

/// Write a patch pak at `out` that turns `base` into the content of the full pak `new`: changed
/// and new entries are stored, entries missing from `new` become tombstones, unchanged entries
/// (same SHA-256) are skipped without being read. Returns the summary and the number of unchanged
/// entries left out.
pub fn write_patch(
    base: &PakStack,
    new: &Pak,
    out: &Path,
    base_id: [u8; 32],
    mut opts: WriterOptions,
) -> Result<(PakSummary, usize), String> {
    opts.base_id = Some(base_id);
    let mut w = PakWriter::create(out, opts)?;
    let mut unchanged = 0usize;
    for name in new.names() {
        let info = new.info(name).expect("listed name has info");
        if base.content_hash(name) == Some(info.sha256) {
            unchanged += 1;
        } else {
            let data = new.get(name)?.expect("listed name resolves");
            w.add(name, &data)?;
        }
    }
    let live: std::collections::BTreeSet<&str> = new.names().collect();
    for name in base.names() {
        if !live.contains(name.as_str()) {
            w.add_tombstone(&name)?;
        }
    }
    Ok((w.finish()?, unchanged))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aether_pak_{label}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("a/zeros.bin", vec![0u8; 100_000]),
            ("a/text.txt", b"hello hello hello hello hello hello hello hello hello hello hello hello".to_vec()),
            ("b/noise.bin", {
                let mut x = 0x9e37_79b9_7f4a_7c15u64;
                (0..5000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 24) as u8 }).collect()
            }),
            ("tiny", b"x".to_vec()),
        ]
    }

    fn write(path: &Path, opts: WriterOptions) -> PakSummary {
        let mut w = PakWriter::create(path, opts).unwrap();
        for (n, d) in sample() {
            w.add(n, &d).unwrap();
        }
        w.finish().unwrap()
    }

    fn write_map(path: &Path, map: &BTreeMap<String, Vec<u8>>, opts: WriterOptions) -> Pak {
        let mut w = PakWriter::create(path, opts.clone()).unwrap();
        for (n, d) in map {
            w.add(n, d).unwrap();
        }
        w.finish().unwrap();
        Pak::open(path, opts.key.as_ref()).unwrap()
    }

    #[test]
    fn roundtrip_compressed_mapped_and_zero_copy() {
        let dir = tmp("rt");
        let p = dir.join("g.apak");
        let s = write(&p, WriterOptions::default());
        assert_eq!(s.entries, 4);
        assert!(s.stored_bytes < s.raw_bytes, "zeros must compress");
        let pak = Pak::open(&p, None).unwrap();
        assert!(pak.is_mapped() && !pak.is_encrypted());
        for (n, d) in sample() {
            assert_eq!(&*pak.get(n).unwrap().unwrap(), &d[..], "{n}");
        }
        // Incompressible and tiny entries are stored raw and borrow the mapping.
        assert!(matches!(pak.get("b/noise.bin").unwrap().unwrap(), Cow::Borrowed(_)));
        assert!(matches!(pak.get("tiny").unwrap().unwrap(), Cow::Borrowed(_)));
        assert!(matches!(pak.get("a/zeros.bin").unwrap().unwrap(), Cow::Owned(_)));
        assert!(pak.get("missing").unwrap().is_none());
        pak.verify_all().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entries_are_64_byte_aligned() {
        let dir = tmp("align");
        let p = dir.join("g.apak");
        write(&p, WriterOptions { compression: CompressionMode::None, ..Default::default() });
        let pak = Pak::open(&p, None).unwrap();
        for n in pak.names() {
            assert_eq!(pak.info(n).unwrap().toc.offset % 64, 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_roundtrip_hides_names_and_content_and_rejects_wrong_key() {
        let dir = tmp("enc");
        let p = dir.join("g.apak");
        let key = [9u8; 32];
        write(&p, WriterOptions { key: Some(key), ..Default::default() });
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows(11).any(|w| w == b"a/zeros.bin"), "names must be encrypted");
        assert!(!raw.windows(11).any(|w| w == b"hello hello"), "content must be encrypted");
        assert!(Pak::open(&p, None).is_err());
        assert!(Pak::open(&p, Some(&[1u8; 32])).is_err());
        let pak = Pak::open(&p, Some(&key)).unwrap();
        assert!(pak.is_encrypted());
        for (n, d) in sample() {
            assert_eq!(&*pak.get(n).unwrap().unwrap(), &d[..], "{n}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tampering_is_detected_encrypted_and_plain() {
        let dir = tmp("tamper");
        let key = [3u8; 32];
        for (label, k) in [("plain", None), ("enc", Some(key))] {
            let p = dir.join(format!("{label}.apak"));
            write(&p, WriterOptions { key: k, compression: CompressionMode::None, ..Default::default() });
            let pristine = std::fs::read(&p).unwrap();
            // Flip a byte inside the first entry payload.
            let mut bad = pristine.clone();
            bad[HEADER_LEN + 5] ^= 0x40;
            let pak = Pak::from_bytes(bad, k.as_ref()).unwrap();
            assert!(pak.verify_all().is_err(), "{label}: payload flip must fail verify_all");
            // Flip a byte in the TOC: rejected at open.
            let mut bad_toc = pristine.clone();
            let n = bad_toc.len();
            bad_toc[n - 3] ^= 1;
            assert!(Pak::from_bytes(bad_toc, k.as_ref()).is_err(), "{label}: toc flip");
            // Truncation.
            assert!(Pak::from_bytes(pristine[..pristine.len() - 20].to_vec(), k.as_ref()).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patch_pak_overrides_adds_and_deletes_over_base() {
        let dir = tmp("patch");
        let base_path = dir.join("base.apak");
        let s = write(&base_path, WriterOptions::default());
        let mut stack = PakStack::new(Pak::open(&base_path, None).unwrap()).unwrap();

        let mut new_content: BTreeMap<String, Vec<u8>> =
            sample().into_iter().map(|(n, d)| (n.to_string(), d)).collect();
        new_content.insert("a/text.txt".into(), b"patched text".to_vec()); // changed
        new_content.insert("c/new.bin".into(), vec![5u8; 300]); // added
        new_content.remove("tiny"); // deleted
        let patch_path = dir.join("patch1.apak");
        let new_pak = write_map(&dir.join("new1.apak"), &new_content, WriterOptions::default());
        let (ps, unchanged) =
            write_patch(&stack, &new_pak, &patch_path, s.id, WriterOptions::default()).unwrap();
        assert_eq!(unchanged, 2, "zeros and noise are untouched");
        assert_eq!(ps.entries, 3, "changed + added + tombstone");
        assert!(ps.file_bytes < s.file_bytes, "patch must be smaller than the base");

        // A patch cannot mount over the wrong base, and a base cannot be mounted as a patch.
        let wrong = dir.join("wrong.apak");
        write_patch(&stack, &new_pak, &wrong, [7u8; 32], WriterOptions::default()).unwrap();
        assert!(stack.mount(Pak::open(&wrong, None).unwrap()).is_err());
        assert!(stack.mount(Pak::open(&base_path, None).unwrap()).is_err());

        stack.mount(Pak::open(&patch_path, None).unwrap()).unwrap();
        assert_eq!(stack.layers(), 2);
        assert_eq!(&*stack.get("a/text.txt").unwrap().unwrap(), b"patched text");
        assert_eq!(&*stack.get("c/new.bin").unwrap().unwrap(), &[5u8; 300][..]);
        assert!(stack.get("tiny").unwrap().is_none(), "tombstone hides the base entry");
        assert_eq!(stack.get("a/zeros.bin").unwrap().unwrap().len(), 100_000);
        let names = stack.names();
        assert_eq!(names, vec!["a/text.txt", "a/zeros.bin", "b/noise.bin", "c/new.bin"]);
        stack.verify_all().unwrap();

        // Patches chain: a second patch must declare the first as its base.
        let mut v3 = new_content.clone();
        v3.insert("c/new.bin".into(), vec![6u8; 10]);
        let p2 = dir.join("patch2.apak");
        let v3_pak = write_map(&dir.join("new3.apak"), &v3, WriterOptions::default());
        write_patch(&stack, &v3_pak, &p2, Pak::open(&patch_path, None).unwrap().id(), WriterOptions::default()).unwrap();
        stack.mount(Pak::open(&p2, None).unwrap()).unwrap();
        assert_eq!(&*stack.get("c/new.bin").unwrap().unwrap(), &[6u8; 10][..]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_patch_over_encrypted_base() {
        let dir = tmp("encpatch");
        let key = [4u8; 32];
        let base_path = dir.join("base.apak");
        let s = write(&base_path, WriterOptions { key: Some(key), ..Default::default() });
        let mut stack = PakStack::new(Pak::open(&base_path, Some(&key)).unwrap()).unwrap();
        let mut nc: BTreeMap<String, Vec<u8>> =
            sample().into_iter().map(|(n, d)| (n.to_string(), d)).collect();
        nc.insert("tiny".into(), b"changed".to_vec());
        let pp = dir.join("p.apak");
        let enc = WriterOptions { key: Some(key), ..Default::default() };
        let nc_pak = write_map(&dir.join("nc.apak"), &nc, enc.clone());
        write_patch(&stack, &nc_pak, &pp, s.id, enc).unwrap();
        stack.mount(Pak::open(&pp, Some(&key)).unwrap()).unwrap();
        assert_eq!(&*stack.get("tiny").unwrap().unwrap(), b"changed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_names_and_stray_tombstones_are_rejected() {
        let dir = tmp("dup");
        let mut w = PakWriter::create(&dir.join("d.apak"), WriterOptions::default()).unwrap();
        w.add("x", b"1").unwrap();
        assert!(w.add("x", b"2").is_err());
        assert!(w.add_tombstone("y").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_pak_is_valid() {
        let dir = tmp("empty");
        let p = dir.join("e.apak");
        PakWriter::create(&p, WriterOptions::default()).unwrap().finish().unwrap();
        let pak = Pak::open(&p, None).unwrap();
        assert!(pak.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
