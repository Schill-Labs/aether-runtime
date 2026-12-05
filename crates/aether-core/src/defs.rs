//! Typed, data-driven game content definitions with schema generation, cross-reference validation,
//! provenance (`explain`), live single-field editing, and atomic hot reload.
//!
//! Engine code and tests stay strictly genre-neutral; a game is a content pack of JSON files
//! loaded at runtime via [`DefRegistry::load_from_dir`].

use schemars::r#gen::{SchemaGenerator, SchemaSettings};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEF_SCHEMA_VERSION: u32 = 1;

fn default_schema_version() -> u32 {
    DEF_SCHEMA_VERSION
}

fn default_one_u32() -> u32 {
    1
}

fn default_footprint() -> [u8; 2] {
    [1, 1]
}

fn default_box_extents() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_color_rgba() -> [f32; 4] {
    [0.65, 0.65, 0.65, 1.0]
}

fn default_dismantle_ratio() -> f32 {
    0.6
}

fn default_true() -> bool {
    true
}

fn default_craft_radius() -> f32 {
    18.0
}

fn default_max_slope_deg() -> f32 {
    22.0
}

/// Definition record category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DefKind {
    Item,
    Recipe,
    BuildingTier,
    BuildingPiece,
    Station,
    LootTable,
    Skill,
    Tunable,
}

impl DefKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Recipe => "recipe",
            Self::BuildingTier => "building_tier",
            Self::BuildingPiece => "building_piece",
            Self::Station => "station",
            Self::LootTable => "loot_table",
            Self::Skill => "skill",
            Self::Tunable => "tunable",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "item" | "items" => Some(Self::Item),
            "recipe" | "recipes" => Some(Self::Recipe),
            "building_tier" | "building_tiers" | "tier" | "tiers" => Some(Self::BuildingTier),
            "building_piece" | "building_pieces" | "piece" | "pieces" => Some(Self::BuildingPiece),
            "station" | "stations" => Some(Self::Station),
            "loot_table" | "loot_tables" | "loot" => Some(Self::LootTable),
            "skill" | "skills" => Some(Self::Skill),
            "tunable" | "tunables" => Some(Self::Tunable),
            _ => None,
        }
    }
}

impl fmt::Display for DefKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Stable reference to a quantity of an item by string id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemStackSpec {
    pub item_id: String,
    #[serde(default = "default_one_u32")]
    pub count: u32,
}

