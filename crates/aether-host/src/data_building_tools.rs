//! Host tools for data-driven definitions (with `notify` hot reload), transactional slot
//! inventories, multi-container crafting, and the lattice building core (with sized box visuals
//! in `UnifiedScene`, physics debris on collapse, save/load persistence, and deterministic hashing).

use crate::app::NativeAgentSession;
use aether_core::building::{
    BuildingPieceInstance, BuildingTickReport, BuildingWorld, CornerSide, DebrisEvent, EdgeSide,
    PlaceRequest,
    PlacedStationInstance, TerrainSample,
};
use aether_core::defs::{DefKind, DefRegistry, DefValidationError, ItemStackSpec};
use aether_core::inventory::{ContainerKind, InventoryStore};
use aether_core::physics::{Collider, RigidBody};
use aether_core::world_doc::{EntityId, MaterialGraphDef, MaterialId, MeshRef, Transform};
use glam::{Quat, Vec3};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

// ============================================================================
// Typed MCP Tool Argument Structs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsLoadArgs {
    /// Directory path containing `.json` definition files for a content pack.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsListArgs {
    /// Optional record kind filter (`item`, `recipe`, `building_tier`, `building_piece`, `station`, `loot_table`, `skill`, `tunable`).
    pub kind: Option<String>,
    /// Optional ID prefix filter.
    pub prefix: Option<String>,
    /// If `true`, return only records marked tunable or containing tunable fields.
    pub only_tunable: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsGetArgs {
    /// Record kind (`item`, `recipe`, `building_tier`, `building_piece`, `station`, `loot_table`, `skill`, `tunable`).
    pub kind: String,
    /// Stable string ID of the record.
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsValidateArgs {
    /// Optional directory path to validate without modifying live state. Omit to validate the currently loaded pack.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsSetFieldArgs {
    /// Record kind (`item`, `recipe`, `building_tier`, `building_piece`, `station`, `loot_table`, `skill`, `tunable`).
    pub kind: String,
    /// Stable string ID of the record.
    pub id: String,
    /// Dot-separated field path (e.g. `"value"`, `"wall_max_hp"`, `"weight_kg"`).
    pub field: String,
    /// New JSON value for the field.
    pub value: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsReloadArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefsExplainArgs {
    /// Record kind (`item`, `recipe`, `building_tier`, `building_piece`, `station`, `loot_table`, `skill`, `tunable`).
    pub kind: String,
    /// Stable string ID of the record.
    pub id: String,
    /// Optional dot-separated field path to explain.
    pub field: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InventoryCreateArgs {
    pub container_id: String,
    /// Owner kind (`player`, `crate`, `station`, `vehicle`, `drop_bag`, `pile`). Defaults to `"crate"`.
    pub owner_kind: Option<String>,
    /// World position `[x, y, z]`. Defaults to `[0, 0, 0]`.
    pub position: Option<[f32; 3]>,
    /// Slot count (default `16`).
    pub slot_capacity: Option<usize>,
    /// Optional carry weight cap / soft encumbrance threshold in kg.
    pub max_weight_kg: Option<f32>,
    /// If `true`, reject inserts exceeding `max_weight_kg`. Default `false`.
    pub enforce_weight_cap: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InventoryGrantArgs {
    pub container_id: String,
    pub items: Vec<ItemStackSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InventoryTransferArgs {
    /// Action: `"move_slot"`, `"split"`, `"merge"`, `"transfer"`, `"drop"`, `"pickup"`.
    pub action: String,
    pub src_container: Option<String>,
    pub dst_container: Option<String>,
    pub src_slot: Option<usize>,
    pub dst_slot: Option<usize>,
    pub item_id: Option<String>,
    pub count: Option<u32>,
    pub require_full: Option<bool>,
    pub drop_pos: Option<[f32; 3]>,
    pub pile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InventoryInspectArgs {
    /// Optional specific container ID. Omit to inspect all containers and world totals.
    pub container_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CraftExecuteArgs {
    pub recipe_id: String,
    pub actor_container: String,
    pub output_container: Option<String>,
    /// Station definition ID used to craft (defaults to `"hand"`). Non-hand stations must be placed within `radius_m`.
    pub station_def_id: Option<String>,
    /// Optional actor progression level for `unlock_level` checks.
    pub actor_level: Option<u32>,
    pub station_pos: Option<[f32; 3]>,
    pub radius_m: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildPlaceArgs {
    pub piece_def_id: String,
    pub cluster: Option<u64>,
    pub cell: Option<[i32; 3]>,
    pub edge_side: Option<EdgeSide>,
    pub corner_side: Option<CornerSide>,
    pub rotation_90: Option<u8>,
    pub free_world_pos: Option<[f32; 3]>,
    pub free_yaw_deg: Option<f32>,
    pub terrain: Option<TerrainSample>,
    pub as_ghost: Option<bool>,
    /// Optional initial open state for openable pieces (e.g. doors).
    pub is_open: Option<bool>,
    /// Optional actor progression level for `unlock_level` checks.
    pub actor_level: Option<u32>,
    /// Container IDs to pay materials from. Omit for nearby player containers at a free-placement
    /// position. Snapped placement requires explicit IDs. Preview can omit both for geometry only.
    pub actor_containers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildUpgradeArgs {
    pub piece_id: u64,
    pub target_piece_def_id: String,
    pub actor_level: Option<u32>,
    pub actor_containers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildDamageArgs {
    /// Specific piece ID for direct damage. Omit when using `active_sky_hazards` or `hazard_intensities`.
    pub piece_id: Option<u64>,
    /// Direct HP damage to apply to `piece_id`.
    pub damage: Option<f32>,
    /// Active sky-exposed hazard IDs (matched against tier `sky_hazard_hp_per_s`, e.g. `["corrosive"]`).
    pub active_sky_hazards: Option<Vec<String>>,
    /// Map of hazard ID -> intensity (matched against tier `intensity_hazard_thresholds`, e.g. `{"wind": 80.0}`).
    pub hazard_intensities: Option<BTreeMap<String, f32>>,
    /// Duration in seconds for hazard damage (default `1.0`).
    pub dt_s: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildRepairArgs {
    pub piece_id: u64,
    /// Optional HP to restore. Omit for full repair.
    pub hp_to_restore: Option<f32>,
    pub actor_containers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildRemoveArgs {
    pub piece_id: u64,
    /// Container ID to receive the material refund (spills to drop pile if full).
    pub refund_container: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildInspectStabilityArgs {
    /// Optional specific piece ID. Omit to inspect the whole building world.
    pub piece_id: Option<u64>,
    /// Optional world position `[x, y, z]` to evaluate shelter closure percentage.
    pub shelter_pos: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildPlaceStationArgs {
    pub station_def_id: String,
    pub position: [f32; 3],
    pub yaw_deg: Option<f32>,
    /// Whether to consume the station's placeable item from `actor_containers` (default `true`).
    pub consume_item: Option<bool>,
    pub actor_containers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BuildStepArgs {
    pub dt_s: f32,
    /// Active sky-exposed hazard IDs for this step (matched against tier `sky_hazard_hp_per_s`).
    pub active_sky_hazards: Option<Vec<String>>,
    /// Map of hazard ID -> intensity for this step (matched against tier `intensity_hazard_thresholds`).
    pub hazard_intensities: Option<BTreeMap<String, f32>>,
}

// ============================================================================
// Host State & Hot-Reload Watcher
// ============================================================================

pub struct DataBuildingHostState {
    pub defs: DefRegistry,
    pub inventories: InventoryStore,
    pub building: BuildingWorld,
    pub active: bool,
    watcher: Option<RecommendedWatcher>,
    watch_rx: mpsc::Receiver<notify::Result<Event>>,
    watched_dir: Option<PathBuf>,
    pub last_reload_error: Option<Vec<DefValidationError>>,
    pub last_reload_warnings: Vec<String>,
    pub piece_entities: BTreeMap<u64, Vec<EntityId>>,
    pub station_entities: BTreeMap<u64, EntityId>,
    pub role_materials: BTreeMap<String, MaterialId>,
    pub debris_bodies: Vec<(u32, f32)>,
}

pub(crate) struct StagedBuildingSave {
    defs: DefRegistry,
    inventories: InventoryStore,
    building: BuildingWorld,
    warnings: Vec<String>,
}

impl Default for DataBuildingHostState {
    fn default() -> Self {
        Self::new()
    }
}

impl DataBuildingHostState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let watcher = notify::recommended_watcher(move |res| {
            let _ = tx.send(res);
        })
        .ok();
        Self {
            defs: DefRegistry::sample_neutral_pack(),
            inventories: InventoryStore::new(),
            building: BuildingWorld::new(),
            active: false,
            watcher,
            watch_rx: rx,
            watched_dir: None,
            last_reload_error: None,
            last_reload_warnings: Vec::new(),
            piece_entities: BTreeMap::new(),
            station_entities: BTreeMap::new(),
            role_materials: BTreeMap::new(),
            debris_bodies: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Ensure `"player_default"` exists with capacity and materials for all 4 neutral tiers
    /// (used by the legacy `native_survival_build` entrypoint on the unified building world).
    pub fn ensure_survival_default_player(&mut self) -> Result<(), String> {
        if self.inventories.containers.contains_key("player_default") {
            return Ok(());
        }
        self.inventories
            .create_container(
                "player_default",
                ContainerKind::Player,
                [0.0, 0.0, 0.0],
                128,
                None,
                false,
            )
            .map_err(|e| format!("create player_default container: {e}"))?;
        for (item_id, qty) in [
            ("plank", 400),
            ("fastener", 400),
            ("iron_bar", 200),
            ("stone_block", 400),
            ("sealant", 200),
            ("steel_plate", 200),
        ] {
            if self.defs.items.contains_key(item_id) {
                self.inventories
                    .insert_items("player_default", item_id, qty, &self.defs)
                    .map_err(|e| format!("grant '{item_id}' to player_default: {e}"))?;
            }
        }
        Ok(())
    }

    fn watch_pack_dir(&mut self, dir: &Path) {
        let Some(w) = self.watcher.as_mut() else {
            return;
        };
        if let Some(prev) = self.watched_dir.take() {
            let _ = w.unwatch(&prev);
        }
        if w.watch(dir, RecursiveMode::Recursive).is_ok() {
            self.watched_dir = Some(dir.to_path_buf());
        }
    }

    /// Re-check placed pieces and inventories against the current definitions after a reload.
    pub fn recheck_world_against_defs(&mut self) -> Vec<String> {
        self.building.recompute_stability_only(&self.defs);
        let mut warnings = Vec::new();
        for (&pid, p) in &self.building.pieces {
            if !self.defs.building_pieces.contains_key(&p.piece_def_id) {
                warnings.push(format!(
                    "placed piece {} references removed/renamed piece_def_id '{}'",
                    pid, p.piece_def_id
                ));
            }
        }
        for (&sid, st) in &self.building.stations {
            if !self.defs.stations.contains_key(&st.station_def_id) {
                warnings.push(format!(
                    "placed station {} references removed/renamed station_def_id '{}'",
                    sid, st.station_def_id
                ));
            }
        }
        for (cid, comp) in &self.inventories.containers {
            for stack in comp.slots.iter().flatten() {
                if !self.defs.items.contains_key(&stack.item_id) {
                    warnings.push(format!(
                        "container '{}' holds unknown item_id '{}'",
                        cid, stack.item_id
                    ));
                }
            }
        }
        self.last_reload_warnings = warnings.clone();
        warnings
    }

    /// Poll `notify` events and atomically hot-reload if any `.json` file changed.
    pub fn poll_hot_reload(&mut self) -> bool {
        let mut saw_json_change = false;
        while let Ok(ev_res) = self.watch_rx.try_recv() {
            if let Ok(ev) = ev_res {
                if matches!(ev.kind, EventKind::Access(_)) {
                    continue;
                }
                if ev.paths.iter().any(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                }) {
                    saw_json_change = true;
                }
            }
        }
        if saw_json_change {
            if let Some(dir) = self.defs.pack_root.clone() {
                match self.defs.reload_from_dir(&dir) {
                    Ok(_) => {
                        self.last_reload_error = None;
                        let _ = self.recheck_world_against_defs();
                        return true;
                    }
                    Err(errs) => {
                        self.last_reload_error = Some(errs);
                    }
                }
            }
        }
        false
    }

    pub fn deterministic_hash(&self) -> String {
        let canonical = json!({
            "pack_id": self.defs.pack_id,
            "defs_hash": self.defs.deterministic_hash(),
            "inventories_hash": self.inventories.deterministic_hash(),
            "building_hash": self.building.deterministic_hash(),
        });
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        hex_encode(&hasher.finalize())
    }

    pub fn export_save_value(&self) -> Value {
        let obj = json!({
            "version": 2,
            "pack_id": self.defs.pack_id,
            "base_defs_hash": self.defs.base_hash,
            "defs_hash": self.defs.deterministic_hash(),
            "live_overrides": self.defs.export_live_overrides(),
            "inventories": self.inventories.to_save_json(),
            "building": self.building.to_save_json(),
        });
        Value::String(serde_json::to_string(&obj).expect("data_building save serializes"))
    }

    /// Atomically import saved state. Refuses on `pack_id` mismatch, warns on `base_defs_hash` mismatch,
    /// and leaves `self` completely untouched if any part of the save fails to parse or validate.
    pub fn import_save_value(&mut self, val: &Value) -> Result<Vec<String>, String> {
        let staged = self.stage_save_value(val)?;
        Ok(self.apply_staged_save(staged))
    }

    pub(crate) fn stage_save_value(&self, val: &Value) -> Result<StagedBuildingSave, String> {
        let owned: Value;
        let obj = match val {
            Value::String(s) => {
                owned = serde_json::from_str(s)
                    .map_err(|e| format!("invalid data_building save string: {e}"))?;
                &owned
            }
            other => other,
        };

        if !obj.is_object() {
            return Err("invalid data_building save: expected an object".into());
        }

        let mut warnings = Vec::new();
        if let Some(saved_pack_id) = obj.get("pack_id").and_then(Value::as_str) {
            if !saved_pack_id.is_empty()
                && !self.defs.pack_id.is_empty()
                && saved_pack_id != self.defs.pack_id
            {
                return Err(format!(
                    "save pack_id '{}' does not match loaded pack '{}'",
                    saved_pack_id, self.defs.pack_id
                ));
            }
        }
        if let Some(saved_base_hash) = obj.get("base_defs_hash").and_then(Value::as_str) {
            if !saved_base_hash.is_empty()
                && !self.defs.base_hash.is_empty()
                && saved_base_hash != self.defs.base_hash
            {
                warnings.push(format!(
                    "definition pack hash changed since save (saved {}, loaded {}); compatibility mode active",
                    saved_base_hash, self.defs.base_hash
                ));
            }
        }

        // Stage everything onto clones BEFORE mutating `self`
        let mut next_defs = self.defs.clone();
        if let Some(ov) = obj.get("live_overrides") {
            let map: BTreeMap<String, Value> = serde_json::from_value(ov.clone())
                .map_err(|e| format!("invalid live_overrides: {e}"))?;
            next_defs.apply_live_overrides(&map)?;
        }
        let building = obj.get("building").ok_or("missing building in data_building save")?;
        let next_building = BuildingWorld::from_save_json(building, &next_defs)?;
        let inventories = obj
            .get("inventories")
            .ok_or("missing inventories in data_building save")?;
        let next_inventories = InventoryStore::from_save_json(inventories)?;

        Ok(StagedBuildingSave {
            defs: next_defs,
            inventories: next_inventories,
            building: next_building,
            warnings,
        })
    }

    fn apply_staged_save(&mut self, staged: StagedBuildingSave) -> Vec<String> {
        self.defs = staged.defs;
        self.inventories = staged.inventories;
        self.building = staged.building;
        self.active = true;
        self.debris_bodies.clear();
        staged.warnings
    }

    pub(crate) fn restore_for_loaded_scene(
        &mut self,
        staged: Option<StagedBuildingSave>,
    ) -> Vec<String> {
        match staged {
            Some(staged) => {
                self.piece_entities.clear();
                self.station_entities.clear();
                self.role_materials.clear();
                self.apply_staged_save(staged)
            }
            None => {
                *self = Self::new();
                Vec::new()
            }
        }
    }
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

// ============================================================================
// Scene Box Visuals & Physics Debris Sync
// ============================================================================

fn ensure_role_material(
    session: &mut NativeAgentSession,
    key: &str,
    base_color: [f32; 4],
    roughness: f32,
    metallic: f32,
    emissive: [f32; 3],
) -> MaterialId {
    if let Some(&mid) = session.data_building_mut().role_materials.get(key) {
        if session.unified_bridge().scene.materials.contains_key(&mid) {
            return mid;
        }
    }
    let mat_name = format!("building_mat_{key}");
    if let Some(existing_mid) = session
        .unified_bridge()
        .scene
        .materials
        .values()
        .find(|m| m.name == mat_name)
        .map(|m| m.id)
    {
        session
            .data_building_mut()
            .role_materials
            .insert(key.to_string(), existing_mid);
        return existing_mid;
    }
    let next_raw = session
        .unified_bridge()
        .scene
        .materials
        .keys()
        .map(|m| m.0)
        .max()
        .unwrap_or(100)
        + 1;
    let mid = MaterialId(next_raw);
    let mat = MaterialGraphDef {
        id: mid,
        name: format!("building_mat_{key}"),
        preset: "custom".to_string(),
        base_color,
        metallic,
        roughness,
        emissive,
        alpha_blend: base_color[3] < 0.99,
        ..MaterialGraphDef::default()
    };
    session.unified_bridge_mut().scene.materials.insert(mid, mat);
    session
        .data_building_mut()
        .role_materials
        .insert(key.to_string(), mid);
    mid
}

fn piece_material_props(piece: &BuildingPieceInstance, defs: &DefRegistry) -> (String, [f32; 4], f32, f32, [f32; 3]) {
    let family = defs
        .building_pieces
        .get(&piece.piece_def_id)
        .map(|d| d.piece_family.as_str())
        .unwrap_or("wall");
    if family.contains("glass") {
        return ("glass".into(), [0.58, 0.82, 0.96, 0.35], 0.10, 0.05, [0.06, 0.10, 0.14]);
    }
    if family.contains("door") && !family.contains("doorway") {
        return ("door".into(), [0.30, 0.18, 0.09, 1.0], 0.75, 0.05, [0.0; 3]);
    }
    if family.contains("window") {
        return ("window_frame".into(), [0.52, 0.38, 0.22, 1.0], 0.70, 0.05, [0.04, 0.02, 0.0]);
    }
    if family.contains("roof") {
        let base = defs
            .effective_piece_tier(&piece.piece_def_id)
            .map(|t| t.color_rgba)
            .unwrap_or([0.36, 0.24, 0.14, 1.0]);
        let roof_col = [base[0] * 0.82, base[1] * 0.80, base[2] * 0.78, 1.0];
        return (format!("roof_{}", piece.piece_def_id), roof_col, 0.82, 0.05, [0.0; 3]);
    }
    if let Some(tier) = defs.effective_piece_tier(&piece.piece_def_id) {
        let metallic = if tier.tier_index >= 4 { 0.75 } else { 0.08 };
        let rough = if tier.tier_index >= 4 { 0.35 } else { 0.80 };
        return (tier.id.clone(), tier.color_rgba, rough, metallic, [0.0; 3]);
    }
    ("default".into(), [0.5, 0.5, 0.5, 1.0], 0.7, 0.0, [0.0; 3])
}

pub(crate) fn sync_piece_entity(session: &mut NativeAgentSession, piece: &BuildingPieceInstance) {
    let (mat_key, color, rough, metal, emissive, family, is_sloped_roof) = {
        let defs = &session.data_building().defs;
        let (k, c, r, m, e) = piece_material_props(piece, defs);
        let pdef = defs.building_pieces.get(&piece.piece_def_id);
        let fam = pdef.map(|d| d.piece_family.clone()).unwrap_or_else(|| "wall".to_string());
        let sloped = pdef.is_some_and(|d| d.tags.iter().any(|t| t == "sloped_roof"));
        (k, c, r, m, e, fam, sloped)
    };

    let mat_id = ensure_role_material(session, &mat_key, color, rough, metal, emissive);
    let base_rot = Quat::from_rotation_y(piece.world_yaw_rad);
    let center = Vec3::from_array(piece.world_pos);
    let ext = piece.box_extents_m;

    // Build sub-part transforms (local offset, local rotation, scale) so doorways and window frames
    // render as real hollow frames rather than solid opaque cubes!
    let mut parts: Vec<(Vec3, Quat, Vec3)> = Vec::new();
    if family.contains("doorway") {
        let door_w = (ext[0] * 0.44).min(1.15);
        let side_w = ((ext[0] - door_w) * 0.5).max(0.18);
        let door_h = (ext[1] * 0.78).min(2.2);
        let top_h = (ext[1] - door_h).max(0.25);
        let side_x = (door_w + side_w) * 0.5;
        let top_y = (ext[1] - top_h) * 0.5;
        parts.push((Vec3::new(-side_x, 0.0, 0.0), Quat::IDENTITY, Vec3::new(side_w, ext[1], ext[2])));
        parts.push((Vec3::new(side_x, 0.0, 0.0), Quat::IDENTITY, Vec3::new(side_w, ext[1], ext[2])));
        parts.push((Vec3::new(0.0, top_y, 0.0), Quat::IDENTITY, Vec3::new(door_w, top_h, ext[2])));
    } else if family.contains("window") {
        let win_w = (ext[0] * 0.52).min(1.3);
        let side_w = ((ext[0] - win_w) * 0.5).max(0.18);
        let sill_h = (ext[1] * 0.34).max(0.35);
        let head_h = (ext[1] * 0.24).max(0.25);
        let side_x = (win_w + side_w) * 0.5;
        parts.push((Vec3::new(-side_x, 0.0, 0.0), Quat::IDENTITY, Vec3::new(side_w, ext[1], ext[2])));
        parts.push((Vec3::new(side_x, 0.0, 0.0), Quat::IDENTITY, Vec3::new(side_w, ext[1], ext[2])));
        parts.push((Vec3::new(0.0, -ext[1] * 0.5 + sill_h * 0.5, 0.0), Quat::IDENTITY, Vec3::new(win_w, sill_h, ext[2])));
        parts.push((Vec3::new(0.0, ext[1] * 0.5 - head_h * 0.5, 0.0), Quat::IDENTITY, Vec3::new(win_w, head_h, ext[2])));
    } else if family.contains("door") && !family.contains("doorway") && piece.is_open {
        // Swing open 75 degrees around left hinge edge so interior is clearly visible
        let swing = Quat::from_rotation_y(75.0_f32.to_radians());
        let hinge_local = Vec3::new(-ext[0] * 0.5, 0.0, 0.0);
        let leaf_offset = hinge_local + swing * Vec3::new(ext[0] * 0.5, 0.0, 0.0);
        parts.push((leaf_offset, swing, Vec3::from_array(ext)));
    } else if is_sloped_roof {
        parts.push((Vec3::ZERO, Quat::from_rotation_x(20.0_f32.to_radians()), Vec3::from_array(ext)));
    } else {
        parts.push((Vec3::ZERO, Quat::IDENTITY, Vec3::from_array(ext)));
    }

    // Remove any previous entities for this piece if count changed
    if let Some(old_ids) = session.data_building_mut().piece_entities.remove(&piece.id) {
        for eid in old_ids {
            let _ = session.unified_bridge_mut().scene.delete(eid);
        }
    }

    let root = session.unified_bridge().root_entity_id;
    let mut new_ids = Vec::with_capacity(parts.len());
    for (idx, (local_off, local_rot, scale)) in parts.into_iter().enumerate() {
        let name = if idx == 0 {
            format!("build_piece_{}_{}", piece.id, piece.piece_def_id)
        } else {
            format!("build_piece_{}_{}_p{}", piece.id, piece.piece_def_id, idx)
        };
        let existing_eid = session
            .unified_bridge()
            .scene
            .entities
            .values()
            .find(|e| e.name == name)
            .map(|e| e.id);
        let eid = match existing_eid {
            Some(id) => id,
            None => {
                let nid = session.unified_bridge_mut().scene.spawn(name);
                session.unified_bridge_mut().scene.reparent(nid, Some(root));
                nid
            }
        };
        let world_pos = center + base_rot * local_off;
        let world_rot = base_rot * local_rot;
        if let Some(ent) = session.unified_bridge_mut().scene.get_mut(eid) {
            ent.transform = Transform::from_trs(world_pos, world_rot, scale);
            ent.material = Some(mat_id);
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
            ent.tags.insert("building_piece".to_string());
            ent.visible = true;
        }
        new_ids.push(eid);
    }
    session.data_building_mut().piece_entities.insert(piece.id, new_ids);
}

fn sync_station_entity(session: &mut NativeAgentSession, st: &PlacedStationInstance) {
    let (color, emissive) = {
        let defs = &session.data_building().defs;
        let def = defs.stations.get(&st.station_def_id);
        let c = def.map(|d| d.color_rgba).unwrap_or([0.2, 0.2, 0.22, 1.0]);
        let em = if def.is_some_and(|d| d.heat_boost_c > 0.0) {
            [0.85, 0.30, 0.05]
        } else {
            [0.0, 0.0, 0.0]
        };
        (c, em)
    };
    let mat_id = ensure_role_material(
        session,
        &format!("station_{}", st.station_def_id),
        color,
        0.55,
        0.35,
        emissive,
    );
    let tr = Transform::from_trs(
        Vec3::from_array([
            st.position[0],
            st.position[1] + st.box_extents_m[1] * 0.5,
            st.position[2],
        ]),
        Quat::from_rotation_y(st.yaw_rad),
        Vec3::from_array(st.box_extents_m),
    );
    let root = session.unified_bridge().root_entity_id;
    let expected_name = format!("station_{}_{}", st.id, st.station_def_id);
    let existing_sid = session
        .data_building()
        .station_entities
        .get(&st.id)
        .copied()
        .or_else(|| {
            session
                .unified_bridge()
                .scene
                .entities
                .values()
                .find(|e| e.name == expected_name)
                .map(|e| e.id)
        });
    let eid = if let Some(id) = existing_sid {
        if session.unified_bridge().scene.entities.contains_key(&id) {
            session
                .data_building_mut()
                .station_entities
                .insert(st.id, id);
            id
        } else {
            let nid = session.unified_bridge_mut().scene.spawn(expected_name);
            session.unified_bridge_mut().scene.reparent(nid, Some(root));
            session
                .data_building_mut()
                .station_entities
                .insert(st.id, nid);
            nid
        }
    } else {
        let nid = session.unified_bridge_mut().scene.spawn(expected_name);
        session.unified_bridge_mut().scene.reparent(nid, Some(root));
        session
            .data_building_mut()
            .station_entities
            .insert(st.id, nid);
        nid
    };
    if let Some(ent) = session.unified_bridge_mut().scene.get_mut(eid) {
        ent.transform = tr;
        ent.material = Some(mat_id);
        ent.mesh = Some(MeshRef {
            asset_path: "primitive:cube".to_string(),
            bounds_min: [-0.5, -0.5, -0.5],
            bounds_max: [0.5, 0.5, 0.5],
            ..Default::default()
        });
        ent.tags.insert("building_station".to_string());
        ent.visible = true;
    }
}

pub(crate) fn despawn_piece_entity(session: &mut NativeAgentSession, piece_id: u64) {
    if let Some(eids) = session.data_building_mut().piece_entities.remove(&piece_id) {
        for eid in eids {
            let _ = session.unified_bridge_mut().scene.delete(eid);
        }
    }
}

pub(crate) fn spawn_physics_debris(session: &mut NativeAgentSession, events: &[DebrisEvent]) {
    for ev in events {
        let body_id = 900_000 + ev.piece_id as u32;
        let he = [
            (ev.box_extents_m[0] * 0.5).max(0.05),
            (ev.box_extents_m[1] * 0.5).max(0.05),
            (ev.box_extents_m[2] * 0.5).max(0.05),
        ];
        let mut rb = RigidBody::dynamic(body_id, ev.position, 25.0, Collider::Box { half_extents: he });
        rb.velocity = ev.initial_velocity;
        session.physics_mut().add_body(rb);
        session.data_building_mut().debris_bodies.push((body_id, 8.0));
    }
}

pub(crate) fn tick_debris_bodies(session: &mut NativeAgentSession, dt_s: f32) -> usize {
    let dt = dt_s.max(0.0);
    let mut expired = Vec::new();
    let bodies = &mut session.data_building_mut().debris_bodies;
    bodies.retain_mut(|(id, ttl)| {
        *ttl -= dt;
        if *ttl <= 0.0 {
            expired.push(*id);
            false
        } else {
            true
        }
    });
    let mut removed = 0usize;
    for id in expired {
        if session.physics_mut().remove_body(id) {
            removed += 1;
        }
    }
    removed
}

pub fn resync_all_building_visuals(session: &mut NativeAgentSession) {
    let pieces: Vec<BuildingPieceInstance> = session
        .data_building()
        .building
        .pieces
        .values()
        .cloned()
        .collect();
    let stations: Vec<PlacedStationInstance> = session
        .data_building()
        .building
        .stations
        .values()
        .cloned()
        .collect();

    // Remove stale piece entities if any
    let live_piece_ids: std::collections::BTreeSet<u64> = pieces.iter().map(|p| p.id).collect();
    let stale: Vec<u64> = session
        .data_building()
        .piece_entities
        .keys()
        .copied()
        .filter(|id| !live_piece_ids.contains(id))
        .collect();
    for id in stale {
        despawn_piece_entity(session, id);
    }

    for p in &pieces {
        sync_piece_entity(session, p);
    }
    for s in &stations {
        sync_station_entity(session, s);
    }
    session.unified_bridge_mut().scene.propagate_transforms();
    let _ = session.sync_scene_pub();
}

// ============================================================================
// Tool Dispatch Handlers
// ============================================================================

fn parse_kind(s: &str) -> Result<DefKind, String> {
    DefKind::parse(s).ok_or_else(|| {
        format!(
            "unknown definition kind '{s}' (expected item, recipe, building_tier, building_piece, station, loot_table, skill, or tunable)"
        )
    })
}

/// Use explicit containers or find player containers within the radius of a known origin.
fn default_actor_containers(
    store: &InventoryStore,
    explicit: Option<Vec<String>>,
    origin: Option<[f32; 3]>,
    radius_m: f32,
) -> Vec<String> {
    if let Some(list) = explicit {
        return list;
    }
    let Some(origin) = origin else {
        return Vec::new();
    };
    let r2 = radius_m.max(0.0).powi(2);
    let mut out: Vec<String> = store
        .containers
        .values()
        .filter(|c| c.owner_kind == ContainerKind::Player)
        .filter(|c| {
            let dx = c.position[0] - origin[0];
            let dy = c.position[1] - origin[1];
            let dz = c.position[2] - origin[2];
            dx * dx + dy * dy + dz * dz <= r2 + 1e-4
        })
        .map(|c| c.container_id.clone())
        .collect();
    out.sort();
    out
}

fn build_place_request(args: &BuildPlaceArgs) -> PlaceRequest {
    PlaceRequest {
        piece_def_id: args.piece_def_id.clone(),
        cluster: args.cluster.unwrap_or(0),
        cell: args.cell.unwrap_or([0, 0, 0]),
        edge_side: args.edge_side,
        corner_side: args.corner_side,
        rotation_90: args.rotation_90.unwrap_or(0) & 3,
        free_world_pos: args.free_world_pos,
        free_yaw_deg: args.free_yaw_deg.unwrap_or(0.0),
        terrain: args.terrain.unwrap_or_default(),
        as_ghost: args.as_ghost.unwrap_or(false),
        actor_level: args.actor_level,
    }
}

pub fn defs_load_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: DefsLoadArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("defs_load args: {e}"))?;
    let path = Path::new(&parsed.path);
    match DefRegistry::load_from_dir(path) {
        Ok(reg) => {
            let counts = reg.counts();
            let hash = reg.deterministic_hash();
            let files = reg.loaded_files.clone();
            let db = session.data_building_mut();
            db.defs = reg;
            db.active = true;
            db.last_reload_error = None;
            db.watch_pack_dir(path);
            Ok(json!({
                "ok": true,
                "counts": counts,
                "total_records": counts.total_records(),
                "files": files,
                "defs_hash": hash,
            }))
        }
        Err(errors) => Err(serde_json::to_string(&json!({
            "error": "definition pack validation failed",
            "errors": errors,
        }))
        .unwrap_or_else(|_| "definition pack validation failed".to_string())),
    }
}

pub fn defs_list_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    session.data_building_mut().poll_hot_reload();
    let parsed: DefsListArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("defs_list args: {e}"))?;
    let kind = match parsed.kind.as_deref() {
        Some(k) => Some(parse_kind(k)?),
        None => None,
    };
    let records = session
        .data_building()
        .defs
        .list(kind, parsed.prefix.as_deref(), parsed.only_tunable.unwrap_or(false));
    Ok(json!({
        "ok": true,
        "count": records.len(),
        "records": records,
    }))
}

pub fn defs_get_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    session.data_building_mut().poll_hot_reload();
    let parsed: DefsGetArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("defs_get args: {e}"))?;
    let kind = parse_kind(&parsed.kind)?;
    let record = session.data_building().defs.get_json(kind, &parsed.id)?;
    Ok(json!({
        "ok": true,
        "kind": kind,
        "id": parsed.id,
        "record": record,
    }))
}

pub fn defs_validate_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: DefsValidateArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("defs_validate args: {e}"))?;
    if let Some(p) = parsed.path {
        match DefRegistry::validate_dir(Path::new(&p)) {
            Ok(counts) => Ok(json!({
                "ok": true,
                "valid": true,
                "counts": counts,
                "total_records": counts.total_records(),
                "errors": [],
            })),
            Err(errors) => Ok(json!({
                "ok": true,
                "valid": false,
                "error_count": errors.len(),
                "errors": errors,
            })),
        }
    } else {
        let errs = session.data_building().defs.validate();
        let counts = session.data_building().defs.counts();
        Ok(json!({
            "ok": true,
            "valid": errs.is_empty(),
            "pack_id": session.data_building().defs.pack_id,
            "counts": counts,
            "total_records": counts.total_records(),
            "errors": errs,
        }))
    }
}

pub fn defs_set_field_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: DefsSetFieldArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("defs_set_field args: {e}"))?;
    let kind = parse_kind(&parsed.kind)?;
    let db = session.data_building_mut();
    db.active = true;
    match db.defs.set_field(kind, &parsed.id, &parsed.field, parsed.value) {
        Ok(explained) => Ok(json!({
            "ok": true,
            "explain": explained,
            "defs_hash": db.defs.deterministic_hash(),
        })),
        Err(err) => Err(serde_json::to_string(&err).unwrap_or_else(|_| err.to_string())),
    }
}

pub fn defs_reload_cmd(session: &mut NativeAgentSession, _args: &Value) -> Result<Value, String> {
    let db = session.data_building_mut();
    let Some(dir) = db.defs.pack_root.clone() else {
        return Err("no content-pack directory loaded; call defs_load first".to_string());
    };
    match db.defs.reload_from_dir(&dir) {
        Ok(outcome) => {
            db.last_reload_error = None;
            let warnings = db.recheck_world_against_defs();
            Ok(json!({
                "ok": true,
                "reloaded": true,
                "reload_epoch": outcome.reload_epoch,
                "counts": outcome.counts,
                "defs_hash": outcome.hash,
                "base_defs_hash": outcome.base_hash,
                "dropped_overrides": outcome.dropped_overrides,
                "warnings": warnings,
            }))
        }
        Err(errors) => {
            db.last_reload_error = Some(errors.clone());
            Ok(json!({
                "ok": false,
                "reloaded": false,
                "kept_previous_values": true,
                "reload_epoch": db.defs.reload_epoch,
                "errors": errors,
            }))
        }
    }
}

pub fn defs_explain_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    session.data_building_mut().poll_hot_reload();
    let parsed: DefsExplainArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("defs_explain args: {e}"))?;
    let kind = parse_kind(&parsed.kind)?;
    let exp = session
        .data_building()
        .defs
        .explain(kind, &parsed.id, parsed.field.as_deref())?;
    Ok(json!({
        "ok": true,
        "explain": exp,
    }))
}

pub fn inventory_create_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: InventoryCreateArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("inventory_create args: {e}"))?;
    let owner_kind = parsed
        .owner_kind
        .as_deref()
        .map(|s| ContainerKind::parse(s).ok_or_else(|| format!("unknown owner_kind '{s}'")))
        .transpose()?
        .unwrap_or(ContainerKind::Crate);
    let db = session.data_building_mut();
    db.active = true;
    let cap = parsed.slot_capacity.unwrap_or(16);
    let comp = db
        .inventories
        .create_container(
            parsed.container_id,
            owner_kind,
            parsed.position.unwrap_or([0.0, 0.0, 0.0]),
            cap,
            parsed.max_weight_kg,
            parsed.enforce_weight_cap.unwrap_or(false),
        )
        .map_err(|e| e.to_string())?
        .clone();
    Ok(json!({
        "ok": true,
        "container": comp,
    }))
}

pub fn inventory_grant_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: InventoryGrantArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("inventory_grant args: {e}"))?;
    let db = session.data_building_mut();
    db.active = true;
    let mut staged = db.inventories.clone();
    for spec in &parsed.items {
        staged
            .insert_items(&parsed.container_id, &spec.item_id, spec.count, &db.defs)
            .map_err(|e| e.to_string())?;
    }
    db.inventories = staged;
    let totals = db
        .inventories
        .get(&parsed.container_id)
        .map(|c| c.item_totals())
        .unwrap_or_default();
    let weight = db
        .inventories
        .get(&parsed.container_id)
        .map(|c| c.total_weight_kg(&db.defs))
        .unwrap_or(0.0);
    Ok(json!({
        "ok": true,
        "container_id": parsed.container_id,
        "totals": totals,
        "total_weight_kg": weight,
    }))
}

