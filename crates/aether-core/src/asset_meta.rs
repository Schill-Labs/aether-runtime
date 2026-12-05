//! Persistent 128-bit UUID `.aether.meta` asset sidecars, SHA-256 source hashing,
//! AI provenance metadata, and bidirectional `AssetId <-> PathBuf` registry.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use uuid::{Uuid, Version};

pub const ASSET_META_SCHEMA_VERSION: u32 = 2;
pub const ASSET_META_EXT: &str = ".aether.meta";

/// Persistent 128-bit RFC 4122 UUID asset identifier (non-nil).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetId(pub u128);

impl AssetId {
    /// Generate a new random RFC 4122 v4 asset ID.
    pub fn new_v4() -> Self {
        Self(Uuid::new_v4().as_u128())
    }

    /// Generate a deterministic RFC 4122 v4-formatted 128-bit UUID derived from `path`.
    pub fn deterministic_from_path(path: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"aether.asset_id.v1:");
        hasher.update(path.replace('\\', "/").as_bytes());
        let digest = hasher.finalize();
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        bytes[6] = (bytes[6] & 0x0F) | 0x40;
        bytes[8] = (bytes[8] & 0x3F) | 0x80;
        if bytes == [0u8; 16] {
            bytes[0] = 1;
        }
        Self(u128::from_be_bytes(bytes))
    }

    /// Construct from a `uuid::Uuid`, rejecting the nil UUID (`00000000-0000-0000-0000-000000000000`).
    pub fn from_uuid(uuid: Uuid) -> Result<Self, String> {
        if uuid.is_nil() {
            return Err("invalid asset_id: nil UUID (00000000-0000-0000-0000-000000000000) is not allowed".to_string());
        }
        Ok(Self(uuid.as_u128()))
    }

    /// Convert to `uuid::Uuid`.
    pub fn to_uuid(self) -> Uuid {
        Uuid::from_u128(self.0)
    }

    /// Returns `true` if this ID is the nil UUID.
    pub fn is_nil(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if this ID is an RFC 4122 version 4 UUID.
    pub fn is_v4(self) -> bool {
        !self.is_nil() && self.to_uuid().get_version() == Some(Version::Random)
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut buf = Uuid::encode_buffer();
        let s = self.to_uuid().hyphenated().encode_lower(&mut buf);
        f.write_str(s)
    }
}

impl FromStr for AssetId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err("invalid asset_id: empty UUID string".to_string());
        }
        let parsed = Uuid::parse_str(trimmed)
            .map_err(|e| format!("invalid asset_id UUID '{trimmed}': {e}"))?;
        Self::from_uuid(parsed)
    }
}

impl Serialize for AssetId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.is_nil() {
            return Err(serde::ser::Error::custom(
                "cannot serialize nil AssetId UUID",
            ));
        }
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for AssetId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::from_str(&raw).map_err(serde::de::Error::custom)
    }
}

/// Recognized `ai_provenance.origin` classifications for Steam / USCO provenance validation.
pub const RECOGNIZED_PROVENANCE_ORIGINS: &[&str] = &[
    "human_only",
    "human",
    "ai_assisted",
    "ai_generated",
    "hybrid",
    "procedural",
];

/// Returns `true` if `origin` matches a recognized provenance classification (case-insensitive, trimmed).
pub fn is_valid_provenance_origin(origin: &str) -> bool {
    let norm = origin.trim().to_ascii_lowercase();
    RECOGNIZED_PROVENANCE_ORIGINS.contains(&norm.as_str())
}

/// Validate an [`AiProvenance`] block (`origin` classification and `human_authored_ratio` bounds).
pub fn validate_provenance_meta(prov: &AiProvenance, path_hint: &str) -> Result<(), String> {
    if !is_valid_provenance_origin(&prov.origin) {
        return Err(format!(
            "invalid meta file '{path_hint}': unrecognized 'ai_provenance.origin' '{}' (expected one of {:?})",
            prov.origin, RECOGNIZED_PROVENANCE_ORIGINS
        ));
    }
    let origin_lower = prov.origin.trim().to_ascii_lowercase();
    let is_human_only_origin = matches!(origin_lower.as_str(), "human_only" | "human" | "procedural");
    if is_human_only_origin && prov.ai_generated == Some(true) {
        return Err(format!(
            "invalid meta file '{path_hint}': contradictory 'ai_provenance': origin '{origin_lower}' cannot have ai_generated=true"
        ));
    }
    if origin_lower == "ai_generated" && prov.ai_generated == Some(false) {
        return Err(format!(
            "invalid meta file '{path_hint}': contradictory 'ai_provenance': origin 'ai_generated' cannot have ai_generated=false"
        ));
    }
    if let Some(ratio) = prov.human_authored_ratio {
        if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
            return Err(format!(
                "invalid meta file '{path_hint}': 'ai_provenance.human_authored_ratio' ({ratio}) must be in [0.0, 1.0]"
            ));
        }
    }
    Ok(())
}

