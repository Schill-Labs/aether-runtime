//! APAK v3: the shipped asset archive, plus the local derived-data cache the cooker uses.
//!
//! * [`pak`]: memory-mapped reads, per-entry LZ4, SHA-256 integrity, optional per-entry
//!   ChaCha20-Poly1305 encryption (with an encrypted table of contents), and patch paks that
//!   mount over a base pak.
//! * [`ddc`]: content-addressed derived-data cache with a size-bounded LRU. No daemon, no index
//!   file: the directory is the index.

pub mod ddc;
pub mod pak;

pub use pak::{
    prepare_entry, random_key, sha256, to_hex, write_patch, CompressionMode, EntryInfo, Pak,
    PakStack, PakSummary, PakWriter, PreparedEntry, WriterOptions, PAK_MAGIC, PAK_VERSION,
};
