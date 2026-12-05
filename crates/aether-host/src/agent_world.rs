//! Host & MCP tools for open-world terrain, streaming, and forests (`aether.agent.v1`).
//!
//! Tools:
//! 1. `world_init_or_import`  — initialize procedural world or import 16-bit heightmap (.r16/.pgm/.png)
//! 2. `world_terrain_sculpt`  — raise, lower, flatten, smooth, or punch/restore cave holes
//! 3. `world_terrain_paint`   — paint up to 8 material layers per tile
//! 4. `world_place_spline`    — place road or river spline that carves and paints terrain
//! 5. `world_forest_scatter`  — scatter procedural forest by slope/height/layer/exclusion rules
//! 6. `world_stream_cell`     — stream 1 km cells in or out, or update multi-group windows
//! 7. `world_query_surface`   — query height, normal, slope, hole flag, layers, and physics height
//! 8. `world_tree_action`     — cut tree, advance regrowth time, add building blocker, save/load deltas

use aether_core::forest::{
    scatter_cell_trees, ExclusionKind, ExclusionZone, ForestDeltaStore, TreeInstance,
    TreeInstanceId, TreeSpeciesDef,
};
use aether_core::large_world::WorldPos;
use aether_core::open_terrain::{
    generate_test_world_heightmap_u16, OpenTerrain, SplineKind, TerrainConfig, TerrainSpline,
    MAX_TERRAIN_LAYERS,
};
use aether_core::physics_parry::ParryPhysicsWorld;
use aether_core::world_stream::{AsyncWorldStreamer, LandmarkProxy, StreamingConfig, WorldDiskStore};
use schemars::r#gen::{SchemaGenerator, SchemaSettings};
use schemars::schema::{RootSchema, Schema, SchemaObject};
use schemars::visit::{visit_schema_object, Visitor};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Heap-boxed open-world state held on `NativeAgentSession`.
/// Terrain colliders are synced directly into `NativeAgentSession.parry_world` (one physics world).
pub(crate) struct AgentWorldState {
    pub terrain: Option<OpenTerrain>,
    pub physics_tile_ids: BTreeMap<(i32, i32), u32>,
    pub species: Vec<TreeSpeciesDef>,
    pub exclusions: Vec<ExclusionZone>,
    pub cell_trees: BTreeMap<(i32, i32), Vec<TreeInstance>>,
    pub deltas: ForestDeltaStore,
    pub streamer: Option<AsyncWorldStreamer>,
    pub sim_time_s: f64,
    pub seed: u64,
}

impl AgentWorldState {
    pub(crate) fn new() -> Self {
        Self {
            terrain: None,
            physics_tile_ids: BTreeMap::new(),
            species: vec![TreeSpeciesDef::default_conifer()],
            exclusions: Vec::new(),
            cell_trees: BTreeMap::new(),
            deltas: ForestDeltaStore::new(),
            streamer: None,
            sim_time_s: 0.0,
            seed: 2026,
        }
    }

    fn clear_terrain_physics(&mut self, parry_world: &mut ParryPhysicsWorld) {
        for (_, old_id) in std::mem::take(&mut self.physics_tile_ids) {
            if parry_world.is_heightfield(old_id) {
                parry_world.remove_body(old_id);
            }
        }
    }

    fn sync_tiles_to_physics(
        &mut self,
        parry_world: &mut ParryPhysicsWorld,
        coords: &[(i32, i32)],
    ) -> Result<(), String> {
        let Some(terrain) = self.terrain.as_ref() else {
            return Ok(());
        };
        for &coord in coords {
            if let Some(old_id) = self
                .physics_tile_ids
                .remove(&coord)
                .filter(|&id| parry_world.is_heightfield(id))
            {
                parry_world.remove_body(old_id);
            }
            if terrain.tiles.contains_key(&coord) {
                let id = terrain.sync_tile_to_parry(coord, WorldPos::ZERO, parry_world)?;
                self.physics_tile_ids.insert(coord, id);
            }
        }
        Ok(())
    }
}

// ============================================================================
// Strict Schemas & Actionable Errors
// ============================================================================

struct WorldStrictVisitor;
impl Visitor for WorldStrictVisitor {
    fn visit_schema_object(&mut self, schema: &mut SchemaObject) {
        if let Some(obj) = &mut schema.object {
            if obj.additional_properties.is_none() {
                obj.additional_properties = Some(Box::new(Schema::Bool(false)));
            }
        }
        visit_schema_object(self, schema);
    }
}

