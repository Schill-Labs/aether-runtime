//! Atomic versioned save-slot system and action input profile persistence.
//!
//! Bundles [`UnifiedScene`] (including entities, transforms, and [`crate::NarrativeState`]),
//! rebound [`InputProfile`] bindings, and arbitrary gameplay blackboard data with a
//! SHA-256 tamper/corruption checksum and atomic temp-file replacement.

use crate::scene::{DualSenseHaptics, GamepadKind, InputContext, InputSystem};
use crate::world_doc::UnifiedScene;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SAVE_SCHEMA_VERSION: u32 = 1;
pub const SAVE_FILE_EXT: &str = ".aethersave.json";
const MAX_SAVE_FILE_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB safety cap

/// Serializable action-input profile capturing device settings and context bindings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputProfile {
    pub gamepad_kind: GamepadKind,
    pub deadzone: f32,
    pub response_power: f32,
    pub haptics: DualSenseHaptics,
    #[serde(default)]
    pub contexts: Vec<InputContext>,
}

impl Default for InputProfile {
    fn default() -> Self {
        Self::from_input_system(&InputSystem::default())
    }
}

impl InputProfile {
    pub fn from_input_system(sys: &InputSystem) -> Self {
        Self {
            gamepad_kind: sys.gamepad_kind,
            deadzone: sys.deadzone,
            response_power: sys.response_power,
            haptics: sys.haptics,
            contexts: sys.contexts().to_vec(),
        }
    }

    pub fn apply_to_input_system(&self, sys: &mut InputSystem) {
        sys.gamepad_kind = self.gamepad_kind;
        sys.deadzone = self.deadzone.clamp(0.0, 0.95);
        sys.response_power = self.response_power.clamp(0.1, 5.0);
        sys.haptics = self.haptics;
        sys.replace_contexts(self.contexts.clone());
    }
}

/// Metadata header stored alongside each save slot for fast slot listing and tamper checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveSlotHeader {
    pub schema_version: u32,
    pub slot_id: String,
    pub display_name: String,
    pub timestamp_unix_s: u64,
    pub world_hash: String,
    pub playtime_secs: f64,
    pub entity_count: usize,
    pub sha256_checksum: String,
}

/// Complete game state payload protected by [`SaveSlotHeader::sha256_checksum`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveGamePayload {
    pub scene: UnifiedScene,
    #[serde(default)]
    pub input_profile: InputProfile,
    #[serde(default)]
    pub custom_data: BTreeMap<String, Value>,
}

/// On-disk save-slot container.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveGameFile {
    pub header: SaveSlotHeader,
    pub payload: SaveGamePayload,
}

/// Validate a save slot identifier strictly against path traversal and unsafe characters.
pub fn validate_slot_id(slot_id: &str) -> Result<&str, String> {
    let trimmed = slot_id.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("slot_id must be 1..=64 characters".to_string());
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "invalid slot_id '{slot_id}': only ASCII letters, digits, '_', and '-' are allowed"
        ));
    }
    Ok(trimmed)
}

pub fn save_slot_path(save_dir: &Path, slot_id: &str) -> Result<PathBuf, String> {
    let clean = validate_slot_id(slot_id)?;
    Ok(save_dir.join(format!("{clean}{SAVE_FILE_EXT}")))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Compute deterministic SHA-256 hex digest over canonical JSON of [`SaveGamePayload`].
pub fn compute_payload_sha256(payload: &SaveGamePayload) -> Result<String, String> {
    let bytes = serde_json::to_vec(payload)
        .map_err(|e| format!("failed to serialize save payload for checksum: {e}"))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex_encode(&hasher.finalize()))
}

