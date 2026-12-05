//! Plugin packages on disk: signing and verification, the per-project plugin settings
//! (enable/disable, grants, trust store, unsigned policy) and the resolution lockfile.
//!
//! A signed package is a folder containing `aether-plugin.json`, a file list with SHA-256
//! digests (`manifest.lock.json`) and a detached Ed25519 signature (`sig/ed25519.sig`). The
//! signature covers the canonical JSON of `{ "files": <digest map>, "manifest": <manifest> }`,
//! so changing any byte of the manifest or of any listed file invalidates it.

use super::manifest::{PluginManifest, MANIFEST_FILE};
use super::sign::{b64url_decode, b64url_encode, ed25519_public_key, ed25519_sign, ed25519_verify, hex_decode, hex_encode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const SETTINGS_FILE: &str = "aether-plugins.json";
pub const LOCK_FILE: &str = "aether-plugins.lock";
pub const DEFAULT_FILES_LIST: &str = "manifest.lock.json";
pub const DEFAULT_SIGNATURE_FILE: &str = "sig/ed25519.sig";

/// Result of checking a plugin's package signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureStatus {
    /// Compiled into the engine.
    FirstParty,
    /// Valid signature from a key in the project's trust store (hex public key).
    Signed { key: String },
    /// No signature declared.
    Unsigned,
}

impl SignatureStatus {
    pub fn label(&self) -> String {
        match self {
            Self::FirstParty => "first-party".to_string(),
            Self::Signed { key } => format!("signed:{}", &key[..key.len().min(8)]),
            Self::Unsigned => "unsigned".to_string(),
        }
    }
}

/// Digests of the files covered by a verified signature, keyed by package-relative path.
pub type VerifiedFiles = BTreeMap<String, String>;