pub fn inventory_transfer_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: InventoryTransferArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("inventory_transfer args: {e}"))?;
    let db = session.data_building_mut();
    db.active = true;
    let defs = db.defs.clone();
    match parsed.action.as_str() {
        "move_slot" => {
            let sc = parsed.src_container.ok_or("move_slot requires src_container")?;
            let dc = parsed.dst_container.ok_or("move_slot requires dst_container")?;
            let ss = parsed.src_slot.ok_or("move_slot requires src_slot")?;
            let ds = parsed.dst_slot.ok_or("move_slot requires dst_slot")?;
            db.inventories
                .move_slot(&sc, ss, &dc, ds, &defs)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "move_slot", "world_totals": db.inventories.total_item_counts() }))
        }
        "split" => {
            let sc = parsed.src_container.ok_or("split requires src_container")?;
            let dc = parsed.dst_container.ok_or("split requires dst_container")?;
            let ss = parsed.src_slot.ok_or("split requires src_slot")?;
            let ds = parsed.dst_slot.ok_or("split requires dst_slot")?;
            let amt = parsed.count.ok_or("split requires count")?;
            db.inventories
                .split_stack(&sc, ss, &dc, ds, amt, &defs)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "split", "world_totals": db.inventories.total_item_counts() }))
        }
        "merge" => {
            let sc = parsed.src_container.ok_or("merge requires src_container")?;
            let dc = parsed.dst_container.ok_or("merge requires dst_container")?;
            let ss = parsed.src_slot.ok_or("merge requires src_slot")?;
            let ds = parsed.dst_slot.ok_or("merge requires dst_slot")?;
            let moved = db
                .inventories
                .merge_stacks(&sc, ss, &dc, ds, parsed.require_full.unwrap_or(false), &defs)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "merge", "moved": moved, "world_totals": db.inventories.total_item_counts() }))
        }
        "transfer" => {
            let sc = parsed.src_container.ok_or("transfer requires src_container")?;
            let dc = parsed.dst_container.ok_or("transfer requires dst_container")?;
            let iid = parsed.item_id.ok_or("transfer requires item_id")?;
            let amt = parsed.count.ok_or("transfer requires count")?;
            db.inventories
                .transfer_items(&sc, &dc, &iid, amt, &defs)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "transfer", "world_totals": db.inventories.total_item_counts() }))
        }
        "drop" => {
            let sc = parsed.src_container.ok_or("drop requires src_container")?;
            let ss = parsed.src_slot.ok_or("drop requires src_slot")?;
            let amt = parsed.count.ok_or("drop requires count")?;
            let pile_id = db
                .inventories
                .drop_to_pile(&sc, ss, amt, parsed.drop_pos.unwrap_or([0.0; 3]), &defs)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "drop", "pile_id": pile_id, "world_totals": db.inventories.total_item_counts() }))
        }
        "pickup" => {
            let pid = parsed.pile_id.ok_or("pickup requires pile_id")?;
            let dc = parsed.dst_container.ok_or("pickup requires dst_container")?;
            let iid = parsed.item_id.ok_or("pickup requires item_id")?;
            let amt = parsed.count.ok_or("pickup requires count")?;
            db.inventories
                .pickup_from_pile(&pid, &dc, &iid, amt, &defs)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "action": "pickup", "world_totals": db.inventories.total_item_counts() }))
        }
        other => Err(format!("unknown inventory_transfer action '{other}'")),
    }
}