/// Migrate older save-file schema JSON up to [`SAVE_SCHEMA_VERSION`].
pub fn migrate_save_schema(mut raw: Value) -> Result<Value, String> {
    let ver = raw
        .get("header")
        .and_then(|h| h.get("schema_version"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    if ver == 0 {
        return Err("save file missing valid header.schema_version".to_string());
    }
    if ver > SAVE_SCHEMA_VERSION {
        return Err(format!(
            "save file schema_version {ver} is newer than supported {SAVE_SCHEMA_VERSION}"
        ));
    }
    if ver == SAVE_SCHEMA_VERSION {
        return Ok(raw);
    }
    // Future migrations bump schema_version step by step here.
    if let Some(hdr) = raw.get_mut("header").and_then(Value::as_object_mut) {
        hdr.insert("schema_version".into(), Value::from(SAVE_SCHEMA_VERSION));
    }
    Ok(raw)
}

/// Atomically write a checksum-verified save slot to `save_dir/<slot_id>.aethersave.json`.
pub fn write_save_slot_atomic(
    save_dir: &Path,
    slot_id: &str,
    display_name: &str,
    playtime_secs: f64,
    world_hash: &str,
    payload: SaveGamePayload,
) -> Result<(PathBuf, SaveSlotHeader), String> {
    let clean_slot = validate_slot_id(slot_id)?;
    fs::create_dir_all(save_dir)
        .map_err(|e| format!("failed to create save directory '{}': {e}", save_dir.display()))?;

    let checksum = compute_payload_sha256(&payload)?;
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let entity_count = payload.scene.entities.len();
    let header = SaveSlotHeader {
        schema_version: SAVE_SCHEMA_VERSION,
        slot_id: clean_slot.to_string(),
        display_name: if display_name.trim().is_empty() {
            clean_slot.to_string()
        } else {
            display_name.trim().to_string()
        },
        timestamp_unix_s: now_s,
        world_hash: world_hash.to_string(),
        playtime_secs: if playtime_secs.is_finite() && playtime_secs >= 0.0 {
            playtime_secs
        } else {
            0.0
        },
        entity_count,
        sha256_checksum: checksum,
    };

    let file_obj = SaveGameFile {
        header: header.clone(),
        payload,
    };
    let encoded = serde_json::to_vec_pretty(&file_obj)
        .map_err(|e| format!("failed to serialize save file: {e}"))?;

    let final_path = save_slot_path(save_dir, clean_slot)?;
    let tmp_path = save_dir.join(format!(
        "{clean_slot}.aethersave.tmp.{}.{now_s}",
        std::process::id()
    ));

    {
        let mut f = fs::File::create(&tmp_path)
            .map_err(|e| format!("failed to create temp save '{}': {e}", tmp_path.display()))?;
        f.write_all(&encoded)
            .map_err(|e| format!("failed to write temp save '{}': {e}", tmp_path.display()))?;
        f.sync_all()
            .map_err(|e| format!("failed to sync temp save '{}': {e}", tmp_path.display()))?;
    }

    // Windows fs::rename fails if destination exists; remove existing before rename.
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("failed to finalize save '{}': {e}", final_path.display())
    })?;

    Ok((final_path, header))
}

/// Load a save slot and verify its SHA-256 payload checksum against tampering/corruption.
pub fn load_save_slot_verified(save_dir: &Path, slot_id: &str) -> Result<SaveGameFile, String> {
    let path = save_slot_path(save_dir, slot_id)?;
    let meta = fs::metadata(&path)
        .map_err(|e| format!("save slot '{}' not found: {e}", path.display()))?;
    if meta.len() > MAX_SAVE_FILE_BYTES {
        return Err(format!(
            "save file '{}' exceeds {MAX_SAVE_FILE_BYTES} byte safety cap",
            path.display()
        ));
    }
    let bytes = fs::read(&path)
        .map_err(|e| format!("failed to read save '{}': {e}", path.display()))?;
    let raw: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("corrupt save JSON in '{}': {e}", path.display()))?;
    let migrated = migrate_save_schema(raw)?;
    let parsed: SaveGameFile = serde_json::from_value(migrated)
        .map_err(|e| format!("invalid save file schema in '{}': {e}", path.display()))?;

    let expected = compute_payload_sha256(&parsed.payload)?;
    if !parsed
        .header
        .sha256_checksum
        .eq_ignore_ascii_case(&expected)
    {
        return Err(format!(
            "save slot '{slot_id}' failed SHA-256 integrity check (expected {}, header had {})",
            expected, parsed.header.sha256_checksum
        ));
    }
    Ok(parsed)
}

/// List all valid save-slot headers in `save_dir`, sorted newest first.
pub fn list_save_slots(save_dir: &Path) -> Result<Vec<SaveSlotHeader>, String> {
    if !save_dir.exists() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(save_dir)
        .map_err(|e| format!("failed to read save directory '{}': {e}", save_dir.display()))?;
    let mut headers = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.ends_with(SAVE_FILE_EXT) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_SAVE_FILE_BYTES {
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(file) = serde_json::from_slice::<SaveGameFile>(&bytes) {
                headers.push(file.header);
            }
        }
    }
    headers.sort_by(|a, b| {
        b.timestamp_unix_s
            .cmp(&a.timestamp_unix_s)
            .then_with(|| a.slot_id.cmp(&b.slot_id))
    });
    Ok(headers)
}