/// Canonical JSON: object keys sorted, no whitespace.
pub fn canonical_json(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", Value::String(k.clone()), canonical_json(&map[k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canonical_json).collect::<Vec<_>>().join(",")),
        other => other.to_string(),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("cannot list '{}': {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            collect_files(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Hash every file of the package except the files list and the signature themselves.
fn hash_package(dir: &Path, files_list: &str, sig_file: &str) -> Result<VerifiedFiles, String> {
    let mut rels = Vec::new();
    collect_files(dir, dir, &mut rels)?;
    rels.sort();
    let mut map = BTreeMap::new();
    for rel in rels {
        if rel == files_list || rel == sig_file {
            continue;
        }
        map.insert(rel.clone(), sha256_file_hex(&dir.join(&rel))?);
    }
    Ok(map)
}

fn signing_payload(manifest: &Value, files: &VerifiedFiles) -> String {
    canonical_json(&json!({ "manifest": manifest, "files": files }))
}

/// Sign a plugin folder in place: declares `files_sha256`/`signature` in the manifest, writes
/// the digest list and the detached signature. `seed` is the 32-byte Ed25519 secret seed.
/// Returns the hex public key to add to a project's trust store.
pub fn sign_package(dir: &Path, seed: &[u8; 32]) -> Result<String, String> {
    let manifest_path = dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&manifest_path).map_err(|e| format!("cannot read '{}': {e}", manifest_path.display()))?;
    let mut manifest = PluginManifest::from_json(&text)?;
    manifest.files_sha256 = Some(DEFAULT_FILES_LIST.to_string());
    manifest.signature = Some(DEFAULT_SIGNATURE_FILE.to_string());
    let rewritten = manifest.to_json_pretty();
    fs::write(&manifest_path, &rewritten).map_err(|e| e.to_string())?;
    let manifest_value: Value = serde_json::from_str(&rewritten).map_err(|e| e.to_string())?;

    let files = hash_package(dir, DEFAULT_FILES_LIST, DEFAULT_SIGNATURE_FILE)?;
    let list = serde_json::to_string_pretty(&json!({ "files": files })).map_err(|e| e.to_string())?;
    fs::write(dir.join(DEFAULT_FILES_LIST), list).map_err(|e| e.to_string())?;

    let sig = ed25519_sign(seed, signing_payload(&manifest_value, &files).as_bytes());
    let key = hex_encode(&ed25519_public_key(seed));
    let sig_doc = json!({ "alg": "ed25519", "key": key, "sig": b64url_encode(&sig) });
    let sig_path = dir.join(DEFAULT_SIGNATURE_FILE);
    if let Some(parent) = sig_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(sig_path, serde_json::to_string_pretty(&sig_doc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(key)
}

/// Verify a plugin folder's signature against the trusted public keys (hex).
///
/// * no `signature` declared: `Ok((Unsigned, {}))`
/// * declared but invalid, tampered, incomplete or from an untrusted key: `Err`, always
///   (even when the project allows unsigned plugins: a broken signature means tampering).
pub fn verify_package(dir: &Path, trusted_keys: &[String]) -> Result<(SignatureStatus, VerifiedFiles), String> {
    let manifest_path = dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&manifest_path).map_err(|e| format!("cannot read '{}': {e}", manifest_path.display()))?;
    let manifest = PluginManifest::from_json(&text)?;
    let Some(sig_rel) = manifest.signature.clone() else {
        return Ok((SignatureStatus::Unsigned, BTreeMap::new()));
    };
    let id = &manifest.id;
    let files_rel = manifest
        .files_sha256
        .clone()
        .ok_or_else(|| format!("plugin '{id}' declares a signature but no files_sha256 list"))?;
    for rel in [&sig_rel, &files_rel] {
        if rel.contains("..") || rel.starts_with('/') || rel.contains(':') {
            return Err(format!("plugin '{id}': '{rel}' must be a relative path inside the package"));
        }
    }
    let sig_text = fs::read_to_string(dir.join(&sig_rel)).map_err(|e| format!("plugin '{id}': cannot read signature '{sig_rel}': {e}"))?;
    let sig_doc: Value = serde_json::from_str(&sig_text).map_err(|e| format!("plugin '{id}': malformed signature file: {e}"))?;
    let key_hex = sig_doc["key"].as_str().unwrap_or("").to_ascii_lowercase();
    if sig_doc["alg"].as_str() != Some("ed25519") {
        return Err(format!("plugin '{id}': unsupported signature algorithm"));
    }
    if !trusted_keys.iter().any(|k| k.eq_ignore_ascii_case(&key_hex)) {
        return Err(format!("plugin '{id}' is signed by key {key_hex}, which is not in this project's trust store"));
    }
    let key: [u8; 32] = hex_decode(&key_hex)?.try_into().map_err(|_| format!("plugin '{id}': signing key must be 32 bytes"))?;
    let sig: [u8; 64] = b64url_decode(sig_doc["sig"].as_str().unwrap_or(""))?
        .try_into()
        .map_err(|_| format!("plugin '{id}': signature must be 64 bytes"))?;

    let list_text = fs::read_to_string(dir.join(&files_rel)).map_err(|e| format!("plugin '{id}': cannot read '{files_rel}': {e}"))?;
    let list_doc: Value = serde_json::from_str(&list_text).map_err(|e| format!("plugin '{id}': malformed '{files_rel}': {e}"))?;
    let declared: VerifiedFiles = serde_json::from_value(list_doc["files"].clone())
        .map_err(|e| format!("plugin '{id}': malformed '{files_rel}': {e}"))?;

    let manifest_value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    ed25519_verify(&key, signing_payload(&manifest_value, &declared).as_bytes(), &sig)
        .map_err(|e| format!("plugin '{id}': {e}"))?;

    let on_disk = hash_package(dir, &files_rel, &sig_rel)?;
    for (rel, digest) in &declared {
        match on_disk.get(rel) {
            Some(actual) if actual == digest => {}
            Some(_) => return Err(format!("plugin '{id}': file '{rel}' was modified after signing")),
            None => return Err(format!("plugin '{id}': signed file '{rel}' is missing")),
        }
    }
    if let Some(extra) = on_disk.keys().find(|k| !declared.contains_key(*k)) {
        return Err(format!("plugin '{id}': file '{extra}' is not covered by the signature"));
    }
    Ok((SignatureStatus::Signed { key: key_hex }, declared))
}

// ---- project settings ------------------------------------------------------------------------

/// Per-plugin project entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginProjectEntry {
    pub enabled: bool,
    /// Capabilities the project grants. `None` grants everything the manifest declares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<Vec<String>>,
}

/// `aether-plugins.json` in the project folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPluginSettings {
    /// Load native plugins that carry no signature. A broken signature is never accepted.
    #[serde(default)]
    pub allow_unsigned: bool,
    /// Whether plugins without an entry are enabled.
    #[serde(default = "yes")]
    pub default_enabled: bool,
    /// Fail activation instead of rewriting the lockfile when the resolution differs from it.
    #[serde(default)]
    pub frozen_lock: bool,
    /// Hex Ed25519 public keys whose signatures are accepted.
    #[serde(default)]
    pub trusted_keys: Vec<String>,
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginProjectEntry>,
}

fn yes() -> bool {
    true
}

impl Default for ProjectPluginSettings {
    fn default() -> Self {
        Self { allow_unsigned: false, default_enabled: true, frozen_lock: false, trusted_keys: Vec::new(), plugins: BTreeMap::new() }
    }
}

impl ProjectPluginSettings {
    /// Load `<project_dir>/aether-plugins.json`; a missing file means defaults.
    pub fn load(project_dir: &Path) -> Result<Self, String> {
        let path = project_dir.join(SETTINGS_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| format!("invalid '{}': {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read '{}': {e}", path.display())),
        }
    }

    pub fn save(&self, project_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(project_dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(project_dir.join(SETTINGS_FILE), text).map_err(|e| e.to_string())
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.plugins.get(id).map_or(self.default_enabled, |e| e.enabled)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        self.plugins
            .entry(id.to_string())
            .and_modify(|e| e.enabled = enabled)
            .or_insert(PluginProjectEntry { enabled, grants: None });
    }

    pub fn grants_for(&self, id: &str) -> Option<&Vec<String>> {
        self.plugins.get(id).and_then(|e| e.grants.as_ref())
    }

    pub fn set_grants(&mut self, id: &str, grants: Option<Vec<String>>) {
        let enabled = self.is_enabled(id);
        self.plugins.insert(id.to_string(), PluginProjectEntry { enabled, grants });
    }
}