fn strict_schema<T: JsonSchema>() -> RootSchema {
    let mut settings = SchemaSettings::draft07();
    settings.inline_subschemas = true;
    let gen = SchemaGenerator::new(settings);
    let mut root = gen.into_root_schema_for::<T>();
    let mut v = WorldStrictVisitor;
    v.visit_root_schema(&mut root);
    root
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldInitOrImportArgs {
    /// World name (optional, default `"open_world"`).
    name: Option<String>,
    /// World size in metres (default `8000.0`).
    world_size_m: Option<f64>,
    /// Tile size in metres (default `1000.0`).
    tile_size_m: Option<f64>,
    /// Height samples per tile (`2^k + 1`, default `65`).
    samples_per_tile: Option<u32>,
    /// Maximum height in metres (default `1500.0`).
    max_height_m: Option<f32>,
    /// Optional 16-bit heightmap file path (`.r16`, `.pgm`, or 16-bit `.png`) inside project root.
    heightmap_path: Option<String>,
    /// Width of raw `.r16` heightmap (required only for `.r16`).
    heightmap_width: Option<u32>,
    /// Height of raw `.r16` heightmap (required only for `.r16`).
    heightmap_height: Option<u32>,
    /// Big-endian flag for `.r16` (default `false`).
    big_endian: Option<bool>,
    /// Deterministic seed for procedural 16-bit heightmap generation (default `2026`).
    seed: Option<u64>,
    /// Optional directory under `evidence/world/` or `target/` to export 1 km `.acell` files & open streamer.
    export_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldTerrainSculptArgs {
    /// Operation: `"raise"`, `"lower"`, `"flatten"`, `"smooth"`, `"hole"`, `"unhole"`.
    op: String,
    /// World X coordinate in metres.
    x: f64,
    /// World Z coordinate in metres.
    z: f64,
    /// Brush radius in metres (`> 0`).
    radius_m: f64,
    /// Height delta (for raise/lower) or blend strength `0..=1` (for flatten/smooth).
    strength: Option<f32>,
    /// Target height in metres (used by `"flatten"`).
    target_height_m: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldTerrainPaintArgs {
    /// World X coordinate in metres.
    x: f64,
    /// World Z coordinate in metres.
    z: f64,
    /// Brush radius in metres (`> 0`).
    radius_m: f64,
    /// Material layer index in `0..=7`.
    layer: u8,
    /// Blend strength in `0.0..=1.0` (default `0.85`).
    strength: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldPlaceSplineArgs {
    /// Spline identifier.
    id: String,
    /// `"road"` or `"river"`.
    kind: String,
    /// Control points `[[x, y, z], ...]` (at least 2).
    points: Vec<[f64; 3]>,
    /// Core width in metres (`> 0`).
    width_m: f32,
    /// Transition bank width in metres (`>= 0`).
    bank_width_m: Option<f32>,
    /// River carve depth or road elevation offset in metres.
    depth_m: Option<f32>,
    /// Material layer index `0..=7` to paint along spline.
    paint_layer: Option<u8>,
    /// Height grading strength `0.0..=1.0` (default `1.0`).
    flatten_strength: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldForestScatterArgs {
    /// Cell coordinates `[[cx, cz], ...]` to scatter (up to 4096 unique cells, or omit for all tiles).
    cells: Option<Vec<[i32; 2]>>,
    /// Tree density per km² (default `100000.0`).
    density_per_km2: Option<f32>,
    /// Minimum altitude in metres.
    min_height_m: Option<f32>,
    /// Maximum altitude in metres.
    max_height_m: Option<f32>,
    /// Maximum slope in degrees.
    max_slope_deg: Option<f32>,
    /// Allowed terrain layer bitmask (`0..=255`, default `6` = layers 1 & 2).
    allowed_layers_mask: Option<u8>,
    /// Regrowth time in simulation seconds (default `600.0`).
    regrow_duration_s: Option<f64>,
    /// Regrowth block radius near buildings in metres (clamped to 0..=500, default `6.0`).
    regrow_block_radius_m: Option<f32>,
    /// Optional circular exclusion zones `[[x, z, radius_m], ...]`.
    exclusion_circles: Option<Vec<[f64; 3]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldStreamCellArgs {
    /// Action: `"stream_in"`, `"stream_out"`, `"update_focus"`, `"status"`.
    action: String,
    /// Cell X coordinate (for `stream_in` / `stream_out`).
    cell_x: Option<i32>,
    /// Cell Z coordinate (for `stream_in` / `stream_out`).
    cell_z: Option<i32>,
    /// Focus positions `[[x, y, z], ...]` for 1..N separated player groups (for `update_focus`).
    focus_positions: Option<Vec<[f64; 3]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldQuerySurfaceArgs {
    /// World X coordinate in metres.
    x: f64,
    /// World Z coordinate in metres.
    z: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct WorldTreeActionArgs {
    /// Action: `"cut"`, `"advance_time"`, `"add_building_blocker"`, `"remove_building_blocker"`, `"save_deltas"`, `"load_deltas"`, `"inspect"`.
    action: String,
    /// World X coordinate (for `cut` / `add_building_blocker`).
    x: Option<f64>,
    /// World Z coordinate (for `cut` / `add_building_blocker`).
    z: Option<f64>,
    /// Search or blocker radius in metres.
    radius_m: Option<f64>,
    /// Optional explicit tree ID `[cell_x, cell_z, local_idx]` for `inspect` / `cut`.
    tree_id: Option<[i64; 3]>,
    /// Seconds to advance simulation clock (for `advance_time`).
    delta_seconds: Option<f64>,
    /// Blocker ID (for `add_building_blocker` / `remove_building_blocker`).
    blocker_id: Option<String>,
    /// File path under `evidence/world/` or `target/` ending with `.json` (for `save_deltas` / `load_deltas`).
    path: Option<String>,
}

pub(crate) const WORLD_TOOL_NAMES: &[&str] = &[
    "world_init_or_import",
    "world_terrain_sculpt",
    "world_terrain_paint",
    "world_place_spline",
    "world_forest_scatter",
    "world_stream_cell",
    "world_query_surface",
    "world_tree_action",
];

pub(crate) fn register_world_tools_schemas(
    push: &mut impl FnMut(&'static str, &'static str, RootSchema),
) {
    push(
        "world_init_or_import",
        "Initialize a streamed open-world heightfield terrain or import a 16-bit heightmap (.r16/.pgm/.png) and optionally export 1 km cells to disk.",
        strict_schema::<WorldInitOrImportArgs>(),
    );
    push(
        "world_terrain_sculpt",
        "Sculpt open-world terrain (raise, lower, flatten, smooth, or punch/restore cave holes) and sync matching Parry3D heightfield collision.",
        strict_schema::<WorldTerrainSculptArgs>(),
    );
    push(
        "world_terrain_paint",
        "Paint one of up to 8 terrain material layers onto tiles within a brush radius.",
        strict_schema::<WorldTerrainPaintArgs>(),
    );
    push(
        "world_place_spline",
        "Place a road or river spline that grades/carves terrain height and paints a material layer.",
        strict_schema::<WorldPlaceSplineArgs>(),
    );
    push(
        "world_forest_scatter",
        "Procedurally scatter 100k+ trees/km2 by slope, height, layer mask, and exclusion zones.",
        strict_schema::<WorldForestScatterArgs>(),
    );
    push(
        "world_stream_cell",
        "Stream 1 km open-world cells in or out from disk, or update multi-group streaming windows.",
        strict_schema::<WorldStreamCellArgs>(),
    );
    push(
        "world_query_surface",
        "Query exact terrain height, normal, slope, cave hole flag, 8-layer material weights, and Parry3D heightfield raycast at (x, z).",
        strict_schema::<WorldQuerySurfaceArgs>(),
    );
    push(
        "world_tree_action",
        "Cut a tree to a stump, advance regrowth simulation time, add/remove building blockers, inspect tree stage, or save/load sparse forest deltas.",
        strict_schema::<WorldTreeActionArgs>(),
    );
}

/// Single dispatch entry point so `app.rs` needs only one hook for all open-world tools.
pub(crate) fn try_dispatch_world_tool(
    state: &mut AgentWorldState,
    parry_world: &mut ParryPhysicsWorld,
    tool: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    match tool {
        "world_init_or_import" => Some(world_init_or_import_cmd(state, parry_world, args)),
        "world_terrain_sculpt" => Some(world_terrain_sculpt_cmd(state, parry_world, args)),
        "world_terrain_paint" => Some(world_terrain_paint_cmd(state, args)),
        "world_place_spline" => Some(world_place_spline_cmd(state, parry_world, args)),
        "world_forest_scatter" => Some(world_forest_scatter_cmd(state, args)),
        "world_stream_cell" => Some(world_stream_cell_cmd(state, args)),
        "world_query_surface" => Some(world_query_surface_cmd(state, parry_world, args)),
        "world_tree_action" => Some(world_tree_action_cmd(state, args)),
        _ => None,
    }
}

fn world_tool_example(tool: &str) -> &'static str {
    match tool {
        "world_init_or_import" => {
            r#"{"world_size_m": 2000.0, "tile_size_m": 1000.0, "samples_per_tile": 65, "max_height_m": 1500.0}"#
        }
        "world_terrain_sculpt" => {
            r#"{"op": "raise", "x": 500.0, "z": 500.0, "radius_m": 60.0, "strength": 20.0}"#
        }
        "world_terrain_paint" => {
            r#"{"x": 500.0, "z": 500.0, "radius_m": 40.0, "layer": 6, "strength": 1.0}"#
        }
        "world_place_spline" => {
            r#"{"id": "river_1", "kind": "river", "points": [[200,0,500],[800,0,500]], "width_m": 18.0, "depth_m": 4.0}"#
        }
        "world_forest_scatter" => {
            r#"{"cells": [[0, 0]], "density_per_km2": 100000.0}"#
        }
        "world_stream_cell" => {
            r#"{"action": "stream_in", "cell_x": 0, "cell_z": 0}"#
        }
        "world_query_surface" => r#"{"x": 500.0, "z": 500.0}"#,
        "world_tree_action" => {
            r#"{"action": "cut", "x": 500.0, "z": 500.0, "radius_m": 25.0}"#
        }
        _ => r#"{}"#,
    }
}

pub(crate) fn format_world_validation_error(tool: &str, err: String) -> Option<String> {
    if !WORLD_TOOL_NAMES.contains(&tool) {
        return None;
    }
    Some(format!("{err}. Example: {}", world_tool_example(tool)))
}

fn world_err(tool: &str, field: &str, detail: &str) -> String {
    format!(
        "tool '{tool}' invalid '{field}': {detail}. Example: {}",
        world_tool_example(tool)
    )
}

// ============================================================================
// Path Sandboxing (reuses find_project_root; writes strictly under evidence/world/ or target/)
// ============================================================================

fn normalize_lexical(p: &Path) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Prefix(pre) => out.push(pre.as_os_str()),
            Component::RootDir => out.push(c.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err("path traverses above root".to_string());
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    Ok(out)
}

fn resolve_world_path(raw: &str, field: &str, tool: &str, write: bool, required_ext: Option<&str>) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.starts_with(r"\\") {
        return Err(world_err(tool, field, "path must be a non-empty project-relative path"));
    }
    let cwd = std::env::current_dir().map_err(|e| world_err(tool, field, &format!("cwd error: {e}")))?;
    let env_root = std::env::var("AETHER_PROJECT_ROOT").ok();
    let root = crate::agent_eyes::find_project_root(env_root.as_deref(), &cwd)
        .map_err(|e| world_err(tool, field, &e))?;
    let candidate = Path::new(trimmed);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let normalized = normalize_lexical(&joined).map_err(|e| world_err(tool, field, &e))?;
    if !normalized.starts_with(&root) {
        return Err(world_err(tool, field, "path escapes project root"));
    }
    if write {
        let allow_ev = normalize_lexical(&root.join("evidence/world")).unwrap_or_else(|_| root.join("evidence/world"));
        let allow_tgt = normalize_lexical(&root.join("target")).unwrap_or_else(|_| root.join("target"));
        if !normalized.starts_with(&allow_ev) && !normalized.starts_with(&allow_tgt) {
            return Err(world_err(
                tool,
                field,
                "write path must stay under 'evidence/world/' or 'target/'",
            ));
        }
    }
    if let Some(ext) = required_ext {
        let actual = normalized
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if actual.as_deref() != Some(ext) {
            return Err(world_err(
                tool,
                field,
                &format!("expected '.{ext}' file extension"),
            ));
        }
    }
    Ok(normalized)
}

fn decode_png16_heightmap(bytes: &[u8]) -> Result<(Vec<u16>, u32, u32), String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::IDENTITY);
    let mut reader = dec.read_info().map_err(|e| format!("invalid PNG heightmap: {e}"))?;
    let mut raw = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut raw).map_err(|e| format!("decode PNG heightmap: {e}"))?;
    let w = info.width;
    let h = info.height;
    let px = (w as usize) * (h as usize);
    let mut samples = Vec::with_capacity(px);
    match (info.bit_depth, info.color_type) {
        (png::BitDepth::Sixteen, png::ColorType::Grayscale) => {
            let (chunks, _) = raw[..px * 2].as_chunks::<2>();
            for &[hi, lo] in chunks {
                samples.push(u16::from_be_bytes([hi, lo]));
            }
        }
        (png::BitDepth::Eight, png::ColorType::Grayscale) => {
            for &v in &raw[..px] {
                samples.push(u16::from(v) * 257);
            }
        }
        (png::BitDepth::Sixteen, png::ColorType::Rgb) => {
            let (chunks, _) = raw[..px * 6].as_chunks::<6>();
            for c in chunks {
                samples.push(u16::from_be_bytes([c[0], c[1]]));
            }
        }
        (png::BitDepth::Sixteen, png::ColorType::Rgba) => {
            let (chunks, _) = raw[..px * 8].as_chunks::<8>();
            for c in chunks {
                samples.push(u16::from_be_bytes([c[0], c[1]]));
            }
        }
        other => {
            return Err(format!(
                "unsupported PNG heightmap format {other:?} (expected 16-bit or 8-bit grayscale)"
            ));
        }
    }
    Ok((samples, w, h))
}

// ============================================================================
// Tool Handlers
// ============================================================================

pub(crate) fn world_init_or_import_cmd(
    state: &mut AgentWorldState,
    parry_world: &mut ParryPhysicsWorld,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_init_or_import";
    let parsed: WorldInitOrImportArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;

    let mut cfg = TerrainConfig::default();
    if let Some(ws) = parsed.world_size_m {
        cfg.world_size_m = ws;
    }
    if let Some(ts) = parsed.tile_size_m {
        cfg.tile_size_m = ts;
    }
    if let Some(spt) = parsed.samples_per_tile {
        cfg.samples_per_tile = spt;
    }
    if let Some(mh) = parsed.max_height_m {
        cfg.max_height_m = mh;
    }
    cfg.validate().map_err(|e| world_err(TOOL, "config", &e))?;

    let seed = parsed.seed.unwrap_or(2026);
    state.seed = seed;

    let terrain = if let Some(hm_raw) = parsed.heightmap_path.as_deref() {
        let hm_path = resolve_world_path(hm_raw, "heightmap_path", TOOL, false, None)?;
        let bytes = fs::read(&hm_path)
            .map_err(|e| world_err(TOOL, "heightmap_path", &format!("read failed: {e}")))?;
        let ext = hm_path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if ext == "png" || bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let (samples, w, h) = decode_png16_heightmap(&bytes)
                .map_err(|e| world_err(TOOL, "heightmap_path", &e))?;
            OpenTerrain::from_heightmap_u16(&samples, w, h, cfg)
                .map_err(|e| world_err(TOOL, "heightmap_path", &e))?
        } else if ext == "pgm" || bytes.starts_with(b"P5") {
            OpenTerrain::import_heightmap_pgm16(&bytes, cfg)
                .map_err(|e| world_err(TOOL, "heightmap_path", &e))?
        } else {
            let w = parsed
                .heightmap_width
                .ok_or_else(|| world_err(TOOL, "heightmap_width", "required for raw .r16 import"))?;
            let h = parsed
                .heightmap_height
                .ok_or_else(|| world_err(TOOL, "heightmap_height", "required for raw .r16 import"))?;
            OpenTerrain::import_heightmap_r16(&bytes, w, h, parsed.big_endian.unwrap_or(false), cfg)
                .map_err(|e| world_err(TOOL, "heightmap_path", &e))?
        }
    } else {
        let hm_res = ((cfg.tiles_per_axis() as u32) * 16 + 1).clamp(33, 257);
        let hm = generate_test_world_heightmap_u16(hm_res, hm_res, seed, cfg.max_height_m);
        OpenTerrain::from_heightmap_u16(&hm, hm_res, hm_res, cfg)
            .map_err(|e| world_err(TOOL, "config", &e))?
    };

    let tile_coords: Vec<(i32, i32)> = terrain.tiles.keys().copied().collect();
    let tile_count = tile_coords.len();
    let world_size_m = terrain.config.world_size_m;
    let max_height_m = terrain.config.max_height_m;

    let exported_dir_rel = if let Some(exp_raw) = parsed.export_dir.as_deref() {
        let exp_dir = resolve_world_path(exp_raw, "export_dir", TOOL, true, None)?;
        let store = WorldDiskStore::new(&exp_dir);
        let name = parsed.name.as_deref().unwrap_or("open_world");
        let lx = (world_size_m * 0.22).min(world_size_m - 100.0).max(100.0);
        let lz = (world_size_m * 0.16).min(world_size_m - 100.0).max(100.0);
        let lcell = terrain.config.coord_for_world(lx, lz);
        let landmarks = vec![LandmarkProxy {
            id: "west_survey_mast".into(),
            cell: lcell,
            base_pos: WorldPos::new(lx, f64::from(terrain.height_at(lx, lz)), lz),
            radius_m: 18.0,
            height_m: 140.0,
            color: [0.82, 0.85, 0.88],
            visible_distance_m: 10_000.0,
        }];
        store
            .export_world(
                name,
                seed,
                &terrain,
                StreamingConfig::default(),
                state.species.clone(),
                tile_coords.clone(),
                state.exclusions.clone(),
                landmarks,
            )
            .map_err(|e| world_err(TOOL, "export_dir", &e))?;
        state.streamer = Some(
            AsyncWorldStreamer::open(&exp_dir).map_err(|e| world_err(TOOL, "export_dir", &e))?,
        );
        Some(crate::agent_eyes::relative_display_path(&exp_dir))
    } else {
        state.streamer = None;
        None
    };

    // Init has no query position. Warm the nine tiles nearest the physics origin.
    let tile_center_distance_sq = |coord| {
        let (x, z) = terrain.config.tile_origin_world(coord);
        let half_tile = terrain.config.tile_size_m * 0.5;
        (x + half_tile).powi(2) + (z + half_tile).powi(2)
    };
    let mut init_sync = tile_coords;
    init_sync.sort_by(|&a, &b| tile_center_distance_sq(a).total_cmp(&tile_center_distance_sq(b)));
    init_sync.truncate(9);

    state.terrain = Some(terrain);
    state.clear_terrain_physics(parry_world);
    state.cell_trees.clear();
    state.sync_tiles_to_physics(parry_world, &init_sync)?;

    Ok(json!({
        "ok": true,
        "tile_count": tile_count,
        "world_size_m": world_size_m,
        "max_height_m": max_height_m,
        "physics_tiles_synced": init_sync.len(),
        "export_dir": exported_dir_rel,
    }))
}

pub(crate) fn world_terrain_sculpt_cmd(
    state: &mut AgentWorldState,
    parry_world: &mut ParryPhysicsWorld,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_terrain_sculpt";
    let parsed: WorldTerrainSculptArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;
    let Some(terrain) = state.terrain.as_mut() else {
        return Err(world_err(TOOL, "world", "call world_init_or_import first"));
    };

    let (touched, hole_quads) = match parsed.op.as_str() {
        "raise" => (
            terrain
                .sculpt_raise(parsed.x, parsed.z, parsed.radius_m, parsed.strength.unwrap_or(10.0).abs())
                .map_err(|e| world_err(TOOL, "op", &e))?,
            0usize,
        ),
        "lower" => (
            terrain
                .sculpt_raise(parsed.x, parsed.z, parsed.radius_m, -parsed.strength.unwrap_or(10.0).abs())
                .map_err(|e| world_err(TOOL, "op", &e))?,
            0usize,
        ),
        "flatten" => (
            terrain
                .sculpt_flatten(
                    parsed.x,
                    parsed.z,
                    parsed.radius_m,
                    parsed.target_height_m.unwrap_or_else(|| terrain.height_at(parsed.x, parsed.z)),
                    parsed.strength.unwrap_or(1.0),
                )
                .map_err(|e| world_err(TOOL, "op", &e))?,
            0usize,
        ),
        "smooth" => (
            terrain
                .sculpt_smooth(parsed.x, parsed.z, parsed.radius_m, parsed.strength.unwrap_or(0.5))
                .map_err(|e| world_err(TOOL, "op", &e))?,
            0usize,
        ),
        "hole" => terrain
            .set_hole_circle(parsed.x, parsed.z, parsed.radius_m, true)
            .map_err(|e| world_err(TOOL, "op", &e))?,
        "unhole" => terrain
            .set_hole_circle(parsed.x, parsed.z, parsed.radius_m, false)
            .map_err(|e| world_err(TOOL, "op", &e))?,
        other => {
            return Err(world_err(
                TOOL,
                "op",
                &format!("unknown sculpt op '{other}' (expected raise|lower|flatten|smooth|hole|unhole)"),
            ));
        }
    };

    state.sync_tiles_to_physics(parry_world, &touched)?;
    let sample = state
        .terrain
        .as_ref()
        .expect("terrain")
        .query_surface(parsed.x, parsed.z);

    Ok(json!({
        "ok": true,
        "op": parsed.op,
        "touched_tiles": touched,
        "modified_hole_quads": hole_quads,
        "center_height_m": sample.height_m,
        "center_is_hole": sample.is_hole,
    }))
}

pub(crate) fn world_terrain_paint_cmd(
    state: &mut AgentWorldState,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_terrain_paint";
    let parsed: WorldTerrainPaintArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;
    let Some(terrain) = state.terrain.as_mut() else {
        return Err(world_err(TOOL, "world", "call world_init_or_import first"));
    };
    if usize::from(parsed.layer) >= MAX_TERRAIN_LAYERS {
        return Err(world_err(TOOL, "layer", "layer must be in 0..=7"));
    }
    let touched = terrain
        .paint_layer(parsed.x, parsed.z, parsed.radius_m, parsed.layer, parsed.strength.unwrap_or(0.85))
        .map_err(|e| world_err(TOOL, "paint", &e))?;
    let sample = terrain.query_surface(parsed.x, parsed.z);
    Ok(json!({
        "ok": true,
        "touched_tiles": touched,
        "dominant_layer": sample.dominant_layer,
        "dominant_layer_name": sample.dominant_layer_name,
        "layer_weights": sample.layer_weights,
    }))
}

pub(crate) fn world_place_spline_cmd(
    state: &mut AgentWorldState,
    parry_world: &mut ParryPhysicsWorld,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_place_spline";
    let parsed: WorldPlaceSplineArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;
    let Some(terrain) = state.terrain.as_mut() else {
        return Err(world_err(TOOL, "world", "call world_init_or_import first"));
    };
    let kind = match parsed.kind.as_str() {
        "road" => SplineKind::Road,
        "river" => SplineKind::River,
        other => {
            return Err(world_err(TOOL, "kind", &format!("expected 'road' or 'river', got '{other}'")));
        }
    };
    let default_layer = match kind {
        SplineKind::Road => 6u8,
        SplineKind::River => 7u8,
    };
    let spline = TerrainSpline {
        id: parsed.id.clone(),
        kind,
        points: parsed.points,
        width_m: parsed.width_m,
        bank_width_m: parsed.bank_width_m.unwrap_or(parsed.width_m * 0.6),
        depth_m: parsed.depth_m.unwrap_or(if kind == SplineKind::River { 4.0 } else { 0.0 }),
        paint_layer: parsed.paint_layer.unwrap_or(default_layer),
        flatten_strength: parsed.flatten_strength.unwrap_or(1.0),
    };
    let touched = terrain
        .apply_spline(spline)
        .map_err(|e| world_err(TOOL, "spline", &e))?;
    state.sync_tiles_to_physics(parry_world, &touched)?;
    Ok(json!({
        "ok": true,
        "id": parsed.id,
        "kind": parsed.kind,
        "touched_tiles": touched,
    }))
}

pub(crate) fn world_forest_scatter_cmd(
    state: &mut AgentWorldState,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_forest_scatter";
    let parsed: WorldForestScatterArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;
    let Some(terrain) = state.terrain.as_ref() else {
        return Err(world_err(TOOL, "world", "call world_init_or_import first"));
    };

    let mut sp = TreeSpeciesDef::default_conifer();
    if let Some(d) = parsed.density_per_km2 {
        if !d.is_finite() || d < 0.0 || d > 250_000.0 {
            return Err(world_err(TOOL, "density_per_km2", "must be in 0..=250000"));
        }
        sp.density_per_km2 = d;
    }
    if let Some(v) = parsed.min_height_m {
        sp.min_height_m = v;
    }
    if let Some(v) = parsed.max_height_m {
        sp.max_height_m = v;
    }
    if let Some(v) = parsed.max_slope_deg {
        sp.max_slope_deg = v;
    }
    if let Some(m) = parsed.allowed_layers_mask {
        sp.allowed_layers_mask = m;
    }
    if let Some(r) = parsed.regrow_duration_s {
        if !r.is_finite() || r <= 0.0 {
            return Err(world_err(TOOL, "regrow_duration_s", "must be > 0"));
        }
        sp.regrow_duration_s = r;
    }
    if let Some(rb) = parsed.regrow_block_radius_m {
        sp.regrow_block_radius_m = rb.clamp(0.0, 500.0);
    }
    let species = vec![sp];

    let next_exclusions = if let Some(circles) = parsed.exclusion_circles {
        const MAX_EXCLUSION_CIRCLES: usize = 64;
        if circles.len() > MAX_EXCLUSION_CIRCLES {
            return Err(world_err(
                TOOL,
                "exclusion_circles",
                &format!(
                    "exclusion_circles count ({}) exceeds maximum {MAX_EXCLUSION_CIRCLES}",
                    circles.len()
                ),
            ));
        }
        let mut next_exclusions = Vec::with_capacity(circles.len());
        for (i, c) in circles.into_iter().enumerate() {
            if !c[0].is_finite() || !c[1].is_finite() || !c[2].is_finite() || c[2] < 0.0 || c[2] > 2_000.0 {
                return Err(world_err(
                    TOOL,
                    "exclusion_circles",
                    "each exclusion circle requires finite [x, z, radius_m] with radius_m in 0..=2000",
                ));
            }
            next_exclusions.push(ExclusionZone {
                id: format!("ex_{i}"),
                center: WorldPos::new(c[0], 0.0, c[1]),
                radius_m: c[2] as f32,
                kind: ExclusionKind::Clearing,
            });
        }
        Some(next_exclusions)
    } else {
        None
    };
    let exclusions = next_exclusions.as_deref().unwrap_or(&state.exclusions);

    let targets: BTreeSet<(i32, i32)> = match parsed.cells {
        Some(list) => {
            const MAX_SCATTER_CELLS: usize = 4096;
            let mut cells = BTreeSet::new();
            for [x, z] in list {
                cells.insert((x, z));
                if cells.len() > MAX_SCATTER_CELLS {
                    return Err(world_err(
                        TOOL,
                        "cells",
                        &format!("unique cell count exceeds maximum {MAX_SCATTER_CELLS}"),
                    ));
                }
            }
            cells
        }
        None => terrain.tiles.keys().copied().collect(),
    };

    const MAX_TOTAL_TREES: usize = 2_000_000;
    let existing_other_trees: usize = state
        .cell_trees
        .iter()
        .filter(|(c, _)| !targets.contains(c))
        .map(|(_, v)| v.len())
        .sum();
    let mut total_trees = 0usize;
    let mut per_cell = serde_json::Map::new();
    let mut staged: Vec<((i32, i32), Vec<TreeInstance>)> = Vec::with_capacity(targets.len());
    for coord in targets {
        if let Some(tile) = terrain.tiles.get(&coord) {
            let trees = scatter_cell_trees(
                tile,
                &terrain.config,
                &species,
                exclusions,
                state.seed,
                Some(&state.deltas),
                state.sim_time_s,
            );
            total_trees = total_trees.saturating_add(trees.len());
            if existing_other_trees.saturating_add(total_trees) > MAX_TOTAL_TREES {
                return Err(world_err(
                    TOOL,
                    "density_per_km2",
                    &format!(
                        "total scattered trees ({}) exceeds maximum {MAX_TOTAL_TREES}",
                        existing_other_trees.saturating_add(total_trees)
                    ),
                ));
            }
            per_cell.insert(format!("{}_{}", coord.0, coord.1), json!(trees.len()));
            staged.push((coord, trees));
        }
    }
    state.species = species;
    if let Some(exclusions) = next_exclusions {
        state.exclusions = exclusions;
    }
    for (coord, trees) in staged {
        state.cell_trees.insert(coord, trees);
    }

    Ok(json!({
        "ok": true,
        "total_trees": total_trees,
        "sparse_delta_count": state.deltas.delta_count(),
        "per_cell": per_cell,
    }))
}

pub(crate) fn world_stream_cell_cmd(
    state: &mut AgentWorldState,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_stream_cell";
    let parsed: WorldStreamCellArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;
    let Some(streamer) = state.streamer.as_mut() else {
        return Err(world_err(
            TOOL,
            "streamer",
            "initialize world with export_dir in world_init_or_import first",
        ));
    };

    match parsed.action.as_str() {
        "stream_in" => {
            let cx = parsed.cell_x.ok_or_else(|| world_err(TOOL, "cell_x", "required"))?;
            let cz = parsed.cell_z.ok_or_else(|| world_err(TOOL, "cell_z", "required"))?;
            let sec = streamer
                .force_load_cell((cx, cz), Some(&state.deltas), state.sim_time_s)
                .map_err(|e| world_err(TOOL, "cell", &e))?;
            Ok(json!({
                "ok": true,
                "action": "stream_in",
                "cell": [cx, cz],
                "disk_load_ms": sec.disk_load_ms,
                "scatter_ms": sec.scatter_ms,
                "disk_bytes": sec.disk_bytes,
                "memory_bytes": sec.memory_bytes,
                "tree_count": sec.trees.len(),
                "loaded_cells_count": streamer.loaded.len(),
            }))
        }
        "stream_out" => {
            let cx = parsed.cell_x.ok_or_else(|| world_err(TOOL, "cell_x", "required"))?;
            let cz = parsed.cell_z.ok_or_else(|| world_err(TOOL, "cell_z", "required"))?;
            let removed = streamer.force_unload_cell((cx, cz));
            Ok(json!({
                "ok": true,
                "action": "stream_out",
                "cell": [cx, cz],
                "unloaded": removed,
                "loaded_cells_count": streamer.loaded.len(),
            }))
        }
        "update_focus" => {
            let raw_pos = parsed
                .focus_positions
                .ok_or_else(|| world_err(TOOL, "focus_positions", "required for update_focus"))?;
            let foci: Vec<WorldPos> = raw_pos.into_iter().map(WorldPos).collect();
            let stats = streamer.update(&foci, Some(&state.deltas), state.sim_time_s);
            Ok(json!({
                "ok": true,
                "action": "update_focus",
                "stats": stats,
            }))
        }
        "status" => {
            let loaded: Vec<[i32; 2]> = streamer.loaded.keys().map(|&(x, z)| [x, z]).collect();
            Ok(json!({
                "ok": true,
                "action": "status",
                "loaded_cells": loaded,
                "loaded_cells_count": loaded.len(),
                "max_integrate_ms_seen": streamer.max_integrate_ms_seen,
            }))
        }
        other => Err(world_err(
            TOOL,
            "action",
            &format!("unknown action '{other}' (expected stream_in|stream_out|update_focus|status)"),
        )),
    }
}

pub(crate) fn world_query_surface_cmd(
    state: &mut AgentWorldState,
    parry_world: &mut ParryPhysicsWorld,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_query_surface";
    let parsed: WorldQuerySurfaceArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;
    if !parsed.x.is_finite() || !parsed.z.is_finite() {
        return Err(world_err(TOOL, "x/z", "coordinates must be finite"));
    }
    let Some(terrain) = state.terrain.as_ref() else {
        return Err(world_err(TOOL, "world", "call world_init_or_import first"));
    };
    let sample = terrain.query_surface(parsed.x, parsed.z);
    if state
        .physics_tile_ids
        .get(&sample.tile)
        .is_none_or(|&id| !parry_world.is_heightfield(id))
    {
        let _ = state.sync_tiles_to_physics(parry_world, &[sample.tile]);
    }
    let ray_y = parry_world
        .raycast(
            [parsed.x as f32, sample.height_m + 500.0, parsed.z as f32],
            [0.0, -1.0, 0.0],
            2_500.0,
        )
        .ok()
        .flatten()
        .map(|h| h.point[1]);

    Ok(json!({
        "ok": true,
        "surface": sample,
        "physics_raycast_y": ray_y,
    }))
}

pub(crate) fn world_tree_action_cmd(
    state: &mut AgentWorldState,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "world_tree_action";
    let parsed: WorldTreeActionArgs =
        serde_json::from_value(args.clone()).map_err(|e| world_err(TOOL, "args", &e.to_string()))?;

    match parsed.action.as_str() {
        "cut" => {
            let cut_id = if let Some([cx_raw, cz_raw, local_raw]) = parsed.tree_id {
                let cx = i32::try_from(cx_raw)
                    .map_err(|_| world_err(TOOL, "tree_id", "cell_x out of i32 range"))?;
                let cz = i32::try_from(cz_raw)
                    .map_err(|_| world_err(TOOL, "tree_id", "cell_z out of i32 range"))?;
                let local_idx = u32::try_from(local_raw)
                    .map_err(|_| world_err(TOOL, "tree_id", "local_idx out of u32 range"))?;
                let target_id = TreeInstanceId {
                    cell_x: cx,
                    cell_z: cz,
                    local_idx,
                };
                let trees = state.cell_trees.get_mut(&(cx, cz)).ok_or_else(|| {
                    world_err(TOOL, "tree_id", &format!("cell ({cx}, {cz}) has no scattered trees"))
                })?;
                let Some(t) = trees
                    .iter_mut()
                    .find(|t| t.id == target_id && t.stage == aether_core::forest::TreeStage::Intact)
                else {
                    return Err(world_err(
                        TOOL,
                        "tree_id",
                        "specified tree_id not found or already cut",
                    ));
                };
                let sp = state
                    .species
                    .get(t.species_idx as usize)
                    .cloned()
                    .unwrap_or_else(TreeSpeciesDef::default_conifer);
                state.deltas.cut_tree(t.id, t.pos, &sp, state.sim_time_s);
                t.stage = aether_core::forest::TreeStage::Stump;
                t.growth_t = 0.0;
                Some(t.id)
            } else {
                let x = parsed.x.ok_or_else(|| world_err(TOOL, "x", "required for cut when tree_id is omitted"))?;
                let z = parsed.z.ok_or_else(|| world_err(TOOL, "z", "required for cut when tree_id is omitted"))?;
                let radius = parsed.radius_m.unwrap_or(25.0);
                if !x.is_finite() || !z.is_finite() || !radius.is_finite() || radius <= 0.0 || radius > 2_000.0 {
                    return Err(world_err(TOOL, "radius_m", "x, z must be finite and radius_m in (0, 2000]"));
                }
                let target_pos = WorldPos::new(x, 0.0, z);
                // Find the truly nearest intact tree across ALL loaded cells.
                let mut best: Option<((i32, i32), usize, f64)> = None;
                let max_d2 = radius * radius;
                for (&coord, trees) in &state.cell_trees {
                    for (idx, t) in trees.iter().enumerate() {
                        if t.stage != aether_core::forest::TreeStage::Intact {
                            continue;
                        }
                        let dx = t.pos.0[0] - target_pos.0[0];
                        let dz = t.pos.0[2] - target_pos.0[2];
                        let d2 = dx * dx + dz * dz;
                        if d2 <= max_d2 && best.is_none_or(|b| d2 < b.2) {
                            best = Some((coord, idx, d2));
                        }
                    }
                }
                if let Some((coord, idx, _)) = best {
                    let trees = state.cell_trees.get_mut(&coord).unwrap();
                    let t = &mut trees[idx];
                    let sp = state
                        .species
                        .get(t.species_idx as usize)
                        .cloned()
                        .unwrap_or_else(TreeSpeciesDef::default_conifer);
                    state.deltas.cut_tree(t.id, t.pos, &sp, state.sim_time_s);
                    t.stage = aether_core::forest::TreeStage::Stump;
                    t.growth_t = 0.0;
                    Some(t.id)
                } else {
                    None
                }
            };
            let Some(id) = cut_id else {
                return Err(world_err(
                    TOOL,
                    "x/z",
                    "no intact tree found within radius_m (run world_forest_scatter first)",
                ));
            };
            Ok(json!({
                "ok": true,
                "action": "cut",
                "tree_id": [id.cell_x, id.cell_z, id.local_idx],
                "stage": state.deltas.evaluate_stage(id, state.sim_time_s).0,
                "sparse_delta_count": state.deltas.delta_count(),
            }))
        }
        "advance_time" => {
            let dt = parsed.delta_seconds.unwrap_or(0.0);
            if !dt.is_finite() || dt < 0.0 {
                return Err(world_err(TOOL, "delta_seconds", "must be finite and >= 0"));
            }
            state.sim_time_s += dt;
            let regrown = state.deltas.tick_regrowth(state.sim_time_s);
            for trees in state.cell_trees.values_mut() {
                state.deltas.apply_to_instances(trees, state.sim_time_s);
            }
            Ok(json!({
                "ok": true,
                "action": "advance_time",
                "sim_time_s": state.sim_time_s,
                "regrown_count": regrown,
                "sparse_delta_count": state.deltas.delta_count(),
            }))
        }
        "add_building_blocker" => {
            let id = parsed
                .blocker_id
                .unwrap_or_else(|| format!("building_{}", state.deltas.building_blockers.len() + 1));
            let x = parsed.x.ok_or_else(|| world_err(TOOL, "x", "required"))?;
            let z = parsed.z.ok_or_else(|| world_err(TOOL, "z", "required"))?;
            let radius = parsed.radius_m.unwrap_or(5.0) as f32;
            state
                .deltas
                .add_building_blocker(id.clone(), WorldPos::new(x, 0.0, z), radius)
                .map_err(|e| world_err(TOOL, "radius_m", &e))?;
            Ok(json!({
                "ok": true,
                "action": "add_building_blocker",
                "blocker_id": id,
                "blocker_count": state.deltas.building_blockers.len(),
            }))
        }
        "remove_building_blocker" => {
            let id = parsed
                .blocker_id
                .ok_or_else(|| world_err(TOOL, "blocker_id", "required"))?;
            let removed = state.deltas.remove_building_blocker(&id);
            Ok(json!({
                "ok": true,
                "action": "remove_building_blocker",
                "removed": removed,
                "blocker_count": state.deltas.building_blockers.len(),
            }))
        }
        "save_deltas" => {
            let raw = parsed.path.as_deref().ok_or_else(|| world_err(TOOL, "path", "required"))?;
            let path = resolve_world_path(raw, "path", TOOL, true, Some("json"))?;
            let bytes = state
                .deltas
                .save_json(&path)
                .map_err(|e| world_err(TOOL, "path", &e))?;
            Ok(json!({
                "ok": true,
                "action": "save_deltas",
                "path": crate::agent_eyes::relative_display_path(&path),
                "bytes": bytes,
                "sparse_delta_count": state.deltas.delta_count(),
            }))
        }
        "load_deltas" => {
            let raw = parsed.path.as_deref().ok_or_else(|| world_err(TOOL, "path", "required"))?;
            let path = resolve_world_path(raw, "path", TOOL, false, Some("json"))?;
            state.deltas = ForestDeltaStore::load_json(&path)
                .map_err(|e| world_err(TOOL, "path", &e))?;
            for trees in state.cell_trees.values_mut() {
                state.deltas.apply_to_instances(trees, state.sim_time_s);
            }
            Ok(json!({
                "ok": true,
                "action": "load_deltas",
                "sparse_delta_count": state.deltas.delta_count(),
                "blocker_count": state.deltas.building_blockers.len(),
            }))
        }
        "inspect" => {
            let tid_raw = parsed
                .tree_id
                .ok_or_else(|| world_err(TOOL, "tree_id", "required [cell_x, cell_z, local_idx]"))?;
            let tid = TreeInstanceId {
                cell_x: tid_raw[0] as i32,
                cell_z: tid_raw[1] as i32,
                local_idx: tid_raw[2] as u32,
            };
            let (stage, growth_t) = state.deltas.evaluate_stage(tid, state.sim_time_s);
            Ok(json!({
                "ok": true,
                "action": "inspect",
                "tree_id": tid_raw,
                "stage": stage,
                "growth_t": growth_t,
                "sparse_delta_count": state.deltas.delta_count(),
            }))
        }
        other => Err(world_err(
            TOOL,
            "action",
            &format!("unknown action '{other}'"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn initialized_world(world_size_m: f64) -> (AgentWorldState, ParryPhysicsWorld) {
        let mut state = AgentWorldState::new();
        let mut physics = ParryPhysicsWorld::default();
        world_init_or_import_cmd(
            &mut state,
            &mut physics,
            &json!({ "world_size_m": world_size_m, "samples_per_tile": 5 }),
        )
        .unwrap();
        (state, physics)
    }

    #[test]
    fn terrain_colliders_recover_after_physics_clear() {
        let (mut state, mut physics) = initialized_world(4000.0);
        assert_eq!(physics.body_count(), 9);
        assert!(state.physics_tile_ids.contains_key(&(2, 1)));
        assert!(!state.physics_tile_ids.contains_key(&(1, 3)));
        let old_id = state.physics_tile_ids[&(0, 0)];
        physics.clear();
        let unrelated = physics
            .add_box([0.0, -50.0, 0.0], [1.0; 3], 0.0)
            .unwrap();
        world_terrain_sculpt_cmd(
            &mut state,
            &mut physics,
            &json!({ "op": "raise", "x": 500.0, "z": 500.0, "radius_m": 100.0 }),
        )
        .unwrap();
        assert!(physics.bodies_state().iter().any(|body| body.id == unrelated));
        assert!(unrelated > old_id);
        assert_eq!(physics.body_count(), 2);

        let old_query_id = state.physics_tile_ids[&(1, 1)];
        state.physics_tile_ids.insert((0, 1), unrelated);
        for (coord, x, z) in [
            ((0, 0), 500.0, 500.0),
            ((1, 1), 1500.0, 1500.0),
            ((0, 1), 500.0, 1500.0),
        ] {
            let result =
                world_query_surface_cmd(&mut state, &mut physics, &json!({ "x": x, "z": z }))
                    .unwrap();
            let height = result["surface"]["height_m"].as_f64().unwrap();
            let ray_y = result["physics_raycast_y"].as_f64().unwrap();
            assert!((ray_y - height).abs() < 0.25, "tile {coord:?}: {ray_y} vs {height}");
        }
        assert_ne!(state.physics_tile_ids[&(1, 1)], old_query_id);
        assert_ne!(state.physics_tile_ids[&(0, 1)], unrelated);
        assert!(physics.bodies_state().iter().any(|body| body.id == unrelated));
        assert_eq!(physics.body_count(), 4);
    }

    #[test]
    fn over_budget_forest_scatter_preserves_state() {
        let (mut state, _) = initialized_world(3000.0);
        world_forest_scatter_cmd(
            &mut state,
            &json!({
                "cells": [[0, 0]], "density_per_km2": 16.0,
                "min_height_m": 0.0, "max_height_m": 1500.0,
                "max_slope_deg": 90.0, "allowed_layers_mask": 255,
                "exclusion_circles": [[5000.0, 5000.0, 10.0]]
            }),
        )
        .unwrap();
        let species = state.species.clone();
        let exclusions = state.exclusions.clone();
        let trees = state.cell_trees.clone();
        let err = world_forest_scatter_cmd(
            &mut state,
            &json!({
                "density_per_km2": 250000.0,
                "min_height_m": 0.0, "max_height_m": 1500.0,
                "max_slope_deg": 90.0, "allowed_layers_mask": 255,
                "exclusion_circles": []
            }),
        )
        .unwrap_err();
        assert!(err.contains("exceeds maximum 2000000"), "{err}");
        assert_eq!(state.species, species);
        assert_eq!(state.exclusions, exclusions);
        assert_eq!(state.cell_trees, trees);
    }

    #[test]
    fn forest_scatter_counts_unique_cells_and_caps_targets() {
        let (mut state, _) = initialized_world(1000.0);
        let mut args = json!({
            "cells": [[0, 0]], "density_per_km2": 16.0,
            "min_height_m": 0.0, "max_height_m": 1500.0,
            "max_slope_deg": 90.0, "allowed_layers_mask": 255,
            "regrow_block_radius_m": 1000.0
        });
        let single = world_forest_scatter_cmd(&mut state, &args).unwrap();
        assert_eq!(single["total_trees"], 16);

        args["cells"] = json!([[0, 0], [0, 0], [0, 0]]);
        let repeated = world_forest_scatter_cmd(&mut state, &args).unwrap();
        assert_eq!(repeated, single);
        assert_eq!(state.species[0].regrow_block_radius_m, 500.0);

        args["cells"] = json!((0..=4096).map(|x| [x, 0]).collect::<Vec<_>>());
        let err = world_forest_scatter_cmd(&mut state, &args).unwrap_err();
        assert!(err.contains("exceeds maximum 4096"), "{err}");
    }
}