/// Delete a save slot if present; returns `true` if deleted.
pub fn delete_save_slot(save_dir: &Path, slot_id: &str) -> Result<bool, String> {
    let path = save_slot_path(save_dir, slot_id)?;
    if !path.exists() {
        return Ok(false);
    }
    fs::remove_file(&path)
        .map_err(|e| format!("failed to delete save '{}': {e}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::narrative::QuestStatus;
    use crate::scene::{InputBinding, InputSource};
    use crate::world_doc::Transform;
    use glam::{Quat, Vec3};

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "aether_save_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&p);
        p
    }

    #[test]
    fn atomic_save_and_verified_load_round_trip_scene_narrative_and_input() {
        let dir = temp_dir("roundtrip");
        let mut scene = UnifiedScene::new("TestDungeon");
        let hero_id = scene.spawn("Hero");
        if let Some(ent) = scene.get_mut(hero_id) {
            ent.transform = Transform::from_trs(Vec3::new(1.0, 2.0, 3.0), Quat::IDENTITY, Vec3::ONE);
        }
        scene
            .narrative
            .quests
            .add_quest(
                "q_intro",
                "Escape",
                vec!["Find the exit".to_string()],
                QuestStatus::Active,
            )
            .expect("add quest");

        let mut input = InputSystem::new(GamepadKind::Xbox);
        input.deadzone = 0.22;
        input.push_context(InputContext {
            name: "gameplay".to_string(),
            bindings: vec![InputBinding {
                action: "jump".to_string(),
                source: InputSource::Key("Space".to_string()),
                scale: 1.0,
            }],
            blocks_lower: false,
        });
        assert!(input.rebind_action("gameplay", "jump", InputSource::Key("KeyE".to_string())));

        let mut custom = BTreeMap::new();
        custom.insert("gold".to_string(), serde_json::json!(250));
        let payload = SaveGamePayload {
            scene,
            input_profile: InputProfile::from_input_system(&input),
            custom_data: custom,
        };

        let (path, hdr) = write_save_slot_atomic(
            &dir,
            "slot_1",
            "Chapter 1 Checkpoint",
            123.5,
            "hash_abc",
            payload,
        )
        .expect("write save slot");
        assert!(path.is_file());
        assert_eq!(hdr.schema_version, SAVE_SCHEMA_VERSION);
        assert_eq!(hdr.entity_count, 1);

        let loaded = load_save_slot_verified(&dir, "slot_1").expect("load verified");
        assert_eq!(loaded.header.display_name, "Chapter 1 Checkpoint");
        assert_eq!(loaded.payload.scene.entities.len(), 1);
        assert!(loaded.payload.scene.narrative.quests.quests.contains_key("q_intro"));
        assert_eq!(loaded.payload.custom_data["gold"], serde_json::json!(250));

        let mut restored_input = InputSystem::default();
        loaded
            .payload
            .input_profile
            .apply_to_input_system(&mut restored_input);
        assert_eq!(restored_input.gamepad_kind, GamepadKind::Xbox);
        assert!((restored_input.deadzone - 0.22).abs() < 1e-5);
        assert_eq!(
            restored_input.contexts()[0].bindings[0].source,
            InputSource::Key("KeyE".to_string())
        );

        let slots = list_save_slots(&dir).expect("list slots");
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].slot_id, "slot_1");

        assert!(delete_save_slot(&dir, "slot_1").expect("delete"));
        assert!(list_save_slots(&dir).expect("list empty").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tamper_and_path_traversal_are_rejected() {
        let dir = temp_dir("tamper");
        assert!(validate_slot_id("../evil").is_err());
        assert!(validate_slot_id("a/b").is_err());
        assert!(validate_slot_id("").is_err());

        let payload = SaveGamePayload {
            scene: UnifiedScene::new("Clean"),
            input_profile: InputProfile::default(),
            custom_data: BTreeMap::new(),
        };
        let (path, _) = write_save_slot_atomic(&dir, "tamper_test", "Clean", 1.0, "h1", payload)
            .expect("write");

        let mut text = fs::read_to_string(&path).expect("read");
        text = text.replace("\"Clean\"", "\"Hacked\"");
        fs::write(&path, text).expect("tamper");

        let err = load_save_slot_verified(&dir, "tamper_test").unwrap_err();
        assert!(err.contains("SHA-256"), "unexpected error: {err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