pub fn inventory_inspect_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: InventoryInspectArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("inventory_inspect args: {e}"))?;
    let db = session.data_building();
    if let Some(cid) = parsed.container_id {
        let comp = db.inventories.get(&cid).map_err(|e| e.to_string())?;
        Ok(json!({
            "ok": true,
            "container": comp,
            "totals": comp.item_totals(),
            "total_weight_kg": comp.total_weight_kg(&db.defs),
            "encumbrance_ratio": comp.encumbrance_ratio(&db.defs),
        }))
    } else {
        Ok(json!({
            "ok": true,
            "container_count": db.inventories.containers.len(),
            "containers": db.inventories.containers,
            "world_totals": db.inventories.total_item_counts(),
        }))
    }
}

pub fn craft_execute_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: CraftExecuteArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("craft_execute args: {e}"))?;
    let db = session.data_building_mut();
    db.active = true;
    let defs = db.defs.clone();
    let out_cid = parsed
        .output_container
        .unwrap_or_else(|| parsed.actor_container.clone());
    let station_pos = parsed.station_pos.unwrap_or([0.0; 3]);
    let radius = parsed
        .radius_m
        .unwrap_or_else(|| defs.tunable_f32("crafting.storage_radius_m", 18.0));
    let station_def_id = parsed.station_def_id.as_deref().unwrap_or("hand");
    if station_def_id != "hand" {
        let r2 = radius.max(0.0) * radius.max(0.0);
        let has_station = db.building.stations.values().any(|st| {
            if !st.active || st.station_def_id != station_def_id {
                return false;
            }
            let dx = st.position[0] - station_pos[0];
            let dy = st.position[1] - station_pos[1];
            let dz = st.position[2] - station_pos[2];
            dx * dx + dy * dy + dz * dz <= r2 + 1e-4
        });
        if !has_station {
            return Err(format!(
                "station '{station_def_id}' must be placed and active within {radius:.1} m to craft '{}'",
                parsed.recipe_id
            ));
        }
    }
    let outcome = db
        .inventories
        .craft_immediate(
            &parsed.recipe_id,
            station_def_id,
            parsed.actor_level,
            &parsed.actor_container,
            &out_cid,
            station_pos,
            radius,
            &defs,
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "ok": true,
        "outcome": outcome,
        "world_totals": db.inventories.total_item_counts(),
    }))
}