/// Optional AI provenance metadata (M5 Steam / USCO compliance ready).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiProvenance {
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_generated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_authored_ratio: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub human_edits: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disclose_steam: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

fn default_schema_version() -> u32 {
    ASSET_META_SCHEMA_VERSION
}

/// Persistent `.aether.meta` JSON sidecar stored alongside each source asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssetMeta {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(alias = "uuid", alias = "id")]
    pub asset_id: AssetId,
    #[serde(alias = "asset_kind")]
    pub kind: String,
    pub source_hash: String,
    #[serde(default)]
    pub import_settings: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_provenance: Option<AiProvenance>,
}

/// Bidirectional registry mapping persistent `AssetId`s to asset file paths and metadata.
#[derive(Clone, Debug, Default)]
pub struct AssetRegistry {
    id_to_path: HashMap<AssetId, PathBuf>,
    path_to_id: HashMap<PathBuf, AssetId>,
    metas: HashMap<AssetId, AssetMeta>,
}

impl AssetRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.id_to_path.len()
    }

    pub fn is_empty(&self) -> bool {
        self.id_to_path.is_empty()
    }

    /// Compute the canonical sidecar path (`<asset_path>.aether.meta`).
    pub fn sidecar_path(asset_path: &Path) -> PathBuf {
        let mut os = OsString::from(asset_path.as_os_str());
        os.push(ASSET_META_EXT);
        PathBuf::from(os)
    }

    /// Recover the target asset path from a `.aether.meta` sidecar path.
    pub fn asset_path_from_sidecar(meta_path: &Path) -> Option<PathBuf> {
        let s = meta_path.to_str()?;
        let stripped = s.strip_suffix(ASSET_META_EXT)?;
        if stripped.is_empty() {
            return None;
        }
        Some(PathBuf::from(stripped))
    }

    /// Compute lowercase SHA-256 hex digest of source asset bytes.
    pub fn compute_source_hash(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            use fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    /// Load an existing `.aether.meta` sidecar (preserving its `asset_id`) or create one.
    ///
    /// Returns explicit diagnostics on read-only / permission errors or malformed existing sidecars.
    pub fn load_or_create_meta(
        asset_path: &Path,
        kind: &str,
        import_settings: Option<BTreeMap<String, Value>>,
    ) -> Result<AssetMeta, String> {
        let kind_trimmed = kind.trim();
        if kind_trimmed.is_empty() {
            return Err("asset meta 'kind' must be a non-empty string".to_string());
        }
        let bytes = fs::read(asset_path).map_err(|e| {
            format!(
                "failed to read source asset '{}' for meta hashing: {e}",
                asset_path.display()
            )
        })?;
        let source_hash = Self::compute_source_hash(&bytes);
        let sidecar = Self::sidecar_path(asset_path);

        if sidecar.exists() {
            let mut existing = Self::validate_meta_file(&sidecar)?;
            let mut changed = false;
            if existing.source_hash != source_hash {
                existing.source_hash = source_hash;
                changed = true;
            }
            if existing.kind != kind_trimmed && !kind_trimmed.is_empty() {
                existing.kind = kind_trimmed.to_string();
                changed = true;
            }
            let before_schema = existing.schema_version;
            let before_settings = existing.import_settings.clone();
            if let Some(settings) = import_settings {
                crate::import_preset::merge_caller_settings(&mut existing, &settings);
            } else {
                crate::import_preset::migrate_meta(&mut existing);
            }
            if existing.schema_version != before_schema
                || existing.import_settings != before_settings
            {
                changed = true;
            }
            if changed {
                Self::write_meta_file(&sidecar, &existing)?;
            }
            return Ok(existing);
        }

        let mut meta = AssetMeta {
            schema_version: ASSET_META_SCHEMA_VERSION,
            asset_id: AssetId::new_v4(),
            kind: kind_trimmed.to_string(),
            source_hash,
            import_settings: import_settings.unwrap_or_default(),
            ai_provenance: None,
        };
        crate::import_preset::migrate_meta(&mut meta);
        Self::write_meta_file(&sidecar, &meta)?;
        Ok(meta)
    }

    /// Write an `AssetMeta` to disk as pretty JSON.
    pub fn write_meta_file(meta_path: &Path, meta: &AssetMeta) -> Result<(), String> {
        if meta.asset_id.is_nil() {
            return Err("cannot write meta file with nil asset_id UUID".to_string());
        }
        if meta.kind.trim().is_empty() {
            return Err("cannot write meta file with empty kind".to_string());
        }
        if !is_valid_hex_hash(&meta.source_hash) {
            return Err(format!(
                "cannot write meta file with invalid source_hash '{}'",
                meta.source_hash
            ));
        }
        if let Some(prov) = meta.ai_provenance.as_ref() {
            validate_provenance_meta(prov, &meta_path.display().to_string())?;
        }
        let json = serde_json::to_string_pretty(meta)
            .map_err(|e| format!("failed to serialize asset meta JSON: {e}"))?;
        fs::write(meta_path, format!("{json}\n")).map_err(|e| {
            format!(
                "failed to write meta file '{}' (check permissions / read-only): {e}",
                meta_path.display()
            )
        })
    }

    /// Parse and strictly validate a `.aether.meta` JSON file.
    pub fn validate_meta_file(meta_path: &Path) -> Result<AssetMeta, String> {
        let raw = fs::read_to_string(meta_path).map_err(|e| {
            format!(
                "failed to read meta file '{}': {e}",
                meta_path.display()
            )
        })?;
        Self::validate_meta_str(&raw, &meta_path.display().to_string())
    }

    /// Parse and strictly validate `.aether.meta` JSON text.
    pub fn validate_meta_str(raw_json: &str, path_hint: &str) -> Result<AssetMeta, String> {
        let val: Value = serde_json::from_str(raw_json).map_err(|e| {
            format!("invalid JSON in meta file '{path_hint}': {e}")
        })?;
        let obj = val.as_object().ok_or_else(|| {
            format!("invalid meta file '{path_hint}': root JSON value must be an object")
        })?;

        // Validate ID field ("asset_id", or legacy aliases "uuid" / "id").
        let raw_id = obj
            .get("asset_id")
            .or_else(|| obj.get("uuid"))
            .or_else(|| obj.get("id"))
            .ok_or_else(|| {
                format!("invalid meta file '{path_hint}': missing required 'asset_id' UUID field")
            })?;
        let id_str = raw_id.as_str().ok_or_else(|| {
            format!("invalid meta file '{path_hint}': 'asset_id' UUID must be a string")
        })?;
        let asset_id = AssetId::from_str(id_str)
            .map_err(|e| format!("invalid meta file '{path_hint}': {e}"))?;

        // Validate kind ("kind" or "asset_kind").
        let raw_kind = obj
            .get("kind")
            .or_else(|| obj.get("asset_kind"))
            .ok_or_else(|| {
                format!("invalid meta file '{path_hint}': missing required 'kind' field")
            })?;
        let kind = raw_kind
            .as_str()
            .ok_or_else(|| format!("invalid meta file '{path_hint}': 'kind' must be a string"))?
            .trim()
            .to_string();
        if kind.is_empty() {
            return Err(format!(
                "invalid meta file '{path_hint}': 'kind' cannot be empty"
            ));
        }

        // Validate source_hash (>= 8 hex chars, optional 0x prefix).
        let raw_hash = obj.get("source_hash").ok_or_else(|| {
            format!("invalid meta file '{path_hint}': missing required 'source_hash' field")
        })?;
        let source_hash = raw_hash
            .as_str()
            .ok_or_else(|| {
                format!("invalid meta file '{path_hint}': 'source_hash' must be a string")
            })?
            .trim()
            .to_string();
        if !is_valid_hex_hash(&source_hash) {
            return Err(format!(
                "invalid meta file '{path_hint}': 'source_hash' ('{source_hash}') must be >= 8 hex digits"
            ));
        }

        // Validate schema_version if present.
        let schema_version = match obj.get("schema_version") {
            Some(v) => {
                let n = v.as_u64().ok_or_else(|| {
                    format!("invalid meta file '{path_hint}': 'schema_version' must be a positive integer")
                })?;
                if n == 0 || n > u64::from(u32::MAX) {
                    return Err(format!(
                        "invalid meta file '{path_hint}': unsupported 'schema_version' {n}"
                    ));
                }
                n as u32
            }
            // Sidecars written before schema_version existed are v1.
            None => 1,
        };

        // Validate import_settings is an object if present.
        let import_settings = match obj.get("import_settings") {
            Some(v) => {
                let map = v.as_object().ok_or_else(|| {
                    format!(
                        "invalid meta file '{path_hint}': 'import_settings' must be a JSON object"
                    )
                })?;
                map.iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<BTreeMap<String, Value>>()
            }
            None => BTreeMap::new(),
        };

        // Validate ai_provenance if present.
        let ai_provenance = match obj.get("ai_provenance") {
            Some(v) if !v.is_null() => {
                if !v.is_object() {
                    return Err(format!(
                        "invalid meta file '{path_hint}': 'ai_provenance' must be a JSON object"
                    ));
                }
                let prov: AiProvenance = serde_json::from_value(v.clone()).map_err(|e| {
                    format!("invalid meta file '{path_hint}': invalid 'ai_provenance': {e}")
                })?;
                validate_provenance_meta(&prov, path_hint)?;
                Some(prov)
            }
            _ => None,
        };

        Ok(AssetMeta {
            schema_version,
            asset_id,
            kind,
            source_hash,
            import_settings,
            ai_provenance,
        })
    }

    /// Register an `(asset_path, meta)` pair in memory.
    pub fn register(&mut self, asset_path: &Path, meta: AssetMeta) {
        let norm = normalize_path_key(asset_path);
        if let Some(old_path) = self.id_to_path.insert(meta.asset_id, asset_path.to_path_buf()) {
            let old_norm = normalize_path_key(&old_path);
            if old_norm != norm {
                self.path_to_id.remove(&old_norm);
            }
        }
        self.path_to_id.insert(norm, meta.asset_id);
        self.metas.insert(meta.asset_id, meta);
    }

    /// Look up an `AssetId` by asset file path.
    pub fn get_by_path(&self, asset_path: &Path) -> Option<AssetId> {
        let norm = normalize_path_key(asset_path);
        self.path_to_id.get(&norm).copied()
    }

    /// Look up the currently indexed path for an `AssetId` without disk checks.
    pub fn get_path(&self, asset_id: AssetId) -> Option<&PathBuf> {
        self.id_to_path.get(&asset_id)
    }

    /// Look up cached `AssetMeta` for an `AssetId`.
    pub fn get_meta(&self, asset_id: AssetId) -> Option<&AssetMeta> {
        self.metas.get(&asset_id)
    }

    /// Recursively scan `root` for `*.aether.meta` sidecar files and update the registry.
    /// Returns the number of valid `.aether.meta` entries discovered under `root`.
    pub fn scan_root(&mut self, root: &Path) -> Result<usize, String> {
        if !root.exists() {
            return Err(format!(
                "asset registry root '{}' does not exist",
                root.display()
            ));
        }
        if !root.is_dir() {
            return Err(format!(
                "asset registry root '{}' is not a directory",
                root.display()
            ));
        }

        let mut meta_files = Vec::new();
        collect_meta_files_recursive(root, &mut meta_files)?;
        meta_files.sort();

        let mut indexed = 0usize;
        for meta_path in meta_files {
            let Some(asset_path) = Self::asset_path_from_sidecar(&meta_path) else {
                continue;
            };
            if let Ok(meta) = Self::validate_meta_file(&meta_path) {
                self.register(&asset_path, meta);
                indexed += 1;
            }
        }
        Ok(indexed)
    }

    /// Resolve an `AssetId` to an existing asset file path on disk.
    ///
    /// If `root` is provided, refreshes the registry by scanning `root` first.
    /// Returns an explicit `"missing"` error if the sidecar exists (or is indexed)
    /// but the target asset file was deleted or is absent on disk.
    pub fn resolve(&mut self, asset_id: AssetId, root: Option<&Path>) -> Result<PathBuf, String> {
        if asset_id.is_nil() {
            return Err("invalid asset_id: nil UUID cannot be resolved".to_string());
        }
        if let Some(root_dir) = root {
            self.scan_root(root_dir)?;
        }
        let Some(path) = self.id_to_path.get(&asset_id).cloned() else {
            return Err(format!(
                "missing asset: asset_id '{asset_id}' was not found in asset registry"
            ));
        };
        if !path.is_file() {
            return Err(format!(
                "missing target asset file for asset_id '{asset_id}': '{}' does not exist on disk",
                path.display()
            ));
        }
        Ok(path)
    }

    /// Return all registered `(AssetId, PathBuf, Option<AssetMeta>)` entries in deterministic order.
    pub fn list_entries(&self) -> Vec<(AssetId, PathBuf, Option<AssetMeta>)> {
        let mut entries: Vec<(AssetId, PathBuf, Option<AssetMeta>)> = self
            .id_to_path
            .iter()
            .map(|(&id, path)| (id, path.clone(), self.metas.get(&id).cloned()))
            .collect();
        entries.sort_by_key(|a| a.0);
        entries
    }
}