// ---- lockfile --------------------------------------------------------------------------------

/// One resolved plugin recorded in `aether-plugins.lock`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockEntry {
    pub id: String,
    pub version: String,
    pub kind: String,
    /// SHA-256 of the canonical manifest JSON.
    pub manifest_sha256: String,
}

/// `aether-plugins.lock`: the exact plugin set the last resolution chose, in activation order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLock {
    pub lock_version: u32,
    pub engine: String,
    pub target: String,
    pub plugins: Vec<LockEntry>,
}

impl PluginLock {
    pub fn load(project_dir: &Path) -> Option<Self> {
        let text = fs::read_to_string(project_dir.join(LOCK_FILE)).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, project_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(project_dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(project_dir.join(LOCK_FILE), text).map_err(|e| e.to_string())
    }
}

pub fn manifest_digest(m: &PluginManifest) -> String {
    let v = serde_json::to_value(m).unwrap_or(Value::Null);
    sha256_hex(canonical_json(&v).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("aether_pkg_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_pkg(dir: &Path) {
        fs::write(
            dir.join(MANIFEST_FILE),
            r#"{"id":"com.test.signed","version":"1.0.0","kind":"native",
                "modules":[{"name":"runtime","kind":"runtime","entry":"bin/{platform}/lib"}]}"#,
        )
        .unwrap();
        fs::create_dir_all(dir.join("bin/windows")).unwrap();
        fs::write(dir.join("bin/windows/lib.dll"), b"binary-bytes").unwrap();
    }

    const SEED: [u8; 32] = [7u8; 32];

    #[test]
    fn sign_then_verify_and_detect_tampering() {
        let dir = tmp("sign");
        make_pkg(&dir);
        let key = sign_package(&dir, &SEED).unwrap();
        let (status, files) = verify_package(&dir, std::slice::from_ref(&key)).unwrap();
        assert_eq!(status, SignatureStatus::Signed { key: key.clone() });
        assert!(files.contains_key("bin/windows/lib.dll"));

        // Untrusted key.
        let other = hex_encode(&ed25519_public_key(&[9u8; 32]));
        assert!(verify_package(&dir, &[other]).unwrap_err().contains("not in this project's trust store"));

        // Tampered binary.
        fs::write(dir.join("bin/windows/lib.dll"), b"evil").unwrap();
        assert!(verify_package(&dir, std::slice::from_ref(&key)).unwrap_err().contains("modified after signing"));
        fs::write(dir.join("bin/windows/lib.dll"), b"binary-bytes").unwrap();
        verify_package(&dir, std::slice::from_ref(&key)).unwrap();

        // Extra file smuggled in.
        fs::write(dir.join("bin/windows/extra.dll"), b"x").unwrap();
        assert!(verify_package(&dir, std::slice::from_ref(&key)).unwrap_err().contains("not covered"));
        fs::remove_file(dir.join("bin/windows/extra.dll")).unwrap();

        // Tampered manifest (capability added after signing).
        let text = fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap().replace("\"kind\": \"native\"", "\"kind\": \"native\", \"capabilities\": [\"world.write\"]");
        fs::write(dir.join(MANIFEST_FILE), text).unwrap();
        assert!(verify_package(&dir, &[key]).unwrap_err().contains("invalid Ed25519 signature"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsigned_package_reports_unsigned() {
        let dir = tmp("unsigned");
        make_pkg(&dir);
        assert_eq!(verify_package(&dir, &[]).unwrap().0, SignatureStatus::Unsigned);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_and_lock_round_trip() {
        let dir = tmp("settings");
        let mut s = ProjectPluginSettings::load(&dir).unwrap();
        assert!(s.is_enabled("anything") && !s.allow_unsigned);
        s.set_enabled("a.b", false);
        s.set_grants("a.b", Some(vec!["world.read".into()]));
        s.trusted_keys.push("ab".repeat(32));
        s.save(&dir).unwrap();
        let back = ProjectPluginSettings::load(&dir).unwrap();
        assert_eq!(back, s);
        assert!(!back.is_enabled("a.b"));
        let lock = PluginLock {
            lock_version: 1,
            engine: "0.1.0".into(),
            target: "editor".into(),
            plugins: vec![LockEntry { id: "a.b".into(), version: "1.0.0".into(), kind: "static".into(), manifest_sha256: "00".into() }],
        };
        lock.save(&dir).unwrap();
        assert_eq!(PluginLock::load(&dir).unwrap(), lock);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn canonical_json_sorts_keys() {
        let v: Value = serde_json::from_str(r#"{"b":1,"a":{"d":[2,1],"c":"x"}}"#).unwrap();
        assert_eq!(canonical_json(&v), r#"{"a":{"c":"x","d":[2,1]},"b":1}"#);
    }
}