pub fn build_preview_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildPlaceArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_preview args: {e}"))?;
    let req = build_place_request(&parsed);
    let db = session.data_building();
    let radius = db.defs.tunable_f32("crafting.storage_radius_m", 18.0);
    let check_cost = parsed.actor_containers.is_some() || req.free_world_pos.is_some();
    let actors = default_actor_containers(&db.inventories, parsed.actor_containers, req.free_world_pos, radius);
    let inv_opt = check_cost.then_some((&db.inventories, actors.as_slice()));
    let preview = db.building.preview(&req, inv_opt, &db.defs);
    Ok(json!({
        "ok": true,
        "preview": preview,
    }))
}

pub fn build_place_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildPlaceArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_place args: {e}"))?;
    let req = build_place_request(&parsed);
    if parsed.actor_containers.is_none() && req.free_world_pos.is_none() {
        return Err("build_place requires actor_containers or free_world_pos".into());
    }
    let open_flag = parsed.is_open.unwrap_or(false);
    let piece = {
        let db = session.data_building_mut();
        db.active = true;
        let radius = db.defs.tunable_f32("crafting.storage_radius_m", 18.0);
        let actors = default_actor_containers(&db.inventories, parsed.actor_containers, req.free_world_pos, radius);
        let defs = db.defs.clone();
        let mut p = db
            .building
            .place(&req, &mut db.inventories, &actors, &defs)
            .map_err(|e| e.to_string())?;
        if open_flag {
            if let Some(inst) = db.building.pieces.get_mut(&p.id) {
                inst.is_open = true;
                p.is_open = true;
            }
        }
        p
    };
    sync_piece_entity(session, &piece);
    session.unified_bridge_mut().scene.propagate_transforms();
    let _ = session.sync_scene_pub();
    Ok(json!({
        "ok": true,
        "piece": piece,
        "total_pieces": session.data_building().building.pieces.len(),
    }))
}