fn is_valid_hex_hash(s: &str) -> bool {
    let trimmed = s.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    hex.len() >= 8 && hex.chars().all(|c| c.is_ascii_hexdigit())
}

fn normalize_path_key(path: &Path) -> PathBuf {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        let s = abs.to_string_lossy();
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        PathBuf::from(stripped.replace('/', "\\").to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        abs
    }
}

fn collect_meta_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let rd = fs::read_dir(dir).map_err(|e| {
        format!("failed to read directory '{}': {e}", dir.display())
    })?;
    for entry_res in rd {
        let entry = entry_res.map_err(|e| {
            format!("failed reading directory entry in '{}': {e}", dir.display())
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_meta_files_recursive(&path, out)?;
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(ASSET_META_EXT) {
                out.push(path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let base = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("..")
                        .join("..")
                        .join("target-test")
                });
            let dir = base
                .join("asset_meta_unit_tests")
                .join(format!("{label}_{}_{}", std::process::id(), id));
            fs::create_dir_all(&dir).expect("create unit test dir");
            Self { path: dir }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn asset_id_v4_roundtrip_and_nil_rejection() {
        let id = AssetId::new_v4();
        assert!(!id.is_nil());
        assert!(id.is_v4());

        let s = id.to_string();
        assert_eq!(s.len(), 36);
        assert_eq!(s, s.to_ascii_lowercase());
        let parsed = AssetId::from_str(&s).expect("parse v4 UUID");
        assert_eq!(parsed, id);

        let json = serde_json::to_string(&id).expect("serialize AssetId");
        assert_eq!(json, format!("\"{s}\""));
        let de: AssetId = serde_json::from_str(&json).expect("deserialize AssetId");
        assert_eq!(de, id);

        let nil_str = "00000000-0000-0000-0000-000000000000";
        let err = AssetId::from_str(nil_str).unwrap_err();
        assert!(err.to_ascii_lowercase().contains("nil"), "err={err}");
        let de_nil: Result<AssetId, _> = serde_json::from_str(&format!("\"{nil_str}\""));
        assert!(de_nil.is_err());
        assert!(AssetId::from_str("not-a-uuid").is_err());
    }

    #[test]
    fn sidecar_creation_preserves_id_across_reimport_and_tracks_moves() {
        let td = TestDir::new("reimport_move");
        let asset_a = td.path.join("crate.glb");
        fs::write(&asset_a, b"glTF_v1_bytes").unwrap();

        let mut settings = BTreeMap::new();
        settings.insert("scale".to_string(), Value::from(1.0));
        let meta1 = AssetRegistry::load_or_create_meta(&asset_a, "mesh", Some(settings))
            .expect("create meta");
        assert_eq!(meta1.schema_version, ASSET_META_SCHEMA_VERSION);
        assert_eq!(meta1.kind, "mesh");
        assert_eq!(meta1.source_hash.len(), 64);

        let sidecar_a = AssetRegistry::sidecar_path(&asset_a);
        assert_eq!(
            sidecar_a.file_name().unwrap().to_str().unwrap(),
            "crate.glb.aether.meta"
        );
        assert!(sidecar_a.is_file());

        // Modify asset bytes & re-import -> UUID must be preserved while hash updates
        fs::write(&asset_a, b"glTF_v2_updated_bytes").unwrap();
        let meta2 = AssetRegistry::load_or_create_meta(&asset_a, "mesh", None)
            .expect("reload meta");
        assert_eq!(meta2.asset_id, meta1.asset_id);
        assert_ne!(meta2.source_hash, meta1.source_hash);
        assert_eq!(meta2.import_settings.get("scale"), Some(&Value::from(1.0)));

        // Move asset + sidecar into a nested subdirectory -> scan + resolve finds new path
        let nested_dir = td.path.join("props").join("level1");
        fs::create_dir_all(&nested_dir).unwrap();
        let asset_b = nested_dir.join("crate_renamed.glb");
        let sidecar_b = AssetRegistry::sidecar_path(&asset_b);
        fs::rename(&asset_a, &asset_b).unwrap();
        fs::rename(&sidecar_a, &sidecar_b).unwrap();

        let mut reg = AssetRegistry::new();
        let count = reg.scan_root(&td.path).expect("scan_root");
        assert_eq!(count, 1);
        let resolved = reg
            .resolve(meta1.asset_id, Some(&td.path))
            .expect("resolve moved asset");
        assert_eq!(resolved, asset_b);
        assert_eq!(reg.list_entries().len(), 1);
    }

    #[test]
    fn validate_meta_rejects_malformed_nil_empty_kind_bad_hash_and_non_object_settings() {
        let td = TestDir::new("validate_reject");

        let bad_json = td.path.join("bad.glb.aether.meta");
        fs::write(&bad_json, "{ not valid json").unwrap();
        assert!(AssetRegistry::validate_meta_file(&bad_json).is_err());

        let nil_uuid = td.path.join("nil.glb.aether.meta");
        fs::write(
            &nil_uuid,
            r#"{"schema_version":1,"asset_id":"00000000-0000-0000-0000-000000000000","kind":"mesh","source_hash":"deadbeef1234"}"#,
        )
        .unwrap();
        let err_nil = AssetRegistry::validate_meta_file(&nil_uuid).unwrap_err();
        assert!(err_nil.to_ascii_lowercase().contains("nil"), "err={err_nil}");

        let empty_kind = td.path.join("empty_kind.glb.aether.meta");
        fs::write(
            &empty_kind,
            format!(
                r#"{{"schema_version":1,"asset_id":"{}","kind":"  ","source_hash":"deadbeef1234"}}"#,
                AssetId::new_v4()
            ),
        )
        .unwrap();
        assert!(AssetRegistry::validate_meta_file(&empty_kind).is_err());

        let bad_hash = td.path.join("bad_hash.glb.aether.meta");
        fs::write(
            &bad_hash,
            format!(
                r#"{{"schema_version":1,"asset_id":"{}","kind":"mesh","source_hash":"xyz"}}"#,
                AssetId::new_v4()
            ),
        )
        .unwrap();
        assert!(AssetRegistry::validate_meta_file(&bad_hash).is_err());

        let bad_settings = td.path.join("bad_settings.glb.aether.meta");
        fs::write(
            &bad_settings,
            format!(
                r#"{{"schema_version":1,"asset_id":"{}","kind":"mesh","source_hash":"deadbeef1234","import_settings":[1,2,3]}}"#,
                AssetId::new_v4()
            ),
        )
        .unwrap();
        assert!(AssetRegistry::validate_meta_file(&bad_settings).is_err());
    }

    #[test]
    fn resolve_reports_missing_when_sidecar_exists_but_target_deleted() {
        let td = TestDir::new("missing_target");
        let asset = td.path.join("ghost.glb");
        fs::write(&asset, b"glb-bytes").unwrap();
        let meta = AssetRegistry::load_or_create_meta(&asset, "mesh", None).unwrap();
        fs::remove_file(&asset).unwrap();

        let mut reg = AssetRegistry::new();
        let err = reg.resolve(meta.asset_id, Some(&td.path)).unwrap_err();
        assert!(
            err.to_ascii_lowercase().contains("missing"),
            "expected explicit 'missing' error, got: {err}"
        );
    }

    #[test]
    fn ai_provenance_roundtrips_cleanly_in_meta_json() {
        let td = TestDir::new("ai_prov");
        let asset = td.path.join("concept_prop.glb");
        fs::write(&asset, b"mesh").unwrap();
        let mut meta = AssetRegistry::load_or_create_meta(&asset, "mesh", None).unwrap();
        meta.ai_provenance = Some(AiProvenance {
            origin: "ai_assisted".to_string(),
            ai_generated: Some(true),
            provider: Some("forge3d_local".to_string()),
            generator: Some("forge3d".to_string()),
            model: Some("hunyuan3d-2".to_string()),
            prompt_hash: Some("abcdef0123456789".to_string()),
            human_authored_ratio: Some(0.35),
            human_edits: vec!["uv_layout".to_string(), "material_tuning".to_string()],
            disclose_steam: Some(true),
            notes: Some("Retopologized in Blender".to_string()),
            extra: BTreeMap::new(),
        });
        let sidecar = AssetRegistry::sidecar_path(&asset);
        AssetRegistry::write_meta_file(&sidecar, &meta).unwrap();

        let loaded = AssetRegistry::validate_meta_file(&sidecar).unwrap();
        assert_eq!(loaded, meta);
    }

    #[test]
    fn load_or_create_preserves_extended_ai_provenance_and_extra_fields_on_rehash() {
        let td = TestDir::new("ai_prov_rehash");
        let asset = td.path.join("ai_prop.glb");
        fs::write(&asset, b"glb-bytes-v1").unwrap();
        let sidecar = AssetRegistry::sidecar_path(&asset);
        let original_id = AssetId::new_v4();
        let initial_json = format!(
            r#"{{
  "schema_version": 1,
  "asset_id": "{original_id}",
  "kind": "mesh",
  "source_hash": "deadbeef12345678",
  "import_settings": {{"scale": 1.0}},
  "ai_provenance": {{
    "origin": "ai_assisted",
    "ai_generated": true,
    "provider": "forge3d_local",
    "model": "sdxl-pbr-1.0",
    "prompt_hash": "0123456789abcdef",
    "human_authored_ratio": 0.6,
    "human_edits": ["uv_layout", "material_tuning"],
    "disclose_steam": true,
    "custom_audit_tag": "m5_check"
  }}
}}"#
        );
        fs::write(&sidecar, initial_json).unwrap();

        let reloaded = AssetRegistry::load_or_create_meta(&asset, "mesh", None).unwrap();
        assert_eq!(reloaded.asset_id, original_id);
        let prov = reloaded.ai_provenance.expect("ai_provenance preserved");
        assert_eq!(prov.provider.as_deref(), Some("forge3d_local"));
        assert_eq!(prov.ai_generated, Some(true));
        assert_eq!(prov.human_edits, vec!["uv_layout", "material_tuning"]);
        assert_eq!(prov.disclose_steam, Some(true));
        assert_eq!(
            prov.extra.get("custom_audit_tag"),
            Some(&Value::String("m5_check".to_string()))
        );
    }

    #[test]
    fn provenance_origin_validation_accepts_known_and_rejects_unknown() {
        for valid in [
            "human_only",
            "human",
            "AI_ASSISTED",
            "ai_generated",
            "hybrid",
            "procedural",
        ] {
            assert!(is_valid_provenance_origin(valid), "expected valid: {valid}");
        }
        assert!(!is_valid_provenance_origin("alien_unknown_origin_999"));
        assert!(!is_valid_provenance_origin(""));

        let id = AssetId::new_v4();
        let bad_origin = format!(
            r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"alien_unknown_origin_999","human_authored_ratio":0.5}}}}"#
        );
        let err = AssetRegistry::validate_meta_str(&bad_origin, "mystery.glb.aether.meta")
            .unwrap_err();
        assert!(err.contains("alien_unknown_origin_999"), "err={err}");

        let bad_ratio = format!(
            r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"ai_assisted","human_authored_ratio":1.5}}}}"#
        );
        assert!(AssetRegistry::validate_meta_str(&bad_ratio, "bad_ratio.glb.aether.meta").is_err());

        for origin in ["human_only", "human", "procedural"] {
            let bad_flag = format!(
                r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"{origin}","ai_generated":true}}}}"#
            );
            assert!(
                AssetRegistry::validate_meta_str(&bad_flag, "contradict.glb.aether.meta").is_err(),
                "expected Err for origin={origin} with ai_generated=true"
            );
        }
        let bad_ai_false = format!(
            r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"ai_generated","ai_generated":false}}}}"#
        );
        assert!(AssetRegistry::validate_meta_str(&bad_ai_false, "ai_false.glb.aether.meta").is_err());
    }
}