impl ItemStackSpec {
    pub fn new(item_id: impl Into<String>, count: u32) -> Self {
        Self {
            item_id: item_id.into(),
            count,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemCategory {
    Resource,
    Refined,
    Weapon,
    Ammo,
    Attachment,
    Armor,
    Gear,
    Tool,
    Throwable,
    Medical,
    Food,
    Placeable,
    Vehicle,
    Quest,
    Currency,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemDefinition {
    pub id: String,
    pub display_name: String,
    pub category: ItemCategory,
    #[serde(default)]
    pub tier: u8,
    #[serde(default)]
    pub weight_kg: f32,
    #[serde(default = "default_one_u32")]
    pub max_stack: u32,
    #[serde(default)]
    pub spoil_rate_per_s: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub durability_max: Option<u32>,
    #[serde(default)]
    pub barter_value: u32,
    #[serde(default)]
    pub raw_material: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equip_slot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub stats: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
    #[serde(default)]
    pub tunable_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipeDefinition {
    pub id: String,
    pub display_name: String,
    pub output_item_id: String,
    #[serde(default = "default_one_u32")]
    pub output_count: u32,
    #[serde(default)]
    pub inputs: Vec<ItemStackSpec>,
    #[serde(default)]
    pub stations: Vec<String>,
    #[serde(default)]
    pub craft_time_s: f32,
    #[serde(default)]
    pub power_w_while_running: f32,
    #[serde(default)]
    pub unlock_level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blueprint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_standing_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_standing_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_skill: Option<String>,
    #[serde(default)]
    pub xp_first_craft: u32,
    #[serde(default = "default_dismantle_ratio")]
    pub dismantle_return_ratio: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
    #[serde(default)]
    pub tunable_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildingTierDefinition {
    pub id: String,
    pub tier_index: u8,
    pub display_name: String,
    pub wall_max_hp: f32,
    /// Map of sky-exposed hazard ID -> HP damage per second (e.g. `{"corrosive": 2.5}`).
    #[serde(default)]
    pub sky_hazard_hp_per_s: BTreeMap<String, f32>,
    /// Map of intensity-based hazard ID -> resistance threshold (e.g. `{"wind": 43.0}`).
    #[serde(default)]
    pub intensity_hazard_thresholds: BTreeMap<String, f32>,
    #[serde(default)]
    pub insulation: f32,
    #[serde(default)]
    pub sound_attenuation_db: f32,
    /// Genre-neutral tier capability/material tags (e.g. `"flammable"`, `"blast_resistant"`).
    #[serde(default)]
    pub tags: Vec<String>,
    pub cantilever_cells: u8,
    pub max_storeys: u8,
    #[serde(default)]
    pub wall_cost: Vec<ItemStackSpec>,
    #[serde(default)]
    pub build_time_s: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_station_id: Option<String>,
    #[serde(default)]
    pub unlock_level: u32,
    #[serde(default = "default_color_rgba")]
    pub color_rgba: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
    #[serde(default)]
    pub tunable_fields: Vec<String>,
}

/// Socket class for a building piece in the lattice builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LatticeSocketKind {
    Foundation,
    Edge,
    Face,
    Corner,
    Opening,
    OpeningFace,
    Free,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildingPieceDefinition {
    pub id: String,
    pub display_name: String,
    pub piece_family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_to_id: Option<String>,
    pub socket: LatticeSocketKind,
    #[serde(default = "default_footprint")]
    pub footprint_cells: [u8; 2],
    #[serde(default = "default_box_extents")]
    pub box_extents_m: [f32; 3],
    #[serde(default)]
    pub cost_multiple: f32,
    #[serde(default)]
    pub extra_inputs: Vec<ItemStackSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hp_override: Option<f32>,
    #[serde(default)]
    pub is_foundation: bool,
    #[serde(default)]
    pub is_structural_vertical: bool,
    #[serde(default)]
    pub is_horizontal_span: bool,
    #[serde(default)]
    pub stilt_reach_m: f32,
    #[serde(default = "default_max_slope_deg")]
    pub max_slope_deg: f32,
    /// Genre-neutral piece behavior/visual tags (e.g. `"sloped_roof"`, `"sheds_precipitation"`, `"vent"`).
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub is_openable: bool,
    #[serde(default)]
    pub seals_shelter: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attaches_to_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<String>,
    #[serde(default)]
    pub unlock_level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
    #[serde(default)]
    pub tunable_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StationDefinition {
    pub id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default)]
    pub needs_shelter: bool,
    #[serde(default)]
    pub outdoors_allowed: bool,
    #[serde(default)]
    pub requires_vent: bool,
    #[serde(default)]
    pub requires_open_sky: bool,
    #[serde(default)]
    pub min_floor_tier: u8,
    #[serde(default = "default_footprint")]
    pub footprint_cells: [u8; 2],
    #[serde(default = "default_box_extents")]
    pub box_extents_m: [f32; 3],
    #[serde(default)]
    pub power_w: f32,
    #[serde(default)]
    pub power_only_while_crafting: bool,
    #[serde(default)]
    pub heat_boost_c: f32,
    #[serde(default)]
    pub heat_radius_m: f32,
    #[serde(default)]
    pub queue_slots: u8,
    #[serde(default)]
    pub storage_slots: u16,
    #[serde(default = "default_craft_radius")]
    pub craft_from_storage_radius_m: f32,
    #[serde(default)]
    pub repair_radius_m: f32,
    #[serde(default)]
    pub repair_hp_per_s: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrades_from: Option<String>,
    #[serde(default = "default_color_rgba")]
    pub color_rgba: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
    #[serde(default)]
    pub tunable_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LootEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_table_id: Option<String>,
    #[serde(default = "default_weight")]
    pub weight: f32,
    #[serde(default = "default_one_u32")]
    pub min_count: u32,
    #[serde(default = "default_one_u32")]
    pub max_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance: Option<f32>,
}

fn default_weight() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LootTableDefinition {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub guaranteed_min: u32,
    #[serde(default)]
    pub guaranteed_max: u32,
    #[serde(default)]
    pub entries: Vec<LootEntry>,
    #[serde(default)]
    pub respawn_days: f32,
    #[serde(default)]
    pub no_respawn_near_base_m: f32,
    #[serde(default)]
    pub no_respawn_near_player_m: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModifierOp {
    Add,
    Multiply,
    Set,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillEffect {
    pub stat_key: String,
    pub op: ModifierOp,
    pub values_per_rank: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillDefinition {
    pub id: String,
    pub display_name: String,
    pub tree: String,
    #[serde(default = "default_one_u8")]
    pub tier: u8,
    #[serde(default = "default_one_u8")]
    pub max_ranks: u8,
    #[serde(default = "default_one_u8")]
    pub cost_per_rank: u8,
    #[serde(default = "default_one_u32")]
    pub required_level: u32,
    #[serde(default)]
    pub points_in_tree_required: u8,
    #[serde(default)]
    pub squad_wide: bool,
    #[serde(default)]
    pub effects: Vec<SkillEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_tag: Option<String>,
}

fn default_one_u8() -> u8 {
    1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TunableValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
}

impl TunableValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TunableDefinition {
    pub id: String,
    pub value: TunableValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub balance_tag: String,
    #[serde(default = "default_true")]
    pub live_editable: bool,
}

/// Top-level JSON file envelope loaded from a content-pack directory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DefFile {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub items: Vec<ItemDefinition>,
    #[serde(default)]
    pub recipes: Vec<RecipeDefinition>,
    #[serde(default)]
    pub building_tiers: Vec<BuildingTierDefinition>,
    #[serde(default)]
    pub building_pieces: Vec<BuildingPieceDefinition>,
    #[serde(default)]
    pub stations: Vec<StationDefinition>,
    #[serde(default)]
    pub loot_tables: Vec<LootTableDefinition>,
    #[serde(default)]
    pub skills: Vec<SkillDefinition>,
    #[serde(default)]
    pub tunables: Vec<TunableDefinition>,
}

/// Structured validation error naming the exact file, record, and field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefValidationError {
    pub file: String,
    pub record_kind: String,
    pub record_id: String,
    pub field: String,
    pub message: String,
}

impl fmt::Display for DefValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} [{}:{}] field '{}': {}",
            self.file, self.record_kind, self.record_id, self.field, self.message
        )
    }
}

impl std::error::Error for DefValidationError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefCounts {
    pub items: usize,
    pub recipes: usize,
    pub building_tiers: usize,
    pub building_pieces: usize,
    pub stations: usize,
    pub loot_tables: usize,
    pub skills: usize,
    pub tunables: usize,
    pub files: usize,
}

impl DefCounts {
    pub fn total_records(&self) -> usize {
        self.items
            + self.recipes
            + self.building_tiers
            + self.building_pieces
            + self.stations
            + self.loot_tables
            + self.skills
            + self.tunables
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefSummary {
    pub kind: DefKind,
    pub id: String,
    pub display_name: String,
    pub file: String,
    pub balance_tag: Option<String>,
    pub has_live_override: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefReloadOutcome {
    pub reload_epoch: u64,
    pub counts: DefCounts,
    pub hash: String,
    pub base_hash: String,
    #[serde(default)]
    pub dropped_overrides: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordSource {
    pub file: String,
    pub original_json: Value,
    pub overrides: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExplainRecord {
    pub kind: DefKind,
    pub id: String,
    pub file: String,
    pub field: Option<String>,
    pub current_value: Value,
    pub original_value: Value,
    pub source: String,
    pub balance_tag: Option<String>,
    pub live_editable: bool,
    pub overridden_fields: Vec<String>,
}

/// Authoritative in-memory registry of all loaded definitions with provenance and live overrides.
#[derive(Clone, Debug, Default)]
pub struct DefRegistry {
    pub items: BTreeMap<String, ItemDefinition>,
    pub recipes: BTreeMap<String, RecipeDefinition>,
    pub building_tiers: BTreeMap<String, BuildingTierDefinition>,
    pub building_pieces: BTreeMap<String, BuildingPieceDefinition>,
    pub stations: BTreeMap<String, StationDefinition>,
    pub loot_tables: BTreeMap<String, LootTableDefinition>,
    pub skills: BTreeMap<String, SkillDefinition>,
    pub tunables: BTreeMap<String, TunableDefinition>,
    pub sources: BTreeMap<(DefKind, String), RecordSource>,
    pub pack_id: String,
    pub base_hash: String,
    pub pack_root: Option<PathBuf>,
    pub loaded_files: Vec<String>,
    pub reload_epoch: u64,
}

pub fn is_valid_def_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-' || b == b'.')
}

fn collect_json_files(root: &Path, current: &Path, out: &mut Vec<PathBuf>) -> Result<(), DefValidationError> {
    let entries = fs::read_dir(current).map_err(|e| DefValidationError {
        file: current.display().to_string(),
        record_kind: "pack".to_string(),
        record_id: "<dir>".to_string(),
        field: "path".to_string(),
        message: format!("failed to read directory: {e}"),
    })?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_json_files(root, &path, out)?;
        } else if path.is_file() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if name.ends_with(".json") && !name.ends_with(".schema.json") {
                out.push(path);
            }
        }
    }
    let _ = root;
    Ok(())
}

fn relative_file_label(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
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

impl DefRegistry {
    /// Load and validate all `.json` definition files from a directory tree.
    pub fn load_from_dir(dir: &Path) -> Result<Self, Vec<DefValidationError>> {
        if !dir.exists() || !dir.is_dir() {
            return Err(vec![DefValidationError {
                file: "<pack_root>".to_string(),
                record_kind: "pack".to_string(),
                record_id: "<dir>".to_string(),
                field: "path".to_string(),
                message: "definition directory does not exist or is not a directory".to_string(),
            }]);
        }
        let mut files = Vec::new();
        if let Err(e) = collect_json_files(dir, dir, &mut files) {
            return Err(vec![e]);
        }
        files.sort();

        let pack_id = dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("pack")
            .to_string();

        let mut reg = Self {
            pack_id,
            pack_root: Some(dir.to_path_buf()),
            reload_epoch: 1,
            ..Default::default()
        };
        let mut errors = Vec::new();

        for path in files {
            let rel = relative_file_label(dir, &path);
            reg.loaded_files.push(rel.clone());
            let text = match fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    errors.push(DefValidationError {
                        file: rel,
                        record_kind: "file".to_string(),
                        record_id: "<read>".to_string(),
                        field: "<io>".to_string(),
                        message: format!("failed to read file: {e}"),
                    });
                    continue;
                }
            };
            let parsed: DefFile = match serde_json::from_str(&text) {
                Ok(f) => f,
                Err(e) => {
                    errors.push(DefValidationError {
                        file: rel,
                        record_kind: "file".to_string(),
                        record_id: "<parse>".to_string(),
                        field: format!("line:{},col:{}", e.line(), e.column()),
                        message: format!("JSON parse/schema error: {e}"),
                    });
                    continue;
                }
            };
            if parsed.schema_version != DEF_SCHEMA_VERSION {
                errors.push(DefValidationError {
                    file: rel.clone(),
                    record_kind: "file".to_string(),
                    record_id: "<header>".to_string(),
                    field: "schema_version".to_string(),
                    message: format!(
                        "unsupported schema_version {} (expected {})",
                        parsed.schema_version, DEF_SCHEMA_VERSION
                    ),
                });
            }
            reg.insert_file_records(&rel, parsed, &mut errors);
        }

        errors.extend(reg.validate());
        if errors.is_empty() {
            reg.base_hash = reg.deterministic_hash();
            Ok(reg)
        } else {
            Err(errors)
        }
    }

    /// Validate a directory without modifying any live registry.
    pub fn validate_dir(dir: &Path) -> Result<DefCounts, Vec<DefValidationError>> {
        Self::load_from_dir(dir).map(|r| r.counts())
    }

    /// Atomically hot-reload definitions from `dir`, preserving live overrides whose targets still exist
    /// and remain valid. If validation fails, `self` is unchanged.
    pub fn reload_from_dir(&mut self, dir: &Path) -> Result<DefReloadOutcome, Vec<DefValidationError>> {
        let saved_overrides = self.export_live_overrides();
        let mut fresh = Self::load_from_dir(dir)?;
        fresh.reload_epoch = self.reload_epoch.saturating_add(1);
        let mut dropped_overrides = Vec::new();
        for (key, val) in &saved_overrides {
            let mut parts = key.splitn(3, ':');
            let applied = (|| -> Option<bool> {
                let kind_s = parts.next()?;
                let id = parts.next()?;
                let field = parts.next()?;
                let kind = DefKind::parse(kind_s)?;
                Some(fresh.set_field(kind, id, field, val.clone()).is_ok())
            })()
            .unwrap_or(false);
            if !applied {
                dropped_overrides.push(key.clone());
            }
        }
        let outcome = DefReloadOutcome {
            reload_epoch: fresh.reload_epoch,
            counts: fresh.counts(),
            hash: fresh.deterministic_hash(),
            base_hash: fresh.base_hash.clone(),
            dropped_overrides,
        };
        *self = fresh;
        Ok(outcome)
    }

    fn insert_file_records(&mut self, rel: &str, file: DefFile, errors: &mut Vec<DefValidationError>) {
        macro_rules! insert_kind {
            ($vec:expr, $map:expr, $kind:expr) => {
                for rec in $vec {
                    let id = rec.id.clone();
                    if !is_valid_def_id(&id) {
                        errors.push(DefValidationError {
                            file: rel.to_string(),
                            record_kind: $kind.as_str().to_string(),
                            record_id: id.clone(),
                            field: "id".to_string(),
                            message: "invalid id: must match ^[a-z0-9][a-z0-9_.-]{0,63}$".to_string(),
                        });
                    }
                    if let Some(prev) = self.sources.get(&($kind, id.clone())) {
                        errors.push(DefValidationError {
                            file: rel.to_string(),
                            record_kind: $kind.as_str().to_string(),
                            record_id: id.clone(),
                            field: "id".to_string(),
                            message: format!("duplicate id (already defined in '{}')", prev.file),
                        });
                        continue;
                    }
                    let original_json = serde_json::to_value(&rec).unwrap_or(Value::Null);
                    self.sources.insert(
                        ($kind, id.clone()),
                        RecordSource {
                            file: rel.to_string(),
                            original_json,
                            overrides: BTreeMap::new(),
                        },
                    );
                    $map.insert(id, rec);
                }
            };
        }

        insert_kind!(file.items, self.items, DefKind::Item);
        insert_kind!(file.recipes, self.recipes, DefKind::Recipe);
        insert_kind!(file.building_tiers, self.building_tiers, DefKind::BuildingTier);
        insert_kind!(file.building_pieces, self.building_pieces, DefKind::BuildingPiece);
        insert_kind!(file.stations, self.stations, DefKind::Station);
        insert_kind!(file.loot_tables, self.loot_tables, DefKind::LootTable);
        insert_kind!(file.skills, self.skills, DefKind::Skill);
        insert_kind!(file.tunables, self.tunables, DefKind::Tunable);
    }

    fn file_for(&self, kind: DefKind, id: &str) -> String {
        self.sources
            .get(&(kind, id.to_string()))
            .map(|s| s.file.clone())
            .unwrap_or_else(|| "<in-memory>".to_string())
    }

    /// Run full cross-reference and range validation across all loaded records.
    pub fn validate(&self) -> Vec<DefValidationError> {
        let mut errors = Vec::new();

        // 1. Items
        for (id, item) in &self.items {
            let file = self.file_for(DefKind::Item, id);
            if !item.weight_kg.is_finite() || item.weight_kg < 0.0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "item".into(),
                    record_id: id.clone(),
                    field: "weight_kg".into(),
                    message: format!("weight_kg must be finite and >= 0 (got {})", item.weight_kg),
                });
            }
            if item.max_stack == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "item".into(),
                    record_id: id.clone(),
                    field: "max_stack".into(),
                    message: "max_stack must be >= 1".into(),
                });
            }
            if !item.spoil_rate_per_s.is_finite() || item.spoil_rate_per_s < 0.0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "item".into(),
                    record_id: id.clone(),
                    field: "spoil_rate_per_s".into(),
                    message: "spoil_rate_per_s must be finite and >= 0".into(),
                });
            }
        }

        // 2. Building tiers
        let mut seen_tier_indices: BTreeMap<u8, String> = BTreeMap::new();
        for (id, tier) in &self.building_tiers {
            let file = self.file_for(DefKind::BuildingTier, id);
            if tier.tier_index == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_tier".into(),
                    record_id: id.clone(),
                    field: "tier_index".into(),
                    message: "tier_index must be >= 1".into(),
                });
            } else if let Some(prev) = seen_tier_indices.insert(tier.tier_index, id.clone()) {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_tier".into(),
                    record_id: id.clone(),
                    field: "tier_index".into(),
                    message: format!("duplicate tier_index {} (also used by '{}')", tier.tier_index, prev),
                });
            }
            if !tier.wall_max_hp.is_finite() || tier.wall_max_hp <= 0.0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_tier".into(),
                    record_id: id.clone(),
                    field: "wall_max_hp".into(),
                    message: "wall_max_hp must be finite and > 0".into(),
                });
            }
            for (hkey, &rate) in &tier.sky_hazard_hp_per_s {
                if !rate.is_finite() || rate < 0.0 {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_tier".into(),
                        record_id: id.clone(),
                        field: format!("sky_hazard_hp_per_s.{hkey}"),
                        message: "hazard damage rate must be finite and >= 0".into(),
                    });
                }
            }
            for (hkey, &thresh) in &tier.intensity_hazard_thresholds {
                if !thresh.is_finite() || thresh < 0.0 {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_tier".into(),
                        record_id: id.clone(),
                        field: format!("intensity_hazard_thresholds.{hkey}"),
                        message: "hazard threshold must be finite and >= 0".into(),
                    });
                }
            }
            if !tier.insulation.is_finite() || !(0.0..=1.0).contains(&tier.insulation) {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_tier".into(),
                    record_id: id.clone(),
                    field: "insulation".into(),
                    message: "insulation must be in [0.0, 1.0]".into(),
                });
            }
            if tier.cantilever_cells == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_tier".into(),
                    record_id: id.clone(),
                    field: "cantilever_cells".into(),
                    message: "cantilever_cells must be >= 1".into(),
                });
            }
            if tier.max_storeys == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_tier".into(),
                    record_id: id.clone(),
                    field: "max_storeys".into(),
                    message: "max_storeys must be >= 1".into(),
                });
            }
            for (idx, spec) in tier.wall_cost.iter().enumerate() {
                if !self.items.contains_key(&spec.item_id) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_tier".into(),
                        record_id: id.clone(),
                        field: format!("wall_cost[{idx}].item_id"),
                        message: format!("unknown item_id '{}'", spec.item_id),
                    });
                }
                if spec.count == 0 {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_tier".into(),
                        record_id: id.clone(),
                        field: format!("wall_cost[{idx}].count"),
                        message: "count must be >= 1".into(),
                    });
                }
            }
            if let Some(st) = &tier.required_station_id {
                if !self.stations.contains_key(st) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_tier".into(),
                        record_id: id.clone(),
                        field: "required_station_id".into(),
                        message: format!("unknown station_id '{st}'"),
                    });
                }
            }
        }

        // 3. Building pieces
        for (id, piece) in &self.building_pieces {
            let file = self.file_for(DefKind::BuildingPiece, id);
            if let Some(tid) = &piece.tier_id {
                if !self.building_tiers.contains_key(tid) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_piece".into(),
                        record_id: id.clone(),
                        field: "tier_id".into(),
                        message: format!("unknown building_tier '{tid}'"),
                    });
                }
            } else if piece.max_hp_override.is_none_or(|hp| !hp.is_finite() || hp <= 0.0) {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_piece".into(),
                    record_id: id.clone(),
                    field: "max_hp_override".into(),
                    message: "untiered piece must specify positive max_hp_override".into(),
                });
            }
            if let Some(up) = &piece.upgrade_to_id {
                if up == id {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_piece".into(),
                        record_id: id.clone(),
                        field: "upgrade_to_id".into(),
                        message: "piece cannot upgrade to itself".into(),
                    });
                } else if !self.building_pieces.contains_key(up) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_piece".into(),
                        record_id: id.clone(),
                        field: "upgrade_to_id".into(),
                        message: format!("unknown building_piece '{up}'"),
                    });
                }
            }
            if !piece.cost_multiple.is_finite() || piece.cost_multiple < 0.0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_piece".into(),
                    record_id: id.clone(),
                    field: "cost_multiple".into(),
                    message: "cost_multiple must be finite and >= 0".into(),
                });
            }
            if piece.box_extents_m.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_piece".into(),
                    record_id: id.clone(),
                    field: "box_extents_m".into(),
                    message: "all box_extents_m components must be finite and > 0".into(),
                });
            }
            if piece.footprint_cells[0] == 0 || piece.footprint_cells[1] == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "building_piece".into(),
                    record_id: id.clone(),
                    field: "footprint_cells".into(),
                    message: "footprint_cells dimensions must be >= 1".into(),
                });
            }
            for (idx, spec) in piece.extra_inputs.iter().enumerate() {
                if !self.items.contains_key(&spec.item_id) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_piece".into(),
                        record_id: id.clone(),
                        field: format!("extra_inputs[{idx}].item_id"),
                        message: format!("unknown item_id '{}'", spec.item_id),
                    });
                }
                if spec.count == 0 {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "building_piece".into(),
                        record_id: id.clone(),
                        field: format!("extra_inputs[{idx}].count"),
                        message: "count must be >= 1".into(),
                    });
                }
            }
        }

        // Check upgrade_to_id cycles
        for start_id in self.building_pieces.keys() {
            let mut visited = BTreeSet::new();
            let mut cur = start_id.as_str();
            while let Some(next) = self
                .building_pieces
                .get(cur)
                .and_then(|p| p.upgrade_to_id.as_deref())
            {
                if !visited.insert(cur) {
                    errors.push(DefValidationError {
                        file: self.file_for(DefKind::BuildingPiece, start_id),
                        record_kind: "building_piece".into(),
                        record_id: start_id.clone(),
                        field: "upgrade_to_id".into(),
                        message: format!("upgrade cycle detected involving '{cur}'"),
                    });
                    break;
                }
                cur = next;
            }
        }

        // 4. Stations
        for (id, st) in &self.stations {
            let file = self.file_for(DefKind::Station, id);
            if let Some(item_id) = &st.item_id {
                if !self.items.contains_key(item_id) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "station".into(),
                        record_id: id.clone(),
                        field: "item_id".into(),
                        message: format!("unknown item_id '{item_id}'"),
                    });
                }
            }
            if let Some(prev) = &st.upgrades_from {
                if prev == id || !self.stations.contains_key(prev) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "station".into(),
                        record_id: id.clone(),
                        field: "upgrades_from".into(),
                        message: format!("invalid upgrades_from station '{prev}'"),
                    });
                }
            }
            if st.box_extents_m.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "station".into(),
                    record_id: id.clone(),
                    field: "box_extents_m".into(),
                    message: "box_extents_m components must be finite and > 0".into(),
                });
            }
        }

        // 5. Recipes
        for (id, rec) in &self.recipes {
            let file = self.file_for(DefKind::Recipe, id);
            if !self.items.contains_key(&rec.output_item_id) {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "recipe".into(),
                    record_id: id.clone(),
                    field: "output_item_id".into(),
                    message: format!("unknown item_id '{}'", rec.output_item_id),
                });
            }
            if rec.output_count == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "recipe".into(),
                    record_id: id.clone(),
                    field: "output_count".into(),
                    message: "output_count must be >= 1".into(),
                });
            }
            for (idx, inp) in rec.inputs.iter().enumerate() {
                if !self.items.contains_key(&inp.item_id) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "recipe".into(),
                        record_id: id.clone(),
                        field: format!("inputs[{idx}].item_id"),
                        message: format!("unknown item_id '{}'", inp.item_id),
                    });
                }
                if inp.count == 0 {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "recipe".into(),
                        record_id: id.clone(),
                        field: format!("inputs[{idx}].count"),
                        message: "count must be >= 1".into(),
                    });
                }
            }
            for (idx, st) in rec.stations.iter().enumerate() {
                if !self.stations.contains_key(st) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "recipe".into(),
                        record_id: id.clone(),
                        field: format!("stations[{idx}]"),
                        message: format!("unknown station_id '{st}'"),
                    });
                }
            }
            if let Some(sk) = &rec.required_skill {
                if !self.skills.contains_key(sk) {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "recipe".into(),
                        record_id: id.clone(),
                        field: "required_skill".into(),
                        message: format!("unknown skill_id '{sk}'"),
                    });
                }
            }
            if !rec.craft_time_s.is_finite() || rec.craft_time_s < 0.0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "recipe".into(),
                    record_id: id.clone(),
                    field: "craft_time_s".into(),
                    message: "craft_time_s must be finite and >= 0".into(),
                });
            }
        }

        // 6. Loot tables
        for (id, lt) in &self.loot_tables {
            let file = self.file_for(DefKind::LootTable, id);
            if lt.guaranteed_min > lt.guaranteed_max {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "loot_table".into(),
                    record_id: id.clone(),
                    field: "guaranteed_min".into(),
                    message: "guaranteed_min cannot exceed guaranteed_max".into(),
                });
            }
            for (idx, entry) in lt.entries.iter().enumerate() {
                if entry.item_id.is_none() && entry.sub_table_id.is_none() {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "loot_table".into(),
                        record_id: id.clone(),
                        field: format!("entries[{idx}]"),
                        message: "loot entry must specify item_id or sub_table_id".into(),
                    });
                }
                if let Some(iid) = &entry.item_id {
                    if !self.items.contains_key(iid) {
                        errors.push(DefValidationError {
                            file: file.clone(),
                            record_kind: "loot_table".into(),
                            record_id: id.clone(),
                            field: format!("entries[{idx}].item_id"),
                            message: format!("unknown item_id '{iid}'"),
                        });
                    }
                }
                if let Some(sub) = &entry.sub_table_id {
                    if !self.loot_tables.contains_key(sub) {
                        errors.push(DefValidationError {
                            file: file.clone(),
                            record_kind: "loot_table".into(),
                            record_id: id.clone(),
                            field: format!("entries[{idx}].sub_table_id"),
                            message: format!("unknown loot_table '{sub}'"),
                        });
                    }
                }
                if entry.min_count == 0 || entry.min_count > entry.max_count {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "loot_table".into(),
                        record_id: id.clone(),
                        field: format!("entries[{idx}].min_count"),
                        message: "min_count must be >= 1 and <= max_count".into(),
                    });
                }
                if !entry.weight.is_finite() || entry.weight < 0.0 {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "loot_table".into(),
                        record_id: id.clone(),
                        field: format!("entries[{idx}].weight"),
                        message: "weight must be finite and >= 0".into(),
                    });
                }
            }
        }
        // Loot table cycle check
        for start in self.loot_tables.keys() {
            let mut stack = vec![start.as_str()];
            let mut visiting = BTreeSet::new();
            let mut visited = BTreeSet::new();
            while let Some(node) = stack.pop() {
                if !visited.insert(node) {
                    continue;
                }
                visiting.insert(node);
                if let Some(lt) = self.loot_tables.get(node) {
                    for entry in &lt.entries {
                        if let Some(sub) = entry.sub_table_id.as_deref() {
                            if sub == start.as_str() || visiting.contains(sub) {
                                errors.push(DefValidationError {
                                    file: self.file_for(DefKind::LootTable, start),
                                    record_kind: "loot_table".into(),
                                    record_id: start.clone(),
                                    field: "entries.sub_table_id".into(),
                                    message: format!("loot table cycle detected via '{sub}'"),
                                });
                            } else if self.loot_tables.contains_key(sub) {
                                stack.push(sub);
                            }
                        }
                    }
                }
            }
        }

        // 7. Skills
        for (id, sk) in &self.skills {
            let file = self.file_for(DefKind::Skill, id);
            if sk.max_ranks == 0 {
                errors.push(DefValidationError {
                    file: file.clone(),
                    record_kind: "skill".into(),
                    record_id: id.clone(),
                    field: "max_ranks".into(),
                    message: "max_ranks must be >= 1".into(),
                });
            }
            for (idx, eff) in sk.effects.iter().enumerate() {
                if eff.values_per_rank.len() != sk.max_ranks as usize {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "skill".into(),
                        record_id: id.clone(),
                        field: format!("effects[{idx}].values_per_rank"),
                        message: format!(
                            "expected {} rank values, got {}",
                            sk.max_ranks,
                            eff.values_per_rank.len()
                        ),
                    });
                }
            }
        }

        // 8. Tunables
        for (id, t) in &self.tunables {
            let file = self.file_for(DefKind::Tunable, id);
            if let Some(num) = t.value.as_f64() {
                if !num.is_finite() {
                    errors.push(DefValidationError {
                        file: file.clone(),
                        record_kind: "tunable".into(),
                        record_id: id.clone(),
                        field: "value".into(),
                        message: "numeric tunable value must be finite".into(),
                    });
                }
                if let Some(lo) = t.min {
                    if num < lo {
                        errors.push(DefValidationError {
                            file: file.clone(),
                            record_kind: "tunable".into(),
                            record_id: id.clone(),
                            field: "value".into(),
                            message: format!("value {num} is below minimum {lo}"),
                        });
                    }
                }
                if let Some(hi) = t.max {
                    if num > hi {
                        errors.push(DefValidationError {
                            file: file.clone(),
                            record_kind: "tunable".into(),
                            record_id: id.clone(),
                            field: "value".into(),
                            message: format!("value {num} exceeds maximum {hi}"),
                        });
                    }
                }
            }
        }

        errors
    }

    pub fn counts(&self) -> DefCounts {
        DefCounts {
            items: self.items.len(),
            recipes: self.recipes.len(),
            building_tiers: self.building_tiers.len(),
            building_pieces: self.building_pieces.len(),
            stations: self.stations.len(),
            loot_tables: self.loot_tables.len(),
            skills: self.skills.len(),
            tunables: self.tunables.len(),
            files: self.loaded_files.len(),
        }
    }

    pub fn list(&self, kind: Option<DefKind>, prefix: Option<&str>, only_tunable: bool) -> Vec<DefSummary> {
        let mut out = Vec::new();
        let pref = prefix.unwrap_or("");

        let matches_filter = |id: &str, tag: Option<&str>, is_tunable: bool| -> bool {
            if !pref.is_empty() && !id.starts_with(pref) {
                return false;
            }
            if only_tunable && !is_tunable && !tag.is_some_and(|t| t.contains('N')) {
                return false;
            }
            true
        };

        macro_rules! push_kind {
            ($k:expr, $map:expr, $name_fn:expr, $tag_fn:expr, $tun_fn:expr) => {
                if kind.is_none() || kind == Some($k) {
                    for (id, rec) in &$map {
                        let tag: Option<String> = $tag_fn(rec);
                        if matches_filter(id, tag.as_deref(), $tun_fn(rec)) {
                            let src = self.sources.get(&($k, id.clone()));
                            out.push(DefSummary {
                                kind: $k,
                                id: id.clone(),
                                display_name: $name_fn(rec),
                                file: src
                                    .map(|s| s.file.clone())
                                    .unwrap_or_else(|| "<in-memory>".to_string()),
                                balance_tag: tag,
                                has_live_override: src.is_some_and(|s| !s.overrides.is_empty()),
                            });
                        }
                    }
                }
            };
        }

        push_kind!(
            DefKind::Item,
            self.items,
            |r: &ItemDefinition| r.display_name.clone(),
            |r: &ItemDefinition| r.balance_tag.clone(),
            |r: &ItemDefinition| !r.tunable_fields.is_empty()
        );
        push_kind!(
            DefKind::Recipe,
            self.recipes,
            |r: &RecipeDefinition| r.display_name.clone(),
            |r: &RecipeDefinition| r.balance_tag.clone(),
            |r: &RecipeDefinition| !r.tunable_fields.is_empty()
        );
        push_kind!(
            DefKind::BuildingTier,
            self.building_tiers,
            |r: &BuildingTierDefinition| r.display_name.clone(),
            |r: &BuildingTierDefinition| r.balance_tag.clone(),
            |r: &BuildingTierDefinition| !r.tunable_fields.is_empty()
        );
        push_kind!(
            DefKind::BuildingPiece,
            self.building_pieces,
            |r: &BuildingPieceDefinition| r.display_name.clone(),
            |r: &BuildingPieceDefinition| r.balance_tag.clone(),
            |r: &BuildingPieceDefinition| !r.tunable_fields.is_empty()
        );
        push_kind!(
            DefKind::Station,
            self.stations,
            |r: &StationDefinition| r.display_name.clone(),
            |r: &StationDefinition| r.balance_tag.clone(),
            |r: &StationDefinition| !r.tunable_fields.is_empty()
        );
        push_kind!(
            DefKind::LootTable,
            self.loot_tables,
            |r: &LootTableDefinition| r.display_name.clone(),
            |r: &LootTableDefinition| r.balance_tag.clone(),
            |_: &LootTableDefinition| false
        );
        push_kind!(
            DefKind::Skill,
            self.skills,
            |r: &SkillDefinition| r.display_name.clone(),
            |r: &SkillDefinition| r.balance_tag.clone(),
            |_: &SkillDefinition| false
        );
        push_kind!(
            DefKind::Tunable,
            self.tunables,
            |r: &TunableDefinition| r.description.clone(),
            |r: &TunableDefinition| Some(r.balance_tag.clone()).filter(|s| !s.is_empty()),
            |r: &TunableDefinition| r.live_editable
        );

        out
    }

    pub fn get_json(&self, kind: DefKind, id: &str) -> Result<Value, String> {
        let val = match kind {
            DefKind::Item => self.items.get(id).map(|v| serde_json::to_value(v).unwrap()),
            DefKind::Recipe => self.recipes.get(id).map(|v| serde_json::to_value(v).unwrap()),
            DefKind::BuildingTier => self
                .building_tiers
                .get(id)
                .map(|v| serde_json::to_value(v).unwrap()),
            DefKind::BuildingPiece => self
                .building_pieces
                .get(id)
                .map(|v| serde_json::to_value(v).unwrap()),
            DefKind::Station => self.stations.get(id).map(|v| serde_json::to_value(v).unwrap()),
            DefKind::LootTable => self
                .loot_tables
                .get(id)
                .map(|v| serde_json::to_value(v).unwrap()),
            DefKind::Skill => self.skills.get(id).map(|v| serde_json::to_value(v).unwrap()),
            DefKind::Tunable => self.tunables.get(id).map(|v| serde_json::to_value(v).unwrap()),
        };
        val.ok_or_else(|| format!("definition not found: {kind}:{id}"))
    }

    /// Set a single field on a live definition record. Validates the full registry on a staging copy
    /// before committing so bad edits never corrupt live state.
    pub fn set_field(
        &mut self,
        kind: DefKind,
        id: &str,
        field: &str,
        new_value: Value,
    ) -> Result<ExplainRecord, DefValidationError> {
        let file = self.file_for(kind, id);
        if field.trim().is_empty() || field == "id" {
            return Err(DefValidationError {
                file,
                record_kind: kind.as_str().into(),
                record_id: id.into(),
                field: field.into(),
                message: "field cannot be empty or 'id'".into(),
            });
        }
        if kind == DefKind::Tunable {
            if let Some(t) = self.tunables.get(id) {
                if !t.live_editable && field == "value" {
                    return Err(DefValidationError {
                        file,
                        record_kind: "tunable".into(),
                        record_id: id.into(),
                        field: field.into(),
                        message: "tunable is marked live_editable=false".into(),
                    });
                }
            }
        }
        let mut current = self.get_json(kind, id).map_err(|msg| DefValidationError {
            file: file.clone(),
            record_kind: kind.as_str().into(),
            record_id: id.into(),
            field: field.into(),
            message: msg,
        })?;
        set_json_path(&mut current, field, new_value.clone()).map_err(|msg| DefValidationError {
            file: file.clone(),
            record_kind: kind.as_str().into(),
            record_id: id.into(),
            field: field.into(),
            message: msg,
        })?;

        let mut staged = self.clone();
        match kind {
            DefKind::Item => {
                let rec: ItemDefinition = serde_json::from_value(current).map_err(|e| DefValidationError {
                    file: file.clone(),
                    record_kind: "item".into(),
                    record_id: id.into(),
                    field: field.into(),
                    message: format!("invalid field value: {e}"),
                })?;
                staged.items.insert(id.to_string(), rec);
            }
            DefKind::Recipe => {
                let rec: RecipeDefinition = serde_json::from_value(current).map_err(|e| DefValidationError {
                    file: file.clone(),
                    record_kind: "recipe".into(),
                    record_id: id.into(),
                    field: field.into(),
                    message: format!("invalid field value: {e}"),
                })?;
                staged.recipes.insert(id.to_string(), rec);
            }
            DefKind::BuildingTier => {
                let rec: BuildingTierDefinition =
                    serde_json::from_value(current).map_err(|e| DefValidationError {
                        file: file.clone(),
                        record_kind: "building_tier".into(),
                        record_id: id.into(),
                        field: field.into(),
                        message: format!("invalid field value: {e}"),
                    })?;
                staged.building_tiers.insert(id.to_string(), rec);
            }
            DefKind::BuildingPiece => {
                let rec: BuildingPieceDefinition =
                    serde_json::from_value(current).map_err(|e| DefValidationError {
                        file: file.clone(),
                        record_kind: "building_piece".into(),
                        record_id: id.into(),
                        field: field.into(),
                        message: format!("invalid field value: {e}"),
                    })?;
                staged.building_pieces.insert(id.to_string(), rec);
            }
            DefKind::Station => {
                let rec: StationDefinition = serde_json::from_value(current).map_err(|e| DefValidationError {
                    file: file.clone(),
                    record_kind: "station".into(),
                    record_id: id.into(),
                    field: field.into(),
                    message: format!("invalid field value: {e}"),
                })?;
                staged.stations.insert(id.to_string(), rec);
            }
            DefKind::LootTable => {
                let rec: LootTableDefinition =
                    serde_json::from_value(current).map_err(|e| DefValidationError {
                        file: file.clone(),
                        record_kind: "loot_table".into(),
                        record_id: id.into(),
                        field: field.into(),
                        message: format!("invalid field value: {e}"),
                    })?;
                staged.loot_tables.insert(id.to_string(), rec);
            }
            DefKind::Skill => {
                let rec: SkillDefinition = serde_json::from_value(current).map_err(|e| DefValidationError {
                    file: file.clone(),
                    record_kind: "skill".into(),
                    record_id: id.into(),
                    field: field.into(),
                    message: format!("invalid field value: {e}"),
                })?;
                staged.skills.insert(id.to_string(), rec);
            }
            DefKind::Tunable => {
                let rec: TunableDefinition = serde_json::from_value(current).map_err(|e| DefValidationError {
                    file: file.clone(),
                    record_kind: "tunable".into(),
                    record_id: id.into(),
                    field: field.into(),
                    message: format!("invalid field value: {e}"),
                })?;
                staged.tunables.insert(id.to_string(), rec);
            }
        }

        let errs = staged.validate();
        if let Some(first) = errs.into_iter().next() {
            return Err(first);
        }

        staged
            .sources
            .entry((kind, id.to_string()))
            .or_insert_with(|| RecordSource {
                file: file.clone(),
                original_json: Value::Null,
                overrides: BTreeMap::new(),
            })
            .overrides
            .insert(field.to_string(), new_value);

        *self = staged;
        self.explain(kind, id, Some(field))
            .map_err(|msg| DefValidationError {
                file,
                record_kind: kind.as_str().into(),
                record_id: id.into(),
                field: field.into(),
                message: msg,
            })
    }

    /// Explain where a live definition record or specific field came from.
    pub fn explain(&self, kind: DefKind, id: &str, field: Option<&str>) -> Result<ExplainRecord, String> {
        let current_rec = self.get_json(kind, id)?;
        let src = self.sources.get(&(kind, id.to_string()));
        let file = src
            .map(|s| s.file.clone())
            .unwrap_or_else(|| "<in-memory>".to_string());
        let original_rec = src
            .map(|s| s.original_json.clone())
            .unwrap_or_else(|| current_rec.clone());
        let overridden_fields: Vec<String> = src
            .map(|s| s.overrides.keys().cloned().collect())
            .unwrap_or_default();

        let (current_value, original_value, is_overridden) = match field {
            Some(fp) => {
                let cur = get_json_path(&current_rec, fp)
                    .ok_or_else(|| format!("field '{fp}' not found on {kind}:{id}"))?;
                let orig = get_json_path(&original_rec, fp).unwrap_or(Value::Null);
                let ov = src.is_some_and(|s| s.overrides.contains_key(fp));
                (cur, orig, ov)
            }
            None => (current_rec.clone(), original_rec, !overridden_fields.is_empty()),
        };

        let (balance_tag, live_editable) = match kind {
            DefKind::Item => {
                let r = &self.items[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::Recipe => {
                let r = &self.recipes[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::BuildingTier => {
                let r = &self.building_tiers[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::BuildingPiece => {
                let r = &self.building_pieces[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::Station => {
                let r = &self.stations[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::LootTable => {
                let r = &self.loot_tables[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::Skill => {
                let r = &self.skills[id];
                (r.balance_tag.clone(), true)
            }
            DefKind::Tunable => {
                let r = &self.tunables[id];
                (
                    Some(r.balance_tag.clone()).filter(|s| !s.is_empty()),
                    r.live_editable,
                )
            }
        };

        Ok(ExplainRecord {
            kind,
            id: id.to_string(),
            file,
            field: field.map(str::to_string),
            current_value,
            original_value,
            source: if is_overridden {
                "live_override".to_string()
            } else {
                "file".to_string()
            },
            balance_tag,
            live_editable,
            overridden_fields,
        })
    }

    /// Compute the effective material cost of a building piece from its tier wall cost * multiple + extras.
    pub fn effective_piece_cost(&self, piece_id: &str) -> Result<Vec<ItemStackSpec>, String> {
        let piece = self
            .building_pieces
            .get(piece_id)
            .ok_or_else(|| format!("unknown building_piece '{piece_id}'"))?;
        let mut totals: BTreeMap<String, u32> = BTreeMap::new();
        if let Some(tid) = &piece.tier_id {
            let tier = self
                .building_tiers
                .get(tid)
                .ok_or_else(|| format!("unknown building_tier '{tid}'"))?;
            if piece.cost_multiple > 0.0 {
                for spec in &tier.wall_cost {
                    let scaled = ((spec.count as f64) * (piece.cost_multiple as f64)).ceil() as u32;
                    let qty = scaled.max(1);
                    *totals.entry(spec.item_id.clone()).or_insert(0) += qty;
                }
            }
        }
        for extra in &piece.extra_inputs {
            *totals.entry(extra.item_id.clone()).or_insert(0) += extra.count;
        }
        Ok(totals
            .into_iter()
            .map(|(item_id, count)| ItemStackSpec { item_id, count })
            .collect())
    }

    pub fn effective_piece_max_hp(&self, piece_id: &str) -> Result<f32, String> {
        let piece = self
            .building_pieces
            .get(piece_id)
            .ok_or_else(|| format!("unknown building_piece '{piece_id}'"))?;
        if let Some(hp) = piece.max_hp_override {
            return Ok(hp);
        }
        let tid = piece
            .tier_id
            .as_deref()
            .ok_or_else(|| format!("piece '{piece_id}' has neither tier_id nor max_hp_override"))?;
        let tier = self
            .building_tiers
            .get(tid)
            .ok_or_else(|| format!("unknown building_tier '{tid}'"))?;
        Ok(tier.wall_max_hp)
    }

    pub fn effective_piece_tier(&self, piece_id: &str) -> Option<&BuildingTierDefinition> {
        let piece = self.building_pieces.get(piece_id)?;
        let tid = piece.tier_id.as_deref()?;
        self.building_tiers.get(tid)
    }

    pub fn tunable_f64(&self, id: &str, default: f64) -> f64 {
        self.tunables
            .get(id)
            .and_then(|t| t.value.as_f64())
            .unwrap_or(default)
    }

    pub fn tunable_f32(&self, id: &str, default: f32) -> f32 {
        self.tunable_f64(id, f64::from(default)) as f32
    }

    pub fn tunable_bool(&self, id: &str, default: bool) -> bool {
        self.tunables
            .get(id)
            .and_then(|t| t.value.as_bool())
            .unwrap_or(default)
    }

    pub fn tunable_usize(&self, id: &str, default: usize) -> usize {
        self.tunables
            .get(id)
            .and_then(|t| t.value.as_f64())
            .filter(|&v| v >= 0.0)
            .map(|v| v as usize)
            .unwrap_or(default)
    }

    pub fn tunable_str<'a>(&'a self, id: &str, default: &'a str) -> &'a str {
        self.tunables
            .get(id)
            .and_then(|t| t.value.as_str())
            .unwrap_or(default)
    }

    /// Export live overrides so saves can preserve live-tuned values by string id.
    pub fn export_live_overrides(&self) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        for ((kind, id), src) in &self.sources {
            for (field, val) in &src.overrides {
                out.insert(format!("{}:{}:{}", kind.as_str(), id, field), val.clone());
            }
        }
        out
    }

    /// Apply previously saved live overrides onto this registry.
    pub fn apply_live_overrides(&mut self, overrides: &BTreeMap<String, Value>) -> Result<(), String> {
        for (key, val) in overrides {
            let mut parts = key.splitn(3, ':');
            let kind_s = parts.next().ok_or_else(|| format!("bad override key '{key}'"))?;
            let id = parts.next().ok_or_else(|| format!("bad override key '{key}'"))?;
            let field = parts.next().ok_or_else(|| format!("bad override key '{key}'"))?;
            let kind = DefKind::parse(kind_s)
                .ok_or_else(|| format!("unknown def kind '{kind_s}' in override '{key}'"))?;
            self.set_field(kind, id, field, val.clone())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Deterministic SHA-256 hash over all live definition records.
    pub fn deterministic_hash(&self) -> String {
        let canonical = json!({
            "items": &self.items,
            "recipes": &self.recipes,
            "building_tiers": &self.building_tiers,
            "building_pieces": &self.building_pieces,
            "stations": &self.stations,
            "loot_tables": &self.loot_tables,
            "skills": &self.skills,
            "tunables": &self.tunables,
        });
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        hex_encode(&hasher.finalize())
    }

    /// Generate Draft-07 JSON Schemas directly from the Rust definition types.
    pub fn generate_all_schemas() -> BTreeMap<String, Value> {
        let make_schema = |gen_fn: fn(&mut SchemaGenerator) -> Value| -> Value {
            let mut settings = SchemaSettings::draft07();
            settings.inline_subschemas = false;
            let mut gen = SchemaGenerator::new(settings);
            gen_fn(&mut gen)
        };

        let mut out = BTreeMap::new();
        out.insert(
            "def_file.schema.json".to_string(),
            make_schema(|g| serde_json::to_value(g.root_schema_for::<DefFile>()).unwrap()),
        );
        out.insert(
            "item.schema.json".to_string(),
            make_schema(|g| serde_json::to_value(g.root_schema_for::<ItemDefinition>()).unwrap()),
        );
        out.insert(
            "recipe.schema.json".to_string(),
            make_schema(|g| serde_json::to_value(g.root_schema_for::<RecipeDefinition>()).unwrap()),
        );
        out.insert(
            "building_tier.schema.json".to_string(),
            make_schema(|g| {
                serde_json::to_value(g.root_schema_for::<BuildingTierDefinition>()).unwrap()
            }),
        );
        out.insert(
            "building_piece.schema.json".to_string(),
            make_schema(|g| {
                serde_json::to_value(g.root_schema_for::<BuildingPieceDefinition>()).unwrap()
            }),
        );
        out.insert(
            "station.schema.json".to_string(),
            make_schema(|g| serde_json::to_value(g.root_schema_for::<StationDefinition>()).unwrap()),
        );
        out.insert(
            "loot_table.schema.json".to_string(),
            make_schema(|g| {
                serde_json::to_value(g.root_schema_for::<LootTableDefinition>()).unwrap()
            }),
        );
        out.insert(
            "skill.schema.json".to_string(),
            make_schema(|g| serde_json::to_value(g.root_schema_for::<SkillDefinition>()).unwrap()),
        );
        out.insert(
            "tunable.schema.json".to_string(),
            make_schema(|g| serde_json::to_value(g.root_schema_for::<TunableDefinition>()).unwrap()),
        );
        out
    }

    /// Write all generated JSON Schemas into `dir`.
    pub fn write_schemas_to_dir(dir: &Path) -> Result<Vec<PathBuf>, String> {
        fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create schema directory '{}': {e}", dir.display()))?;
        let schemas = Self::generate_all_schemas();
        let mut written = Vec::with_capacity(schemas.len());
        for (name, schema) in schemas {
            let path = dir.join(&name);
            let mut text = serde_json::to_string_pretty(&schema)
                .map_err(|e| format!("serialize schema '{name}': {e}"))?;
            text.push('\n');
            fs::write(&path, text)
                .map_err(|e| format!("write schema '{}': {e}", path.display()))?;
            written.push(path);
        }
        Ok(written)
    }

    /// Small, strictly genre-neutral in-memory sample pack for engine unit tests and defaults.
    pub fn sample_neutral_pack() -> Self {
        let items = vec![
            ItemDefinition {
                id: "plank".into(),
                display_name: "Plank".into(),
                category: ItemCategory::Resource,
                tier: 1,
                weight_kg: 1.5,
                max_stack: 30,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 2,
                raw_material: true,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["wood".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec!["weight_kg".into(), "max_stack".into()],
            },
            ItemDefinition {
                id: "stone_block".into(),
                display_name: "Stone Block".into(),
                category: ItemCategory::Resource,
                tier: 1,
                weight_kg: 3.2,
                max_stack: 20,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 3,
                raw_material: true,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["stone".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec!["weight_kg".into()],
            },
            ItemDefinition {
                id: "iron_bar".into(),
                display_name: "Iron Bar".into(),
                category: ItemCategory::Refined,
                tier: 2,
                weight_kg: 1.8,
                max_stack: 40,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 8,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["metal".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "fastener".into(),
                display_name: "Fastener".into(),
                category: ItemCategory::Refined,
                tier: 2,
                weight_kg: 0.1,
                max_stack: 100,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 1,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["hardware".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "sealant".into(),
                display_name: "Sealant".into(),
                category: ItemCategory::Refined,
                tier: 2,
                weight_kg: 0.75,
                max_stack: 32,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 5,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["chemical".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "steel_plate".into(),
                display_name: "Steel Plate".into(),
                category: ItemCategory::Refined,
                tier: 4,
                weight_kg: 6.0,
                max_stack: 16,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 20,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["alloy".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "glass_sheet".into(),
                display_name: "Glass Sheet".into(),
                category: ItemCategory::Refined,
                tier: 2,
                weight_kg: 1.4,
                max_stack: 16,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 6,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["glass".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "hinge".into(),
                display_name: "Hinge".into(),
                category: ItemCategory::Refined,
                tier: 1,
                weight_kg: 0.45,
                max_stack: 30,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 3,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["hardware".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "hearth_kit".into(),
                display_name: "Hearth Kit".into(),
                category: ItemCategory::Placeable,
                tier: 1,
                weight_kg: 8.0,
                max_stack: 1,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 15,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["station".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            ItemDefinition {
                id: "ration_pack".into(),
                display_name: "Ration Pack".into(),
                category: ItemCategory::Food,
                tier: 1,
                weight_kg: 0.6,
                max_stack: 12,
                spoil_rate_per_s: 0.001,
                durability_max: None,
                barter_value: 4,
                raw_material: false,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec!["food".into()],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
        ];

        let stations = vec![
            StationDefinition {
                id: "hand".into(),
                display_name: "Hand".into(),
                item_id: None,
                needs_shelter: false,
                outdoors_allowed: true,
                requires_vent: false,
                requires_open_sky: false,
                min_floor_tier: 0,
                footprint_cells: [1, 1],
                box_extents_m: [0.5, 0.5, 0.5],
                power_w: 0.0,
                power_only_while_crafting: false,
                heat_boost_c: 0.0,
                heat_radius_m: 0.0,
                queue_slots: 4,
                storage_slots: 0,
                craft_from_storage_radius_m: 18.0,
                repair_radius_m: 0.0,
                repair_hp_per_s: 0.0,
                upgrades_from: None,
                color_rgba: [0.5, 0.5, 0.5, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            StationDefinition {
                id: "workbench_t1".into(),
                display_name: "Workbench T1".into(),
                item_id: None,
                needs_shelter: true,
                outdoors_allowed: false,
                requires_vent: false,
                requires_open_sky: false,
                min_floor_tier: 1,
                footprint_cells: [1, 1],
                box_extents_m: [1.4, 0.9, 0.8],
                power_w: 0.0,
                power_only_while_crafting: false,
                heat_boost_c: 0.0,
                heat_radius_m: 0.0,
                queue_slots: 6,
                storage_slots: 12,
                craft_from_storage_radius_m: 18.0,
                repair_radius_m: 0.0,
                repair_hp_per_s: 0.0,
                upgrades_from: None,
                color_rgba: [0.45, 0.32, 0.18, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            StationDefinition {
                id: "hearth".into(),
                display_name: "Hearth".into(),
                item_id: Some("hearth_kit".into()),
                needs_shelter: true,
                outdoors_allowed: false,
                requires_vent: true,
                requires_open_sky: false,
                min_floor_tier: 1,
                footprint_cells: [1, 1],
                box_extents_m: [0.9, 1.2, 0.9],
                power_w: 0.0,
                power_only_while_crafting: false,
                heat_boost_c: 16.0,
                heat_radius_m: 7.0,
                queue_slots: 2,
                storage_slots: 4,
                craft_from_storage_radius_m: 18.0,
                repair_radius_m: 0.0,
                repair_hp_per_s: 0.0,
                upgrades_from: None,
                color_rgba: [0.22, 0.22, 0.25, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec!["heat_boost_c".into()],
            },
        ];

        let building_tiers = vec![
            BuildingTierDefinition {
                id: "tier_1".into(),
                tier_index: 1,
                display_name: "Tier 1 Wood".into(),
                wall_max_hp: 120.0,
                sky_hazard_hp_per_s: BTreeMap::from([("corrosive".into(), 2.5)]),
                intensity_hazard_thresholds: BTreeMap::from([("wind".into(), 43.0)]),
                insulation: 0.40,
                sound_attenuation_db: 10.0,
                tags: vec!["flammable".into(), "fire_spreads".into()],
                cantilever_cells: 1,
                max_storeys: 3,
                wall_cost: vec![ItemStackSpec::new("plank", 4)],
                build_time_s: 2.0,
                required_station_id: None,
                unlock_level: 1,
                color_rgba: [0.45, 0.30, 0.16, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec!["wall_max_hp".into(), "cantilever_cells".into(), "max_storeys".into()],
            },
            BuildingTierDefinition {
                id: "tier_2".into(),
                tier_index: 2,
                display_name: "Tier 2 Reinforced".into(),
                wall_max_hp: 360.0,
                sky_hazard_hp_per_s: BTreeMap::from([("corrosive".into(), 1.2)]),
                intensity_hazard_thresholds: BTreeMap::from([("wind".into(), 65.0)]),
                insulation: 0.70,
                sound_attenuation_db: 20.0,
                tags: vec!["flammable".into(), "fire_spreads".into()],
                cantilever_cells: 2,
                max_storeys: 5,
                wall_cost: vec![
                    ItemStackSpec::new("plank", 3),
                    ItemStackSpec::new("fastener", 6),
                    ItemStackSpec::new("iron_bar", 1),
                ],
                build_time_s: 3.0,
                required_station_id: None,
                unlock_level: 3,
                color_rgba: [0.30, 0.22, 0.14, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec!["wall_max_hp".into(), "cantilever_cells".into(), "max_storeys".into()],
            },
            BuildingTierDefinition {
                id: "tier_3".into(),
                tier_index: 3,
                display_name: "Tier 3 Stone".into(),
                wall_max_hp: 840.0,
                sky_hazard_hp_per_s: BTreeMap::from([("corrosive".into(), 0.72)]),
                intensity_hazard_thresholds: BTreeMap::from([("wind".into(), 110.0)]),
                insulation: 0.90,
                sound_attenuation_db: 30.0,
                tags: vec!["blast_resistant".into()],
                cantilever_cells: 4,
                max_storeys: 7,
                wall_cost: vec![
                    ItemStackSpec::new("stone_block", 5),
                    ItemStackSpec::new("sealant", 2),
                ],
                build_time_s: 5.0,
                required_station_id: None,
                unlock_level: 10,
                color_rgba: [0.56, 0.57, 0.55, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec!["wall_max_hp".into(), "cantilever_cells".into(), "max_storeys".into()],
            },
            BuildingTierDefinition {
                id: "tier_4".into(),
                tier_index: 4,
                display_name: "Tier 4 Alloy".into(),
                wall_max_hp: 1565.0,
                sky_hazard_hp_per_s: BTreeMap::from([("corrosive".into(), 0.31)]),
                intensity_hazard_thresholds: BTreeMap::from([("wind".into(), 175.0)]),
                insulation: 1.0,
                sound_attenuation_db: 45.0,
                tags: vec!["blast_resistant".into()],
                cantilever_cells: 6,
                max_storeys: 9,
                wall_cost: vec![
                    ItemStackSpec::new("steel_plate", 3),
                    ItemStackSpec::new("fastener", 8),
                ],
                build_time_s: 7.0,
                required_station_id: None,
                unlock_level: 20,
                color_rgba: [0.48, 0.52, 0.58, 1.0],
                balance_tag: Some("N".into()),
                tunable_fields: vec!["wall_max_hp".into(), "cantilever_cells".into(), "max_storeys".into()],
            },
        ];

        let mut building_pieces = Vec::new();
        for t in 1u8..=4 {
            let tid = format!("tier_{t}");
            let next_suffix = if t < 4 { Some(t + 1) } else { None };
            let mut push_piece = |family: &str,
                                  label: &str,
                                  socket: LatticeSocketKind,
                                  extents: [f32; 3],
                                  mult: f32,
                                  extras: Vec<ItemStackSpec>,
                                  is_fnd: bool,
                                  is_vert: bool,
                                  is_horiz: bool,
                                  stilt: f32,
                                  seals: bool,
                                  openable: bool,
                                  attaches: Option<&str>,
                                  fp: [u8; 2],
                                  tags: Vec<String>| {
                building_pieces.push(BuildingPieceDefinition {
                    id: format!("{family}_t{t}"),
                    display_name: format!("{label} T{t}"),
                    piece_family: family.to_string(),
                    tier_id: Some(tid.clone()),
                    upgrade_to_id: next_suffix.map(|nt| format!("{family}_t{nt}")),
                    socket,
                    footprint_cells: fp,
                    box_extents_m: extents,
                    cost_multiple: mult,
                    extra_inputs: extras,
                    max_hp_override: None,
                    is_foundation: is_fnd,
                    is_structural_vertical: is_vert,
                    is_horizontal_span: is_horiz,
                    stilt_reach_m: stilt,
                    max_slope_deg: 22.0,
                    tags,
                    is_openable: openable,
                    seals_shelter: seals,
                    attaches_to_family: attaches.map(str::to_string),
                    mesh: None,
                    unlock_level: 1,
                    balance_tag: Some("N".into()),
                    tunable_fields: vec!["cost_multiple".into()],
                });
            };

            push_piece("foundation", "Foundation", LatticeSocketKind::Foundation, [2.5, 0.30, 2.5], 1.2, vec![], true, false, false, 0.0, true, false, None, [1, 1], vec![]);
            push_piece("stilt_foundation", "Stilt Foundation", LatticeSocketKind::Foundation, [2.5, 0.30, 2.5], 1.8, vec![], true, false, false, 3.5, true, false, None, [1, 1], vec![]);
            push_piece("full_wall", "Full Wall", LatticeSocketKind::Edge, [2.5, 2.8, 0.22], 1.0, vec![], false, true, false, 0.0, true, false, None, [1, 1], vec![]);
            push_piece("doorway", "Doorway", LatticeSocketKind::Edge, [2.5, 2.8, 0.22], 0.8, vec![], false, true, false, 0.0, false, false, None, [1, 1], vec!["opening_frame".into(), "vent".into()]);
            push_piece("window_frame", "Window Frame", LatticeSocketKind::Edge, [2.5, 2.8, 0.22], 0.7, vec![], false, true, false, 0.0, false, false, None, [1, 1], vec!["opening_frame".into(), "vent".into()]);
            push_piece("floor", "Floor", LatticeSocketKind::Face, [2.5, 0.22, 2.5], 0.9, vec![], false, false, true, 0.0, true, false, None, [1, 1], vec![]);
            push_piece("sloped_roof", "Sloped Roof", LatticeSocketKind::Face, [2.5, 0.22, 2.65], 1.1, vec![], false, false, true, 0.0, true, false, None, [1, 1], vec!["sloped_roof".into(), "sheds_precipitation".into()]);
            push_piece("pillar", "Pillar", LatticeSocketKind::Corner, [0.28, 2.8, 0.28], 0.6, vec![], false, true, false, 0.0, false, false, None, [1, 1], vec![]);
            push_piece("door", "Door", LatticeSocketKind::Opening, [1.1, 2.2, 0.10], 0.6, vec![ItemStackSpec::new("fastener", 3)], false, false, false, 0.0, true, true, Some("doorway"), [1, 1], vec![]);
        }
        building_pieces.push(BuildingPieceDefinition {
            id: "glass_pane".into(),
            display_name: "Glass Pane".into(),
            piece_family: "glass_pane".into(),
            tier_id: None,
            upgrade_to_id: None,
            socket: LatticeSocketKind::Opening,
            footprint_cells: [1, 1],
            box_extents_m: [1.3, 1.1, 0.08],
            cost_multiple: 0.0,
            extra_inputs: vec![
                ItemStackSpec::new("glass_sheet", 2),
                ItemStackSpec::new("sealant", 1),
            ],
            max_hp_override: Some(140.0),
            is_foundation: false,
            is_structural_vertical: false,
            is_horizontal_span: false,
            stilt_reach_m: 0.0,
            max_slope_deg: 0.0,
            tags: vec!["transparent".into()],
            is_openable: false,
            seals_shelter: true,
            attaches_to_family: Some("window_frame".into()),
            mesh: None,
            unlock_level: 1,
            balance_tag: Some("N".into()),
            tunable_fields: vec!["max_hp_override".into()],
        });

        let recipes = vec![
            RecipeDefinition {
                id: "craft_fasteners".into(),
                display_name: "Fasteners".into(),
                output_item_id: "fastener".into(),
                output_count: 10,
                inputs: vec![ItemStackSpec::new("iron_bar", 1)],
                stations: vec!["workbench_t1".into()],
                craft_time_s: 3.0,
                power_w_while_running: 0.0,
                unlock_level: 1,
                blueprint_id: None,
                required_standing_tag: None,
                required_standing_level: None,
                required_skill: None,
                xp_first_craft: 10,
                dismantle_return_ratio: 0.6,
                balance_tag: Some("N".into()),
                tunable_fields: vec!["craft_time_s".into()],
            },
            RecipeDefinition {
                id: "craft_hinge_hand".into(),
                display_name: "Crude Hinge".into(),
                output_item_id: "hinge".into(),
                output_count: 1,
                inputs: vec![ItemStackSpec::new("iron_bar", 1)],
                stations: vec!["hand".into()],
                craft_time_s: 4.5,
                power_w_while_running: 0.0,
                unlock_level: 1,
                blueprint_id: None,
                required_standing_tag: None,
                required_standing_level: None,
                required_skill: None,
                xp_first_craft: 5,
                dismantle_return_ratio: 0.6,
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
            RecipeDefinition {
                id: "craft_hearth_kit".into(),
                display_name: "Hearth Kit".into(),
                output_item_id: "hearth_kit".into(),
                output_count: 1,
                inputs: vec![
                    ItemStackSpec::new("stone_block", 2),
                    ItemStackSpec::new("plank", 1),
                ],
                stations: vec!["hand".into()],
                craft_time_s: 8.0,
                power_w_while_running: 0.0,
                unlock_level: 1,
                blueprint_id: None,
                required_standing_tag: None,
                required_standing_level: None,
                required_skill: None,
                xp_first_craft: 15,
                dismantle_return_ratio: 0.6,
                balance_tag: Some("N".into()),
                tunable_fields: vec![],
            },
        ];

        let loot_tables = vec![LootTableDefinition {
            id: "crate_basic".into(),
            display_name: "Basic Supply Crate".into(),
            guaranteed_min: 1,
            guaranteed_max: 2,
            entries: vec![
                LootEntry {
                    item_id: Some("plank".into()),
                    sub_table_id: None,
                    weight: 3.0,
                    min_count: 2,
                    max_count: 6,
                    chance: None,
                },
                LootEntry {
                    item_id: Some("iron_bar".into()),
                    sub_table_id: None,
                    weight: 1.0,
                    min_count: 1,
                    max_count: 3,
                    chance: Some(0.5),
                },
            ],
            respawn_days: 2.0,
            no_respawn_near_base_m: 50.0,
            no_respawn_near_player_m: 75.0,
            balance_tag: Some("N".into()),
        }];

        let skills = vec![SkillDefinition {
            id: "efficient_builder".into(),
            display_name: "Efficient Builder".into(),
            tree: "builder".into(),
            tier: 1,
            max_ranks: 3,
            cost_per_rank: 1,
            required_level: 1,
            points_in_tree_required: 0,
            squad_wide: true,
            effects: vec![SkillEffect {
                stat_key: "building.cost_multiplier".into(),
                op: ModifierOp::Multiply,
                values_per_rank: vec![0.95, 0.90, 0.85],
            }],
            balance_tag: Some("N".into()),
        }];

        let tunables = vec![
            TunableDefinition {
                id: "building.cell_size_m".into(),
                value: TunableValue::Float(2.5),
                min: Some(1.0),
                max: Some(10.0),
                unit: Some("m".into()),
                description: "Horizontal lattice cell size in metres".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.storey_height_m".into(),
                value: TunableValue::Float(2.8),
                min: Some(1.5),
                max: Some(6.0),
                unit: Some("m".into()),
                description: "Vertical storey height in metres".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.creak_warning_s".into(),
                value: TunableValue::Float(3.5),
                min: Some(0.5),
                max: Some(30.0),
                unit: Some("s".into()),
                description: "Warning duration before unsupported pieces collapse".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.destroy_drop_ratio".into(),
                value: TunableValue::Float(0.6),
                min: Some(0.0),
                max: Some(1.0),
                unit: Some("ratio".into()),
                description: "Fraction of materials dropped when destroyed at 0 HP".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.collapse_drop_ratio".into(),
                value: TunableValue::Float(1.0),
                min: Some(0.0),
                max: Some(1.0),
                unit: Some("ratio".into()),
                description: "Fraction of materials dropped when collapsing from lost support".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.demolish_refund_ratio".into(),
                value: TunableValue::Float(1.0),
                min: Some(0.0),
                max: Some(1.0),
                unit: Some("ratio".into()),
                description: "Fraction of materials refunded on demolish".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.repair_full_cost_ratio".into(),
                value: TunableValue::Float(0.30),
                min: Some(0.0),
                max: Some(1.0),
                unit: Some("ratio".into()),
                description: "Material cost fraction for a full 0->100% repair".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.max_foundation_slope_deg".into(),
                value: TunableValue::Float(22.0),
                min: Some(0.0),
                max: Some(60.0),
                unit: Some("deg".into()),
                description: "Maximum terrain slope for foundations".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.stilt_max_reach_m".into(),
                value: TunableValue::Float(3.5),
                min: Some(0.5),
                max: Some(12.0),
                unit: Some("m".into()),
                description: "Maximum downward reach of stilt foundations".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "building.shelter_closure_threshold".into(),
                value: TunableValue::Float(0.75),
                min: Some(0.5),
                max: Some(1.0),
                unit: Some("ratio".into()),
                description: "Minimum closed shell ratio for shelter".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "inventory.base_carry_weight_kg".into(),
                value: TunableValue::Float(60.0),
                min: Some(5.0),
                max: Some(200.0),
                unit: Some("kg".into()),
                description: "Base player carry weight before encumbrance".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "crafting.storage_radius_m".into(),
                value: TunableValue::Float(18.0),
                min: Some(2.0),
                max: Some(100.0),
                unit: Some("m".into()),
                description: "Default crafting container draw radius".into(),
                balance_tag: "N".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "survival.hunger_death_enabled".into(),
                value: TunableValue::Bool(false),
                min: None,
                max: None,
                unit: None,
                description: "Whether hunger drains health at 0".into(),
                balance_tag: "G".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "survival.thirst_death_enabled".into(),
                value: TunableValue::Bool(false),
                min: None,
                max: None,
                unit: None,
                description: "Whether thirst drains health at 0".into(),
                balance_tag: "G".into(),
                live_editable: true,
            },
            TunableDefinition {
                id: "survival.cold_death_enabled".into(),
                value: TunableValue::Bool(false),
                min: None,
                max: None,
                unit: None,
                description: "Whether hypothermia kills on a timer".into(),
                balance_tag: "G".into(),
                live_editable: true,
            },
        ];

        let file = DefFile {
            schema_version: DEF_SCHEMA_VERSION,
            items,
            recipes,
            building_tiers,
            building_pieces,
            stations,
            loot_tables,
            skills,
            tunables,
        };
        let mut reg = Self {
            pack_id: "sample_neutral_pack".to_string(),
            reload_epoch: 1,
            loaded_files: vec!["<sample_neutral_pack>".to_string()],
            ..Default::default()
        };
        let mut errs = Vec::new();
        reg.insert_file_records("<sample_neutral_pack>", file, &mut errs);
        errs.extend(reg.validate());
        assert!(
            errs.is_empty(),
            "sample_neutral_pack must always validate cleanly: {errs:?}"
        );
        reg.base_hash = reg.deterministic_hash();
        reg
    }
}

fn get_json_path(root: &Value, path: &str) -> Option<Value> {
    let mut cur = root;
    for seg in path.split('.') {
        if let Ok(idx) = seg.parse::<usize>() {
            cur = cur.get(idx)?;
        } else {
            cur = cur.get(seg)?;
        }
    }
    Some(cur.clone())
}

fn set_json_path(root: &mut Value, path: &str, new_val: Value) -> Result<(), String> {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.is_empty() {
        return Err("empty field path".to_string());
    }
    let mut cur = root;
    for (i, seg) in segments.iter().enumerate() {
        let is_last = i + 1 == segments.len();
        if is_last {
            if let Ok(idx) = seg.parse::<usize>() {
                let arr = cur
                    .as_array_mut()
                    .ok_or_else(|| format!("segment '{seg}' requires array"))?;
                if idx >= arr.len() {
                    return Err(format!("array index {idx} out of bounds (len {})", arr.len()));
                }
                arr[idx] = new_val;
                return Ok(());
            }
            let obj = cur
                .as_object_mut()
                .ok_or_else(|| format!("segment '{seg}' requires object"))?;
            obj.insert((*seg).to_string(), new_val);
            return Ok(());
        } else if let Ok(idx) = seg.parse::<usize>() {
            cur = cur
                .as_array_mut()
                .and_then(|a| a.get_mut(idx))
                .ok_or_else(|| format!("invalid array segment '{seg}'"))?;
        } else {
            cur = cur
                .as_object_mut()
                .and_then(|o| o.get_mut(*seg))
                .ok_or_else(|| format!("unknown field segment '{seg}'"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("aether_defs_{prefix}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sample_neutral_pack_validates_and_computes_derived_costs() {
        let reg = DefRegistry::sample_neutral_pack();
        assert!(reg.validate().is_empty());
        assert_eq!(reg.building_tiers.len(), 4);

        let fnd_cost = reg.effective_piece_cost("foundation_t1").unwrap();
        assert_eq!(fnd_cost, vec![ItemStackSpec::new("plank", 5)]);

        let door_cost = reg.effective_piece_cost("door_t2").unwrap();
        assert_eq!(
            door_cost,
            vec![
                ItemStackSpec::new("fastener", 7),
                ItemStackSpec::new("iron_bar", 1),
                ItemStackSpec::new("plank", 2),
            ]
        );
    }

    #[test]
    fn broken_file_reload_preserves_previous_live_values_and_names_file_record_field() {
        let dir = temp_dir("reload_reject");
        let good_json = serde_json::to_string_pretty(&DefFile {
            schema_version: 1,
            items: vec![ItemDefinition {
                id: "plank".into(),
                display_name: "Plank".into(),
                category: ItemCategory::Resource,
                tier: 1,
                weight_kg: 4.0,
                max_stack: 10,
                spoil_rate_per_s: 0.0,
                durability_max: None,
                barter_value: 2,
                raw_material: true,
                equip_slot: None,
                mesh: None,
                icon: None,
                tags: vec![],
                stats: BTreeMap::new(),
                balance_tag: Some("N".into()),
                tunable_fields: vec!["weight_kg".into()],
            }],
            tunables: vec![TunableDefinition {
                id: "building.cell_size_m".into(),
                value: TunableValue::Float(2.5),
                min: Some(1.0),
                max: Some(10.0),
                unit: Some("m".into()),
                description: "Cell size".into(),
                balance_tag: "N".into(),
                live_editable: true,
            }],
            ..Default::default()
        })
        .unwrap();
        fs::write(dir.join("base.json"), &good_json).unwrap();

        let mut reg = DefRegistry::load_from_dir(&dir).expect("valid pack loads");
        assert!((reg.tunable_f32("building.cell_size_m", 0.0) - 2.5).abs() < 1e-6);

        // Apply a live override on plank.weight_kg and verify it survives hot reload!
        reg.set_field(DefKind::Item, "plank", "weight_kg", json!(2.25))
            .expect("live override succeeds");

        // Write a broken file referencing a non-existent item_id in a recipe.
        fs::write(
            dir.join("bad_recipes.json"),
            r#"{
                "schema_version": 1,
                "recipes": [{
                    "id": "broken_recipe",
                    "display_name": "Broken",
                    "output_item_id": "missing_item",
                    "output_count": 1,
                    "inputs": [{"item_id": "plank", "count": 1}],
                    "stations": []
                }]
            }"#,
        )
        .unwrap();

        let errs = reg.reload_from_dir(&dir).expect_err("broken reload must fail");
        assert!(errs.iter().any(|e| {
            e.file == "bad_recipes.json"
                && e.record_id == "broken_recipe"
                && e.field == "output_item_id"
        }));
        // Previous live values must remain untouched.
        assert_eq!(reg.reload_epoch, 1);
        assert!((reg.tunable_f32("building.cell_size_m", 0.0) - 2.5).abs() < 1e-6);
        assert!(reg.items.contains_key("plank"));

        // Fix file -> reload succeeds, updates base tunable, AND preserves live override on plank.weight_kg.
        fs::remove_file(dir.join("bad_recipes.json")).unwrap();
        let updated = good_json.replace("2.5", "2.75");
        fs::write(dir.join("base.json"), updated).unwrap();
        let outcome = reg.reload_from_dir(&dir).expect("fixed reload succeeds");
        assert_eq!(outcome.reload_epoch, 2);
        assert!(outcome.dropped_overrides.is_empty());
        assert!((reg.tunable_f32("building.cell_size_m", 0.0) - 2.75).abs() < 1e-6);
        assert!((reg.items["plank"].weight_kg - 2.25).abs() < 1e-6);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_field_and_explain_track_provenance_and_reject_out_of_bounds() {
        let mut reg = DefRegistry::sample_neutral_pack();
        let before = reg
            .explain(DefKind::Tunable, "building.creak_warning_s", Some("value"))
            .unwrap();
        assert_eq!(before.source, "file");
        assert_eq!(before.current_value, json!(3.5));

        // Out of bounds (> max 30.0) must fail without mutating.
        let err = reg
            .set_field(DefKind::Tunable, "building.creak_warning_s", "value", json!(99.0))
            .expect_err("out of bounds must fail");
        assert_eq!(err.field, "value");
        assert!((reg.tunable_f32("building.creak_warning_s", 0.0) - 3.5).abs() < 1e-6);

        // Valid live edit updates value and records live_override provenance.
        let after = reg
            .set_field(DefKind::Tunable, "building.creak_warning_s", "value", json!(7.5))
            .unwrap();
        assert_eq!(after.source, "live_override");
        assert_eq!(after.current_value, json!(7.5));
        assert_eq!(after.original_value, json!(3.5));
        assert!((reg.tunable_f32("building.creak_warning_s", 0.0) - 7.5).abs() < 1e-6);
    }

    #[test]
    #[ignore = "run explicitly to regenerate docs/defs/*.schema.json from Rust types"]
    fn write_docs_defs_schemas() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let schema_dir = repo_root.join("docs").join("defs");
        DefRegistry::write_schemas_to_dir(&schema_dir).expect("write schemas");
    }

    #[test]
    fn docs_defs_schemas_match_rust_types() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let schema_dir = repo_root.join("docs").join("defs");
        let generated = DefRegistry::generate_all_schemas();
        assert_eq!(generated.len(), 9);
        for (file_name, expected_val) in generated {
            let path = schema_dir.join(&file_name);
            assert!(
                path.is_file(),
                "missing generated schema file '{}'; run schema generator",
                path.display()
            );
            let disk_text = fs::read_to_string(&path).expect("read schema file");
            let disk_val: Value = serde_json::from_str(&disk_text).expect("parse disk schema");
            assert_eq!(
                disk_val, expected_val,
                "schema file '{}' is out of date with Rust types",
                path.display()
            );
        }
    }
}