pub fn build_upgrade_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildUpgradeArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_upgrade args: {e}"))?;
    let piece = {
        let db = session.data_building_mut();
        db.active = true;
        let origin = db.building.pieces.get(&parsed.piece_id).map(|p| p.world_pos);
        let radius = db.defs.tunable_f32("crafting.storage_radius_m", 18.0);
        let actors = default_actor_containers(&db.inventories, parsed.actor_containers, origin, radius);
        let defs = db.defs.clone();
        db.building
            .upgrade(
                parsed.piece_id,
                &parsed.target_piece_def_id,
                parsed.actor_level,
                &mut db.inventories,
                &actors,
                &defs,
            )
            .map_err(|e| e.to_string())?
    };
    sync_piece_entity(session, &piece);
    session.unified_bridge_mut().scene.propagate_transforms();
    let _ = session.sync_scene_pub();
    Ok(json!({
        "ok": true,
        "piece": piece,
    }))
}

pub fn build_damage_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildDamageArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_damage args: {e}"))?;
    let sky_hazards = parsed.active_sky_hazards.unwrap_or_default();
    let intensities = parsed.hazard_intensities.unwrap_or_default();
    if !sky_hazards.is_empty() || !intensities.is_empty() {
        let report = {
            let db = session.data_building_mut();
            db.active = true;
            let defs = db.defs.clone();
            db.building
                .apply_hazard_damage(
                    parsed.dt_s.unwrap_or(1.0),
                    &sky_hazards,
                    &intensities,
                    &mut db.inventories,
                    &defs,
                )
                .map_err(|e| e.to_string())?
        };
        for &pid in &report.destroyed_ids {
            despawn_piece_entity(session, pid);
        }
        spawn_physics_debris(session, &report.debris);
        if !report.destroyed_ids.is_empty() {
            session.unified_bridge_mut().scene.propagate_transforms();
            let _ = session.sync_scene_pub();
        }
        return Ok(json!({
            "ok": true,
            "mode": "hazard",
            "report": report,
            "total_pieces": session.data_building().building.pieces.len(),
        }));
    }

    let pid = parsed
        .piece_id
        .ok_or("build_damage requires 'piece_id' or hazard fields ('active_sky_hazards' / 'hazard_intensities')")?;
    let dmg = parsed.damage.unwrap_or(50.0);
    let outcome = {
        let db = session.data_building_mut();
        db.active = true;
        let defs = db.defs.clone();
        db.building
            .damage(pid, dmg, &mut db.inventories, &defs)
            .map_err(|e| e.to_string())?
    };
    if outcome.destroyed {
        despawn_piece_entity(session, pid);
        spawn_physics_debris(session, &outcome.debris);
        session.unified_bridge_mut().scene.propagate_transforms();
        let _ = session.sync_scene_pub();
    }
    Ok(json!({
        "ok": true,
        "mode": "direct",
        "outcome": outcome,
        "total_pieces": session.data_building().building.pieces.len(),
    }))
}

pub fn build_repair_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildRepairArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_repair args: {e}"))?;
    let (new_hp, cost) = {
        let db = session.data_building_mut();
        db.active = true;
        let origin = db.building.pieces.get(&parsed.piece_id).map(|p| p.world_pos);
        let radius = db.defs.tunable_f32("crafting.storage_radius_m", 18.0);
        let actors = default_actor_containers(&db.inventories, parsed.actor_containers, origin, radius);
        let defs = db.defs.clone();
        db.building
            .repair(
                parsed.piece_id,
                parsed.hp_to_restore,
                &mut db.inventories,
                &actors,
                &defs,
            )
            .map_err(|e| e.to_string())?
    };
    Ok(json!({
        "ok": true,
        "piece_id": parsed.piece_id,
        "hp": new_hp,
        "repair_cost": cost,
    }))
}

pub fn build_remove_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildRemoveArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_remove args: {e}"))?;
    let (refunded, pile_id, newly_creaking) = {
        let db = session.data_building_mut();
        db.active = true;
        let defs = db.defs.clone();
        db.building
            .remove(
                parsed.piece_id,
                parsed.refund_container.as_deref(),
                &mut db.inventories,
                &defs,
            )
            .map_err(|e| e.to_string())?
    };
    despawn_piece_entity(session, parsed.piece_id);
    session.unified_bridge_mut().scene.propagate_transforms();
    let _ = session.sync_scene_pub();
    Ok(json!({
        "ok": true,
        "removed_piece_id": parsed.piece_id,
        "refunded": refunded,
        "overflow_pile_id": pile_id,
        "newly_creaking_ids": newly_creaking,
        "total_pieces": session.data_building().building.pieces.len(),
    }))
}

pub fn build_inspect_stability_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildInspectStabilityArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("build_inspect_stability args: {e}"))?;
    let db = session.data_building();
    let shelter = parsed
        .shelter_pos
        .map(|pos| db.building.shelter_closure_at(pos, &db.defs));
    if let Some(pid) = parsed.piece_id {
        let piece = db
            .building
            .pieces
            .get(&pid)
            .ok_or_else(|| format!("unknown piece_id {pid}"))?;
        Ok(json!({
            "ok": true,
            "piece": piece,
            "shelter": shelter,
        }))
    } else {
        let pieces: Vec<Value> = db
            .building
            .pieces
            .values()
            .map(|p| {
                json!({
                    "id": p.id,
                    "piece_def_id": p.piece_def_id,
                    "hp": p.hp,
                    "max_hp": p.max_hp,
                    "state": p.state,
                    "stability": p.stability,
                })
            })
            .collect();
        Ok(json!({
            "ok": true,
            "piece_count": pieces.len(),
            "station_count": db.building.stations.len(),
            "pieces": pieces,
            "stations": db.building.stations.values().collect::<Vec<_>>(),
            "shelter": shelter,
        }))
    }
}

pub fn build_place_station_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildPlaceStationArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("build_place_station args: {e}"))?;
    let st = {
        let db = session.data_building_mut();
        db.active = true;
        let radius = db.defs.tunable_f32("crafting.storage_radius_m", 18.0);
        let actors = default_actor_containers(&db.inventories, parsed.actor_containers, Some(parsed.position), radius);
        let defs = db.defs.clone();
        db.building
            .place_station(
                &parsed.station_def_id,
                parsed.position,
                parsed.yaw_deg.unwrap_or(0.0),
                parsed.consume_item.unwrap_or(true),
                &mut db.inventories,
                &actors,
                &defs,
            )
            .map_err(|e| e.to_string())?
    };
    sync_station_entity(session, &st);
    session.unified_bridge_mut().scene.propagate_transforms();
    let _ = session.sync_scene_pub();
    Ok(json!({
        "ok": true,
        "station": st,
        "station_count": session.data_building().building.stations.len(),
    }))
}

pub(crate) fn tick_building_world(
    session: &mut NativeAgentSession,
    dt_s: f32,
) -> Result<(BuildingTickReport, usize), String> {
    let db = session.data_building_mut();
    let report = db
        .building
        .tick(dt_s, &mut db.inventories, &db.defs)
        .map_err(|e| e.to_string())?;
    for &pid in &report.collapsed_ids {
        despawn_piece_entity(session, pid);
    }
    spawn_physics_debris(session, &report.debris);
    Ok((report, tick_debris_bodies(session, dt_s)))
}

pub fn build_step_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    let parsed: BuildStepArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("build_step args: {e}"))?;
    let sky_hazards = parsed.active_sky_hazards.unwrap_or_default();
    let intensities = parsed.hazard_intensities.unwrap_or_default();
    let hazard_report = if !sky_hazards.is_empty() || !intensities.is_empty() {
        let rep = {
            let db = session.data_building_mut();
            db.active = true;
            let defs = db.defs.clone();
            db.building
                .apply_hazard_damage(
                    parsed.dt_s,
                    &sky_hazards,
                    &intensities,
                    &mut db.inventories,
                    &defs,
                )
                .map_err(|e| e.to_string())?
        };
        for &pid in &rep.destroyed_ids {
            despawn_piece_entity(session, pid);
        }
        spawn_physics_debris(session, &rep.debris);
        Some(rep)
    } else {
        None
    };

    session.data_building_mut().active = true;
    let (tick_report, cleaned_debris) = tick_building_world(session, parsed.dt_s)?;
    if !tick_report.collapsed_ids.is_empty()
        || hazard_report
            .as_ref()
            .is_some_and(|w| !w.destroyed_ids.is_empty())
    {
        session.unified_bridge_mut().scene.propagate_transforms();
        let _ = session.sync_scene_pub();
    }
    Ok(json!({
        "ok": true,
        "tick": tick_report,
        "hazard": hazard_report,
        "debris_cleaned": cleaned_debris,
        "total_pieces": session.data_building().building.pieces.len(),
    }))
}

#[cfg(test)]
mod tests {
    use crate::app::{AppConfig, NativeAgentSession};
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn host_data_inventory_building_save_reload_roundtrip() {
        let mut s1 = NativeAgentSession::open_boxed(AppConfig::default()).expect("open s1");
        let list = s1.call("defs_list", json!({ "kind": "building_tier" })).unwrap();
        assert_eq!(list["count"], 4);

        // Live edit a tunable & explain it
        let set_res = s1
            .call(
                "defs_set_field",
                json!({ "kind": "tunable", "id": "building.creak_warning_s", "field": "value", "value": 6.5 }),
            )
            .unwrap();
        assert_eq!(set_res["explain"]["source"], "live_override");
        assert_eq!(set_res["explain"]["current_value"], 6.5);

        // Create player inventory & grant materials
        s1.call(
            "inventory_create",
            json!({ "container_id": "p1", "owner_kind": "player", "slot_capacity": 16, "max_weight_kg": 50.0 }),
        )
        .unwrap();
        s1.call(
            "inventory_grant",
            json!({ "container_id": "p1", "items": [
                { "item_id": "plank", "count": 40 },
                { "item_id": "stone_block", "count": 10 }
            ]}),
        )
        .unwrap();

        // Preview & place foundation + wall + roof
        let prev = s1
            .call(
                "build_preview",
                json!({ "piece_def_id": "foundation_t1", "cell": [0, 0, 0] }),
            )
            .unwrap();
        assert_eq!(prev["preview"]["valid"], true);

        let no_payer = s1
            .call("build_place", json!({ "piece_def_id": "foundation_t1", "cell": [0, 0, 0] }))
            .unwrap_err();
        assert!(no_payer.contains("requires actor_containers or free_world_pos"));

        let fnd = s1
            .call(
                "build_place",
                json!({ "piece_def_id": "foundation_t1", "cell": [0, 0, 0], "actor_containers": ["p1"] }),
            )
            .unwrap();
        let fnd_id = fnd["piece"]["id"].as_u64().unwrap();

        let wall = s1
            .call(
                "build_place",
                json!({ "piece_def_id": "full_wall_t1", "cell": [0, 1, 0], "edge_side": "north", "actor_containers": ["p1"] }),
            )
            .unwrap();
        let wall_id = wall["piece"]["id"].as_u64().unwrap();

        // Corrosive sky hazard damage & repair
        s1.call(
            "build_damage",
            json!({ "active_sky_hazards": ["corrosive"], "dt_s": 10.0 }),
        )
        .unwrap();
        let rep = s1.call("build_repair", json!({ "piece_id": wall_id })).unwrap();
        assert!((rep["hp"].as_f64().unwrap() - 120.0).abs() < 1e-4);

        // Save slot + record world hash
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let save_dir = std::env::temp_dir().join(format!("aether_db_save_{nanos}"));
        let save_dir_s = save_dir.display().to_string();
        let h1 = s1.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        s1.call(
            "native_save_slot",
            json!({ "action": "save", "save_dir": save_dir_s, "slot_id": "test_cabin" }),
        )
        .unwrap();

        // Fresh session loads the save -> world_hash must match!
        let mut s2 = NativeAgentSession::open_boxed(AppConfig::default()).expect("open s2");
        let reply = s2.call(
            "native_save_slot",
            json!({ "action": "load", "save_dir": save_dir_s, "slot_id": "test_cabin" }),
        )
        .unwrap();
        assert_eq!(reply["custom_data"], json!({}));
        let h2 = s2.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(h1, h2, "world hash must match across fresh session reload");

        // Destroy foundation -> wall creaks -> step 6.6s -> collapses into debris, then debris cleans up after 8s!
        s2.call("build_damage", json!({ "piece_id": fnd_id, "damage": 500.0 }))
            .unwrap();
        let step1 = s2.call("build_step", json!({ "dt_s": 5.0 })).unwrap();
        assert_eq!(step1["tick"]["collapsed_ids"].as_array().unwrap().len(), 0); // creak_warning_s was live-tuned to 6.5!
        let step2 = s2.call("build_step", json!({ "dt_s": 2.0 })).unwrap();
        assert_eq!(step2["tick"]["collapsed_ids"].as_array().unwrap().len(), 1);
        let step3 = s2.call("build_step", json!({ "dt_s": 9.0 })).unwrap();
        assert!(step3["debris_cleaned"].as_u64().unwrap() >= 1);

        let _ = std::fs::remove_dir_all(&save_dir);
    }

    #[test]
    fn host_defs_hot_reload_accepts_valid_and_rejects_broken_file() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let pack_dir = std::env::temp_dir().join(format!("aether_hr_pack_{nanos}"));
        std::fs::create_dir_all(&pack_dir).unwrap();
        let base_json = r#"{
            "schema_version": 1,
            "items": [{
                "id": "plank",
                "display_name": "Plank",
                "category": "resource",
                "tier": 1,
                "weight_kg": 1.5,
                "max_stack": 30,
                "raw_material": true,
                "balance_tag": "N"
            }],
            "tunables": [{
                "id": "building.cell_size_m",
                "value": 2.5,
                "min": 1.0,
                "max": 10.0,
                "unit": "m",
                "description": "Cell size",
                "balance_tag": "N",
                "live_editable": true
            }]
        }"#;
        std::fs::write(pack_dir.join("base.json"), base_json).unwrap();
        let pack_s = pack_dir.display().to_string();

        let mut s = NativeAgentSession::open_boxed(AppConfig::default()).expect("open");
        let loaded = s.call("defs_load", json!({ "path": pack_s })).unwrap();
        assert_eq!(loaded["ok"], true);
        let valid = s.call("defs_validate", json!({})).unwrap();
        assert_eq!(valid["valid"], true);

        // Apply live override on plank.weight_kg -> must survive disk hot reload!
        s.call(
            "defs_set_field",
            json!({ "kind": "item", "id": "plank", "field": "weight_kg", "value": 2.25 }),
        )
        .unwrap();

        // Valid edit -> disk watcher + build_step tick picks up the change automatically!
        std::fs::write(pack_dir.join("base.json"), base_json.replace("2.5", "2.75")).unwrap();
        let mut saw_reload = false;
        for _ in 0..25 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            let _ = s.call("build_step", json!({ "dt_s": 0.05 })).unwrap();
            let got = s
                .call("defs_get", json!({ "kind": "tunable", "id": "building.cell_size_m" }))
                .unwrap();
            if (got["record"]["value"].as_f64().unwrap_or(0.0) - 2.75).abs() < 1e-4 {
                saw_reload = true;
                break;
            }
        }
        assert!(saw_reload, "disk edit must trigger hot reload via watcher on tick");
        let plank_after = s
            .call("defs_get", json!({ "kind": "item", "id": "plank" }))
            .unwrap();
        assert!(
            (plank_after["record"]["weight_kg"].as_f64().unwrap() - 2.25).abs() < 1e-4,
            "live override must survive hot reload"
        );

        // Broken file -> reload rejected and previous live value stays intact!
        std::fs::write(
            pack_dir.join("broken.json"),
            r#"{ "schema_version": 1, "recipes": [{ "id": "bad_rec", "display_name": "Bad", "output_item_id": "no_such_item", "output_count": 1, "inputs": [], "stations": [] }] }"#,
        )
        .unwrap();
        let bad = s.call("defs_reload", json!({})).unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["kept_previous_values"], true);
        let errs = bad["errors"].as_array().unwrap();
        assert!(errs.iter().any(|e| e["file"] == "broken.json" && e["record_id"] == "bad_rec" && e["field"] == "output_item_id"));
        let still = s.call("defs_get", json!({ "kind": "tunable", "id": "building.cell_size_m" })).unwrap();
        assert_eq!(still["record"]["value"], 2.75);

        let _ = std::fs::remove_dir_all(&pack_dir);
    }

    #[test]
    fn survival_build_uses_single_world_and_supports_all_four_tiers() {
        let mut s = NativeAgentSession::open_boxed(AppConfig::default()).expect("open");
        let tiers = [
            ("thatch", 0i32, "foundation_t1"),
            ("wood", 1i32, "foundation_t2"),
            ("stone", 2i32, "foundation_t3"),
            ("metal", 3i32, "foundation_t4"),
        ];
        for (tier_name, x, expected_def) in tiers {
            let res = s
                .call(
                    "native_survival_build",
                    json!({ "action": "place", "kind": "foundation", "tier": tier_name, "cell": [x, 0, 0] }),
                )
                .unwrap_or_else(|e| panic!("native_survival_build tier '{tier_name}' failed: {e}"));
            assert_eq!(res["ok"], true);
            let pid = res["piece_id"].as_u64().unwrap();
            let insp = s
                .call("build_inspect_stability", json!({ "piece_id": pid }))
                .expect("build_inspect_stability must see native_survival_build pieces");
            assert_eq!(insp["piece"]["piece_def_id"], expected_def);
        }
        assert_eq!(s.data_building().building.pieces.len(), 4);
        assert_eq!(s.data_building().piece_entities.len(), 4);
    }

    #[test]
    fn native_save_aether_and_load_aether_roundtrip_data_building() {
        let mut s1 = NativeAgentSession::open_boxed(AppConfig::default()).expect("open s1");
        s1.call(
            "inventory_create",
            json!({ "container_id": "p1", "owner_kind": "player", "slot_capacity": 32 }),
        )
        .unwrap();
        s1.call(
            "inventory_grant",
            json!({ "container_id": "p1", "items": [{ "item_id": "plank", "count": 40 }] }),
        )
        .unwrap();
        s1.call(
            "build_place",
            json!({ "piece_def_id": "foundation_t1", "cell": [0, 0, 0], "actor_containers": ["p1"] }),
        )
        .unwrap();
        s1.call(
            "build_place",
            json!({ "piece_def_id": "doorway_t1", "cell": [0, 1, 0], "edge_side": "south", "actor_containers": ["p1"] }),
        )
        .unwrap();
        s1.call(
            "defs_set_field",
            json!({ "kind": "tunable", "id": "building.creak_warning_s", "field": "value", "value": 6.25 }),
        )
        .unwrap();

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let aether_path = std::env::temp_dir().join(format!("aether_db_scene_{nanos}.aether"));
        let aether_s = aether_path.display().to_string();
        let h1 = s1.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();

        let save_res = s1
            .call("native_save_aether", json!({ "path": aether_s }))
            .unwrap();
        assert_eq!(save_res["data_building_saved"], true);

        let mut s2 = NativeAgentSession::open_boxed(AppConfig::default()).expect("open s2");
        let load_res = s2
            .call("native_load_aether", json!({ "path": aether_s }))
            .unwrap();
        assert_eq!(load_res["data_building_loaded"], true);
        let h2 = s2.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(h1, h2, "world_hash must match across native_save_aether/native_load_aether");
        assert_eq!(s2.data_building().building.pieces.len(), 2);

        let _ = std::fs::remove_file(&aether_path);
        let _ = std::fs::remove_file(format!("{aether_s}.data_building.json"));
    }

    #[test]
    fn import_save_is_atomic_and_rejects_pack_id_mismatch() {
        let mut s = NativeAgentSession::open_boxed(AppConfig::default()).expect("open");
        s.call(
            "inventory_create",
            json!({ "container_id": "p1", "owner_kind": "player", "slot_capacity": 16 }),
        )
        .unwrap();
        s.call(
            "inventory_grant",
            json!({ "container_id": "p1", "items": [{ "item_id": "plank", "count": 12 }] }),
        )
        .unwrap();
        let before_hash = s.data_building().deterministic_hash();

        // Wrong pack_id must be refused without mutating state
        let bad_pack = json!({
            "version": 2,
            "pack_id": "other_game_pack",
            "live_overrides": { "tunable:building.creak_warning_s:value": 9.0 },
            "inventories": s.data_building().inventories.to_save_json(),
            "building": s.data_building().building.to_save_json(),
        });
        assert!(s.data_building_mut().import_save_value(&bad_pack).is_err());
        assert_eq!(s.data_building().deterministic_hash(), before_hash);

        // Valid live_overrides paired with corrupted building section must roll back atomically!
        let bad_bld = json!({
            "version": 2,
            "pack_id": "sample_neutral_pack",
            "live_overrides": { "tunable:building.creak_warning_s:value": 9.0 },
            "inventories": s.data_building().inventories.to_save_json(),
            "building": { "not_a_valid_building": true },
        });
        assert!(s.data_building_mut().import_save_value(&bad_bld).is_err());
        assert_eq!(s.data_building().deterministic_hash(), before_hash);
    }
}
