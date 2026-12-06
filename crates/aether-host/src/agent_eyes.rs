//! Agent perception ("eyes") tools on `aether.agent.v1` / HTTP `/aether/call` / MCP stdio:
//! - `capture_frame`: render current scene from named/explicit/active camera to PNG at chosen resolution.
//! - `capture_buffers`: GPU depth, 64-bit object-ID, and world-normal buffers for the same view.
//! - `query_screen`: visible entities, pixel bounding boxes, and screen coverage from the GPU ID buffer.
//! - `pick`: pixel `(x, y)` to entity, exact unprojected 3D world position, world normal, depth, and material.
//! - `compare_image`: windowed SSIM, PSNR/MAE/RMSE, difference heat map PNG, and top differing regions.

use crate::app::{encode_png_pub, hex_sha256_pub, NativeAgentSession};
use crate::unified_bridge::EyesDrawSource;
use aether_core::world_doc::EntityId;
use aether_render::{Camera, DiagnosticMode, RenderBackend, RenderCameraDef, Renderer};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use schemars::schema::{InstanceType, NumberValidation, RootSchema, Schema, SchemaObject, SingleOrVec};
use schemars::visit::{visit_schema_object, Visitor};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

pub const MAX_CAPTURE_DIM: u32 = 4096;
pub const MAX_CAPTURE_PIXELS: u64 = 16_777_216; // 4096 * 4096
pub const MAX_BUFFER_DIM: u32 = 2048;
pub const MAX_BUFFER_PIXELS: u64 = 4_194_304; // 2048 * 2048
pub const MAX_CAPTURE_FRAMES: u32 = 64;
pub const MAX_THUMBNAIL_DIM: u32 = 512;
pub const MIN_THUMBNAIL_DIM: u32 = 16;
pub const MAX_INLINE_THUMBNAIL_BYTES: usize = 131_072; // 128 KiB PNG cap
pub const EYES_OUTPUT_ROOT_REL: &str = "evidence/agent/eyes";

// ============================================================================
// Typed Argument Schemas (`schemars` 0.8, Draft-07, strict additionalProperties=false)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EyesCameraObjectArg {
    pub eye: Option<[f32; 3]>,
    pub target: Option<[f32; 3]>,
    pub up: Option<[f32; 3]>,
    pub fovy_deg: Option<f32>,
    pub znear: Option<f32>,
    pub zfar: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EyesCameraArg {
    Named(String),
    Object(EyesCameraObjectArg),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CaptureFrameArgs {
    /// Named scene camera entity, `"active"`, or explicit camera object `{ eye, target, up?, fovy_deg?, znear?, zfar? }`.
    pub camera: Option<EyesCameraArg>,
    /// Output width in pixels (`1..=4096`). Defaults to current renderer width.
    pub width: Option<u32>,
    /// Output height in pixels (`1..=4096`). Defaults to current renderer height.
    pub height: Option<u32>,
    /// Number of frames to render (`1..=64`). Defaults to `1`.
    pub frames: Option<u32>,
    /// Output `.png` path inside `evidence/agent/eyes/`. Defaults to `evidence/agent/eyes/_captures/frame_<hash8>.png`.
    pub path: Option<String>,
    /// When `true`, embeds a downscaled base64 PNG thumbnail (capped at 128 KiB) for remote MCP clients.
    pub inline_thumbnail: Option<bool>,
    /// Maximum width/height of the optional inline thumbnail (`16..=512`, default `256`).
    pub thumbnail_max_dim: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BufferKindArg {
    Depth,
    ObjectId,
    WorldNormal,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CaptureBuffersArgs {
    /// Named scene camera entity, `"active"`, or explicit camera object.
    pub camera: Option<EyesCameraArg>,
    /// Output width in pixels (`1..=4096`). Defaults to current renderer width.
    pub width: Option<u32>,
    /// Output height in pixels (`1..=4096`). Defaults to current renderer height.
    pub height: Option<u32>,
    /// Output directory inside the project folder. Defaults to `target/agent_eyes/buffers`.
    pub out_dir: Option<String>,
    /// Optional filename prefix (e.g. `"shot1_"`).
    pub prefix: Option<String>,
    /// Subset of buffers to write (`["depth", "object_id", "world_normal"]`). Defaults to all three.
    pub buffers: Option<Vec<BufferKindArg>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueryScreenArgs {
    /// Named scene camera entity, `"active"`, or explicit camera object.
    pub camera: Option<EyesCameraArg>,
    /// Buffer width in pixels (`1..=4096`). Defaults to current renderer width.
    pub width: Option<u32>,
    /// Buffer height in pixels (`1..=4096`). Defaults to current renderer height.
    pub height: Option<u32>,
    /// Optional minimum screen coverage percentage (`0.0..=100.0`) filter.
    pub min_coverage_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PickArgs {
    /// Horizontal pixel coordinate (`0 <= x < width`).
    pub x: u32,
    /// Vertical pixel coordinate (`0 <= y < height`).
    pub y: u32,
    /// Named scene camera entity, `"active"`, or explicit camera object.
    pub camera: Option<EyesCameraArg>,
    /// Buffer width in pixels (`1..=4096`). Defaults to current renderer width.
    pub width: Option<u32>,
    /// Buffer height in pixels (`1..=4096`). Defaults to current renderer height.
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CompareImageArgs {
    /// Path to captured image inside the project folder.
    pub captured_path: String,
    /// Path to reference image inside the project folder.
    pub reference_path: String,
    /// Output path for the difference heat map PNG inside the project folder.
    pub heatmap_path: Option<String>,
    /// Number of horizontal region grid columns (`1..=64`, default `8`).
    pub grid_cols: Option<u32>,
    /// Number of vertical region grid rows (`1..=64`, default `8`).
    pub grid_rows: Option<u32>,
    /// Number of highest-difference regions to return (`1..=64`, default `5`).
    pub top_k: Option<u32>,
    /// If `true`, bilinearly resizes `captured_path` to match `reference_path` dimensions. Default `false`.
    pub resize_to_reference: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestInputArg {
    pub start_tick: u32,
    pub end_tick: u32,
    pub keys: Option<Vec<String>>,
    pub move_axis: Option<[f32; 2]>,
    pub yaw_deg: Option<f32>,
    pub jump: Option<bool>,
    pub damage_target: Option<(String, f32)>,
    pub heal_target: Option<(String, f32)>,
    pub emit_event: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestHealthOpArg {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestOutcomeArg {
    Playing,
    Won,
    Lost,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlaytestAssertionArg {
    EntityExists {
        entity: String,
        expected: Option<bool>,
    },
    PositionInBounds {
        entity: String,
        min: [f32; 3],
        max: [f32; 3],
    },
    Health {
        entity: String,
        op: PlaytestHealthOpArg,
        value: f32,
    },
    EventFired {
        event: String,
        expected: Option<bool>,
        min_count: Option<u32>,
    },
    Outcome {
        expected: PlaytestOutcomeArg,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestRunArgs {
    /// Scene to load: `"current"`, bundled scene name (e.g. `"agent_demo"`), or project-relative `.aether` / `.json` path.
    pub scene: Option<String>,
    /// Fixed number of simulation ticks (`1..=100000`).
    pub ticks: u32,
    /// Fixed tick duration in seconds (`0.0001..=0.5`, default `1/60`).
    pub dt: Option<f32>,
    /// Deterministic seed (default `0`).
    pub seed: Option<u64>,
    /// Optional player entity name or ID override.
    pub player: Option<String>,
    /// Distance threshold for reaching a `goal`-tagged entity (default `1.5`).
    pub goal_radius: Option<f32>,
    /// Player movement speed in m/s (default `8.0`).
    pub player_speed: Option<f32>,
    /// Scripted input timeline entries.
    pub inputs: Option<Vec<PlaytestInputArg>>,
    /// Assertions evaluated at the end of the playtest (required; non-empty).
    pub assertions: Vec<PlaytestAssertionArg>,
    /// Optional path inside the project folder to save the replay recording JSON.
    pub record_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestReplayArgs {
    /// Path to a saved playtest recording JSON inside the project folder.
    pub recording_path: Option<String>,
    /// Inline playtest recording JSON object returned by `playtest_run`.
    pub recording: Option<Value>,
    /// Optional scene override (`"current"`, bundled scene name, or `.aether`/`.json` path) to test divergence against an altered scene.
    pub scene_override: Option<String>,
}

struct StrictEyesVisitor;

impl Visitor for StrictEyesVisitor {
    fn visit_schema_object(&mut self, schema: &mut SchemaObject) {
        if let Some(obj) = &mut schema.object {
            if !obj.properties.is_empty() && obj.additional_properties.is_none() {
                obj.additional_properties = Some(Box::new(Schema::Bool(false)));
            }
        }
        visit_schema_object(self, schema);
    }
}

fn strict_eyes_schema<T: JsonSchema>() -> RootSchema {
    let mut settings = schemars::r#gen::SchemaSettings::draft07();
    settings.inline_subschemas = true;
    let gen = schemars::r#gen::SchemaGenerator::new(settings);
    let mut root = gen.into_root_schema_for::<T>();
    let mut visitor = StrictEyesVisitor;
    visitor.visit_root_schema(&mut root);
    root
}

fn bound_prop(root: &mut RootSchema, prop: &str, min: Option<f64>, max: Option<f64>) {
    if let Some(obj) = &mut root.schema.object {
        if let Some(Schema::Object(so)) = obj.properties.get_mut(prop) {
            let num = so
                .number
                .get_or_insert_with(|| Box::new(NumberValidation::default()));
            if let Some(lo) = min {
                num.minimum = Some(lo);
            }
            if let Some(hi) = max {
                num.maximum = Some(hi);
            }
        }
    }
}

/// Register all 7 perception & proof tool schemas into `McpDispatcher`.
pub(crate) fn register_eyes_and_proof_schemas(
    push: &mut impl FnMut(&'static str, &str, RootSchema),
) {
    {
        let mut s = strict_eyes_schema::<CaptureFrameArgs>();
        bound_prop(&mut s, "width", Some(1.0), Some(f64::from(MAX_CAPTURE_DIM)));
        bound_prop(&mut s, "height", Some(1.0), Some(f64::from(MAX_CAPTURE_DIM)));
        bound_prop(&mut s, "frames", Some(1.0), Some(f64::from(MAX_CAPTURE_FRAMES)));
        bound_prop(
            &mut s,
            "thumbnail_max_dim",
            Some(f64::from(MIN_THUMBNAIL_DIM)),
            Some(f64::from(MAX_THUMBNAIL_DIM)),
        );
        push(
            "capture_frame",
            "Render the current scene from a named, active, or explicit camera to a PNG at a chosen resolution; returns path, size, sha256 hash, frame time, and optional inline base64 thumbnail.",
            s,
        );
    }
    {
        let mut s = strict_eyes_schema::<CaptureBuffersArgs>();
        bound_prop(&mut s, "width", Some(1.0), Some(f64::from(MAX_BUFFER_DIM)));
        bound_prop(&mut s, "height", Some(1.0), Some(f64::from(MAX_BUFFER_DIM)));
        push(
            "capture_buffers",
            "Render GPU depth, 64-bit object-ID, and world-normal buffers (up to 2048x2048) for the requested camera and resolution.",
            s,
        );
    }
    {
        let mut s = strict_eyes_schema::<QueryScreenArgs>();
        bound_prop(&mut s, "width", Some(1.0), Some(f64::from(MAX_BUFFER_DIM)));
        bound_prop(&mut s, "height", Some(1.0), Some(f64::from(MAX_BUFFER_DIM)));
        bound_prop(&mut s, "min_coverage_pct", Some(0.0), Some(100.0));
        push(
            "query_screen",
            "Return visible entities with exact pixel bounding boxes and screen coverage percentage computed directly from the GPU object-ID buffer (up to 2048x2048).",
            s,
        );
    }
    {
        let mut s = strict_eyes_schema::<PickArgs>();
        bound_prop(&mut s, "x", Some(0.0), Some(f64::from(MAX_BUFFER_DIM - 1)));
        bound_prop(&mut s, "y", Some(0.0), Some(f64::from(MAX_BUFFER_DIM - 1)));
        bound_prop(&mut s, "width", Some(1.0), Some(f64::from(MAX_BUFFER_DIM)));
        bound_prop(&mut s, "height", Some(1.0), Some(f64::from(MAX_BUFFER_DIM)));
        push(
            "pick",
            "Pick screen pixel (x, y) from the GPU G-buffer (up to 2048x2048) and return entity, unprojected 3D world position, world normal, metric depth, and material.",
            s,
        );
    }
    {
        let mut s = strict_eyes_schema::<CompareImageArgs>();
        bound_prop(&mut s, "grid_cols", Some(1.0), Some(64.0));
        bound_prop(&mut s, "grid_rows", Some(1.0), Some(64.0));
        bound_prop(&mut s, "top_k", Some(1.0), Some(64.0));
        push(
            "compare_image",
            "Compare a captured image against a reference image and return windowed SSIM, PSNR/MAE/RMSE, a difference heat map PNG, and the regions that differ most.",
            s,
        );
    }
    {
        let mut s = strict_eyes_schema::<PlaytestRunArgs>();
        bound_prop(&mut s, "ticks", Some(1.0), Some(f64::from(aether_core::playtest::MAX_PLAYTEST_TICKS)));
        bound_prop(&mut s, "dt", Some(0.0001), Some(0.5));
        bound_prop(&mut s, "goal_radius", Some(0.05), Some(100.0));
        bound_prop(&mut s, "player_speed", Some(0.0), Some(200.0));
        push(
            "playtest_run",
            "Run a headless, deterministic fixed-timestep playtest with scripted inputs and assertions; returns per-assertion pass/fail, world hash, frame-time stats, memory stats, and replay recording.",
            s,
        );
    }
    {
        let mut s = strict_eyes_schema::<PlaytestReplayArgs>();
        if let Some(obj) = &mut s.schema.object {
            if let Some(Schema::Object(so)) = obj.properties.get_mut("recording") {
                so.instance_type = Some(SingleOrVec::Vec(vec![InstanceType::Object, InstanceType::Null]));
            }
        }
        push(
            "playtest_replay",
            "Re-run a recorded playtest deterministically and confirm every tick hash matches, or report the first tick where it diverges.",
            s,
        );
    }
}

// ============================================================================
// Actionable Error Formatting & Project Path Sandboxing
// ============================================================================

pub(crate) fn tool_example(tool: &str) -> &'static str {
    match tool {
        "capture_frame" => {
            r#"{"tool":"capture_frame","args":{"camera":"active","width":640,"height":360,"path":"evidence/agent/eyes/frame.png"}}"#
        }
        "capture_buffers" => {
            r#"{"tool":"capture_buffers","args":{"camera":"active","width":640,"height":360,"out_dir":"evidence/agent/eyes/buffers"}}"#
        }
        "query_screen" => {
            r#"{"tool":"query_screen","args":{"camera":"active","width":640,"height":360}}"#
        }
        "pick" => {
            r#"{"tool":"pick","args":{"x":320,"y":180,"camera":"active","width":640,"height":360}}"#
        }
        "compare_image" => {
            r#"{"tool":"compare_image","args":{"captured_path":"evidence/agent/eyes/a.png","reference_path":"evidence/agent/eyes/b.png","heatmap_path":"evidence/agent/eyes/diff.png"}}"#
        }
        "playtest_run" => {
            r#"{"tool":"playtest_run","args":{"scene":"public/scenes/agent_demo.json","ticks":180,"dt":0.0166667,"inputs":[{"start_tick":0,"end_tick":180,"keys":["KeyW"]}],"assertions":[{"kind":"outcome","expected":"won"}]}}"#
        }
        "playtest_replay" => {
            r#"{"tool":"playtest_replay","args":{"recording_path":"evidence/agent/eyes/playtest_recording.json"}}"#
        }
        _ => r#"{"tool":"native_list_tools","args":{}}"#,
    }
}

pub(crate) fn format_eyes_error(tool: &str, field: &str, expected: &str, detail: &str) -> String {
    format!(
        "tool '{tool}' error at field '{field}': {detail}. Expected: {expected}. Example: {}",
        tool_example(tool)
    )
}

/// Enrich Draft-07 schema validation errors for the 7 perception & proof tools with expected hints and examples.
pub(crate) fn format_eyes_validation_error(tool: &str, err: String) -> Option<String> {
    if !matches!(
        tool,
        "capture_frame"
            | "capture_buffers"
            | "query_screen"
            | "pick"
            | "compare_image"
            | "playtest_run"
            | "playtest_replay"
    ) {
        return None;
    }
    let hint = if err.contains("$.width") || err.contains("$.height") {
        "Expected integer resolution in 1..=4096."
    } else if err.contains("$.x") || err.contains("$.y") {
        "Expected non-negative integer pixel coordinate within image bounds (0 <= x < width, 0 <= y < height)."
    } else if err.contains("$.ticks") {
        "Expected integer ticks in 1..=100000."
    } else if err.contains("$.dt") {
        "Expected finite number dt in 0.0001..=0.5 (seconds per tick)."
    } else if err.contains("$.captured_path") || err.contains("$.reference_path") || err.contains("$.path") {
        "Expected non-empty project-relative file path inside the project folder."
    } else {
        "Check field names and types against the tool schema."
    };
    Some(format!("{err}. {hint} Example: {}", tool_example(tool)))
}

fn strip_windows_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

/// Pure project root resolver (no compile-time `CARGO_MANIFEST_DIR` fallback).
/// Fails if `env_root` is invalid or no ancestor of `cwd` contains `Cargo.toml` and `crates/`.
pub fn find_project_root(env_root: Option<&str>, cwd: &Path) -> Result<PathBuf, String> {
    if let Some(raw_env) = env_root {
        let trimmed = raw_env.trim();
        if trimmed.is_empty() {
            return Err(
                "AETHER_PROJECT_ROOT is set to an empty string; unset it or point it to an Aether project directory"
                    .to_string(),
            );
        }
        let p = PathBuf::from(trimmed);
        if !p.is_dir() {
            return Err(format!(
                "AETHER_PROJECT_ROOT '{trimmed}' does not point to an existing directory"
            ));
        }
        return fs::canonicalize(&p)
            .map(|c| strip_windows_verbatim(&c))
            .map_err(|e| format!("failed to canonicalize AETHER_PROJECT_ROOT '{trimmed}': {e}"));
    }

    let mut cur = cwd;
    loop {
        if cur.join("Cargo.toml").is_file() && cur.join("crates").is_dir() {
            return fs::canonicalize(cur)
                .map(|c| strip_windows_verbatim(&c))
                .map_err(|e| format!("failed to canonicalize project root: {e}"));
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => break,
        }
    }

    Err(
        "project root not found: set AETHER_PROJECT_ROOT or run from inside an Aether project folder containing Cargo.toml and crates/"
            .to_string(),
    )
}

/// Resolve the canonical project root directory for path sandboxing (fails if no project root is found).
pub(crate) fn project_root() -> Result<PathBuf, String> {
    let env_root = std::env::var("AETHER_PROJECT_ROOT").ok();
    let cwd = std::env::current_dir()
        .map_err(|e| format!("failed to determine current working directory: {e}"))?;
    find_project_root(env_root.as_deref(), &cwd)
}

fn normalize_lexical(path: &Path) -> Result<PathBuf, &'static str> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err("path traverses above root");
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    Ok(out)
}

/// Resolve a path an agent gave an editor tool. It must be relative to the project root, with no
/// `..`, and must stay inside the root once links are followed.
pub(crate) fn confine_to_project(raw: &str, field: &str, tool: &str) -> Result<PathBuf, String> {
    let refuse = |why: &str| {
        Err(format_eyes_error(
            tool,
            field,
            "a path relative to the project root, without '..'",
            &format!("{why}: '{raw}'"),
        ))
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return refuse("empty or malformed path");
    }
    if trimmed.starts_with(['/', '\\']) || Path::new(trimmed).is_absolute() {
        return refuse("absolute, UNC and device paths are refused");
    }
    // Checked as text so that the verdict is the same on every platform.
    if trimmed.split(['/', '\\']).any(|part| part == "..") {
        return refuse("'..' is refused");
    }
    if trimmed.contains(':') {
        return refuse("drive letters and stream names are refused");
    }
    let root = project_root().map_err(|e| format_eyes_error(tool, field, "a project root", &e))?;
    let normalized = normalize_lexical(&root.join(trimmed))
        .map_err(|e| format_eyes_error(tool, field, "a path inside the project folder", e))?;
    if let Some(existing) = normalized.ancestors().find(|a| a.exists()) {
        let canonical = fs::canonicalize(existing)
            .map(|c| strip_windows_verbatim(&c))
            .map_err(|e| format!("{tool}: cannot resolve '{trimmed}': {e}"))?;
        if !canonical.starts_with(&root) {
            return refuse("a link leads outside the project folder");
        }
    }
    Ok(normalized)
}

/// Strictly resolve a caller-supplied path:
/// - Reads (`must_exist == true`) must resolve strictly inside `project_root()`.
/// - Writes (`must_exist == false`) must resolve strictly inside `<project_root>/evidence/agent/eyes/`
///   and enforce `.png` / `.json` extensions on file outputs.
pub(crate) fn resolve_project_path(
    raw: &str,
    field: &str,
    tool: &str,
    must_exist: bool,
) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format_eyes_error(
            tool,
            field,
            "non-empty relative path inside the project folder",
            "path is empty",
        ));
    }
    if trimmed.contains('\0') {
        return Err(format_eyes_error(
            tool,
            field,
            "valid file path without NUL bytes",
            "path contains NUL character",
        ));
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err(format_eyes_error(
            tool,
            field,
            "project-relative path (UNC/device paths are forbidden)",
            &format!("rejected UNC/device path '{trimmed}'"),
        ));
    }

    let root = project_root().map_err(|e| {
        format_eyes_error(
            tool,
            field,
            "valid Aether project root (Cargo.toml + crates/ or AETHER_PROJECT_ROOT)",
            &e,
        )
    })?;
    let raw_path = Path::new(trimmed);
    let combined = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        root.join(raw_path)
    };
    let normalized = normalize_lexical(&combined).map_err(|reason| {
        format_eyes_error(
            tool,
            field,
            "path inside the project folder",
            &format!("invalid path '{trimmed}': {reason}"),
        )
    })?;

    if !normalized.starts_with(&root) {
        return Err(format_eyes_error(
            tool,
            field,
            "path inside the project folder (cannot escape project root)",
            &format!("path '{trimmed}' resolves outside the project folder"),
        ));
    }

    if must_exist {
        if !normalized.exists() {
            return Err(format_eyes_error(
                tool,
                field,
                "existing file path inside the project folder",
                &format!("file not found: '{trimmed}'"),
            ));
        }
        let canon = strip_windows_verbatim(
            &fs::canonicalize(&normalized).map_err(|e| {
                format_eyes_error(
                    tool,
                    field,
                    "readable path inside the project folder",
                    &format!("failed to canonicalize '{trimmed}': {e}"),
                )
            })?,
        );
        if !canon.starts_with(&root) {
            return Err(format_eyes_error(
                tool,
                field,
                "path inside the project folder (symlinks outside project root are forbidden)",
                &format!("path '{trimmed}' resolves via symlink outside the project folder"),
            ));
        }
        return Ok(canon);
    }

    // Write sandbox: restrict ALL writes strictly to `<project_root>/evidence/agent/eyes/`.
    let output_root = normalize_lexical(&root.join(EYES_OUTPUT_ROOT_REL))
        .map_err(|e| format!("invalid output root: {e}"))?;
    if !normalized.starts_with(&output_root) {
        return Err(format_eyes_error(
            tool,
            field,
            &format!(
                "write path strictly under '{EYES_OUTPUT_ROOT_REL}/' (writes to Cargo.toml, source files, .git, or other directories are forbidden)"
            ),
            &format!("write path '{trimmed}' is outside '{EYES_OUTPUT_ROOT_REL}/'"),
        ));
    }

    // Enforce file extensions on write file fields.
    let required_ext: Option<&str> = match (tool, field) {
        ("capture_frame", "path") | ("compare_image", "heatmap_path") => Some("png"),
        ("playtest_run", "record_path") => Some("json"),
        _ => None,
    };
    if let Some(req_ext) = required_ext {
        let actual_ext = normalized
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if actual_ext.as_deref() != Some(req_ext) {
            return Err(format_eyes_error(
                tool,
                field,
                &format!("file path under '{EYES_OUTPUT_ROOT_REL}/' ending with '.{req_ext}'"),
                &format!(
                    "disallowed extension for '{trimmed}' (expected '.{req_ext}')"
                ),
            ));
        }
    } else if tool == "capture_buffers" && field == "out_dir" && normalized.is_file() {
        return Err(format_eyes_error(
            tool,
            field,
            &format!("directory path under '{EYES_OUTPUT_ROOT_REL}/'"),
            &format!("'{trimmed}' is an existing file, not a directory"),
        ));
    }

    // Reject symlinks on any segment of the write path inside root.
    let mut check = normalized.as_path();
    while check.starts_with(&root) && check != root {
        if let Ok(meta) = fs::symlink_metadata(check) {
            if meta.file_type().is_symlink() {
                return Err(format_eyes_error(
                    tool,
                    field,
                    &format!("non-symlink path under '{EYES_OUTPUT_ROOT_REL}/'"),
                    &format!("path '{trimmed}' traverses or targets a symlink"),
                ));
            }
        }
        match check.parent() {
            Some(p) => check = p,
            None => break,
        }
    }

    // Verify nearest existing ancestor canonical path stays inside output_root (or root if output_root doesn't exist yet).
    let mut anc = normalized.as_path();
    while !anc.exists() {
        match anc.parent() {
            Some(p) => anc = p,
            None => break,
        }
    }
    if anc.exists() {
        let canon_anc = strip_windows_verbatim(
            &fs::canonicalize(anc).map_err(|e| {
                format_eyes_error(
                    tool,
                    field,
                    &format!("writable path under '{EYES_OUTPUT_ROOT_REL}/'"),
                    &format!("failed to canonicalize ancestor for '{trimmed}': {e}"),
                )
            })?,
        );
        let allowed_root = if output_root.exists() {
            strip_windows_verbatim(&fs::canonicalize(&output_root).unwrap_or(output_root))
        } else {
            root
        };
        if !canon_anc.starts_with(&allowed_root) {
            return Err(format_eyes_error(
                tool,
                field,
                &format!("writable path under '{EYES_OUTPUT_ROOT_REL}/'"),
                &format!("parent directory of '{trimmed}' escapes '{EYES_OUTPUT_ROOT_REL}/'"),
            ));
        }
    }
    Ok(normalized)
}

/// Format an absolute path inside `project_root()` as a clean forward-slash project-relative path.
pub(crate) fn relative_display_path(path: &Path) -> String {
    let clean = strip_windows_verbatim(path);
    if let Ok(root) = project_root() {
        if let Ok(rel) = clean.strip_prefix(&root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    clean.to_string_lossy().replace('\\', "/")
}

// ============================================================================
// GPU Offscreen G-Buffer Pass (Object-ID Rg32Uint + World Normal/Depth Rgba32Float)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EyesVertexGpu {
    position: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EyesInstanceGpu {
    model: [[f32; 4]; 4],
    entity_id_pad: [u32; 4],
}

struct EyesTargets {
    id_tex: wgpu::Texture,
    id_view: wgpu::TextureView,
    nd_tex: wgpu::Texture,
    nd_view: wgpu::TextureView,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

struct EyesReadback {
    entity_ids: Vec<u64>,
    normals: Vec<[f32; 3]>,
    depth_ndc: Vec<f32>,
    depth_m: Vec<f32>,
    inv_view_proj: Mat4,
}

struct EyesGbufferPass {
    width: u32,
    height: u32,
    id_tex: wgpu::Texture,
    id_view: wgpu::TextureView,
    nd_tex: wgpu::Texture,
    nd_view: wgpu::TextureView,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    camera_buf: wgpu::Buffer,
    instances_buf: wgpu::Buffer,
    instance_capacity: u32,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    pipe_cull_back: wgpu::RenderPipeline,
    pipe_double_sided: wgpu::RenderPipeline,
}

impl EyesGbufferPass {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let EyesTargets {
            id_tex,
            id_view,
            nd_tex,
            nd_view,
            depth_tex,
            depth_view,
        } = Self::create_targets(device, width, height);

        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-eyes-camera"),
            size: std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_capacity = 256u32;
        let instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-eyes-instances"),
            size: u64::from(instance_capacity) * std::mem::size_of::<EyesInstanceGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-eyes-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = Self::create_bind_group(device, &bgl, &camera_buf, &instances_buf);
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-eyes-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-eyes-gbuffer-shader"),
            source: wgpu::ShaderSource::Wgsl(EYES_GBUFFER_WGSL.into()),
        });

        let vertex_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
        ];
        let vlayout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<EyesVertexGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &vertex_attrs,
        };

        let make_pipe = |label: &str, cull_mode: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vlayout.clone())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[
                        Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rg32Uint,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                        Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba32Float,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        }),
                    ],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let pipe_cull_back = make_pipe("aether-eyes-pipe-back", Some(wgpu::Face::Back));
        let pipe_double_sided = make_pipe("aether-eyes-pipe-ds", None);

        Self {
            width,
            height,
            id_tex,
            id_view,
            nd_tex,
            nd_view,
            depth_tex,
            depth_view,
            camera_buf,
            instances_buf,
            instance_capacity,
            bgl,
            bind_group,
            pipe_cull_back,
            pipe_double_sided,
        }
    }

    fn create_targets(device: &wgpu::Device, width: u32, height: u32) -> EyesTargets {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let id_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-eyes-id"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg32Uint,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let id_view = id_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let nd_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-eyes-normal-depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let nd_view = nd_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-eyes-depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        EyesTargets {
            id_tex,
            id_view,
            nd_tex,
            nd_view,
            depth_tex,
            depth_view,
        }
    }

    fn create_bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        camera_buf: &wgpu::Buffer,
        instances_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-eyes-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instances_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        let targets = Self::create_targets(device, width, height);
        self.id_tex = targets.id_tex;
        self.id_view = targets.id_view;
        self.nd_tex = targets.nd_tex;
        self.nd_view = targets.nd_view;
        self.depth_tex = targets.depth_tex;
        self.depth_view = targets.depth_view;
        self.width = width;
        self.height = height;
    }

    fn render_and_readback(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: Camera,
        draws: &[EyesDrawSource],
    ) -> Result<EyesReadback, String> {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (view_proj, _) = camera.view_proj(aspect);
        let inv_view_proj = view_proj.inverse();
        let vp_arr = view_proj.to_cols_array_2d();
        queue.write_buffer(&self.camera_buf, 0, bytes_of(&vp_arr));

        let mut all_verts: Vec<EyesVertexGpu> = Vec::new();
        let mut all_indices: Vec<u32> = Vec::new();
        let mut instances: Vec<EyesInstanceGpu> = Vec::with_capacity(draws.len());
        let mut draw_ranges: Vec<(std::ops::Range<u32>, i32, u32, bool)> =
            Vec::with_capacity(draws.len());

        for d in draws {
            if d.vertices.is_empty() || d.indices.is_empty() {
                continue;
            }
            let base_vertex = all_verts.len() as i32;
            let idx_start = all_indices.len() as u32;
            for v in &d.vertices {
                all_verts.push(EyesVertexGpu {
                    position: [v[0], v[1], v[2]],
                    normal: [v[3], v[4], v[5]],
                });
            }
            all_indices.extend_from_slice(&d.indices);
            let idx_end = all_indices.len() as u32;
            let slot = instances.len() as u32;
            instances.push(EyesInstanceGpu {
                model: d.model,
                entity_id_pad: [d.entity_id as u32, (d.entity_id >> 32) as u32, 0, 0],
            });
            draw_ranges.push((idx_start..idx_end, base_vertex, slot, d.double_sided));
        }

        if instances.len() > self.instance_capacity as usize {
            let new_cap = (instances.len() as u32).next_power_of_two().max(256);
            self.instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-eyes-instances"),
                size: u64::from(new_cap) * std::mem::size_of::<EyesInstanceGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
            self.bind_group =
                Self::create_bind_group(device, &self.bgl, &self.camera_buf, &self.instances_buf);
        }
        if !instances.is_empty() {
            queue.write_buffer(&self.instances_buf, 0, cast_slice(&instances));
        }

        let vb_opt = if !all_verts.is_empty() {
            Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("aether-eyes-vb"),
                    contents: cast_slice(&all_verts),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            )
        } else {
            None
        };
        let ib_opt = if !all_indices.is_empty() {
            Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("aether-eyes-ib"),
                    contents: cast_slice(&all_indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
            )
        } else {
            None
        };

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-eyes-gbuffer-encoder"),
        });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-eyes-gbuffer-pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.id_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.nd_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });

            if let (Some(vb), Some(ib)) = (vb_opt.as_ref(), ib_opt.as_ref()) {
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                let mut cur_ds: Option<bool> = None;
                for (indices, base_vertex, slot, double_sided) in &draw_ranges {
                    if cur_ds != Some(*double_sided) {
                        pass.set_pipeline(if *double_sided {
                            &self.pipe_double_sided
                        } else {
                            &self.pipe_cull_back
                        });
                        cur_ds = Some(*double_sided);
                    }
                    pass.draw_indexed(indices.clone(), *base_vertex, *slot..*slot + 1);
                }
            }
        }

        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let id_bpr = (self.width * 8).div_ceil(align) * align;
        let nd_bpr = (self.width * 16).div_ceil(align) * align;

        let id_readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-eyes-id-readback"),
            size: u64::from(id_bpr) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let nd_readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-eyes-nd-readback"),
            size: u64::from(nd_bpr) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let extent = wgpu::Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.id_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &id_readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(id_bpr),
                    rows_per_image: Some(self.height),
                },
            },
            extent,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.nd_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &nd_readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(nd_bpr),
                    rows_per_image: Some(self.height),
                },
            },
            extent,
        );

        queue.submit(Some(encoder.finish()));

        let id_slice = id_readback.slice(..);
        let nd_slice = nd_readback.slice(..);
        let (tx1, rx1) = std::sync::mpsc::channel();
        let (tx2, rx2) = std::sync::mpsc::channel();
        id_slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx1.send(r);
        });
        nd_slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx2.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU poll failed during eyes buffer readback: {e}"))?;
        rx1.recv()
            .map_err(|e| format!("ID readback recv failed: {e}"))?
            .map_err(|e| format!("ID readback map failed: {e}"))?;
        rx2.recv()
            .map_err(|e| format!("normal/depth readback recv failed: {e}"))?
            .map_err(|e| format!("normal/depth readback map failed: {e}"))?;

        let id_mapped = id_slice
            .get_mapped_range()
            .map_err(|e| format!("ID mapped range failed: {e}"))?;
        let nd_mapped = nd_slice
            .get_mapped_range()
            .map_err(|e| format!("normal/depth mapped range failed: {e}"))?;

        let px_count = (self.width as usize) * (self.height as usize);
        let mut entity_ids = Vec::with_capacity(px_count);
        let mut normals = Vec::with_capacity(px_count);
        let mut depth_ndc = Vec::with_capacity(px_count);
        let mut depth_m = Vec::with_capacity(px_count);

        let znear = camera.znear.max(1e-4);
        let zfar = camera.zfar.max(znear + 1e-3);

        for y in 0..self.height as usize {
            let id_row = &id_mapped[y * (id_bpr as usize)..y * (id_bpr as usize) + (self.width as usize) * 8];
            let nd_row = &nd_mapped[y * (nd_bpr as usize)..y * (nd_bpr as usize) + (self.width as usize) * 16];
            for x in 0..self.width as usize {
                let io = x * 8;
                let lo = u32::from_le_bytes([id_row[io], id_row[io + 1], id_row[io + 2], id_row[io + 3]]);
                let hi = u32::from_le_bytes([id_row[io + 4], id_row[io + 5], id_row[io + 6], id_row[io + 7]]);
                let eid = (u64::from(hi) << 32) | u64::from(lo);
                entity_ids.push(eid);

                let no = x * 16;
                let nx = f32::from_le_bytes([nd_row[no], nd_row[no + 1], nd_row[no + 2], nd_row[no + 3]]);
                let ny = f32::from_le_bytes([nd_row[no + 4], nd_row[no + 5], nd_row[no + 6], nd_row[no + 7]]);
                let nz = f32::from_le_bytes([nd_row[no + 8], nd_row[no + 9], nd_row[no + 10], nd_row[no + 11]]);
                let z = f32::from_le_bytes([nd_row[no + 12], nd_row[no + 13], nd_row[no + 14], nd_row[no + 15]]);
                normals.push([nx, ny, nz]);
                depth_ndc.push(z);

                let linear = if eid == 0 || z >= 1.0 - 1e-7 {
                    zfar
                } else {
                    let denom = (zfar - z * (zfar - znear)).max(1e-6);
                    ((znear * zfar) / denom).clamp(znear, zfar)
                };
                depth_m.push(linear);
            }
        }

        drop(id_mapped);
        drop(nd_mapped);
        id_readback.unmap();
        nd_readback.unmap();

        Ok(EyesReadback {
            entity_ids,
            normals,
            depth_ndc,
            depth_m,
            inv_view_proj,
        })
    }
}

const EYES_GBUFFER_WGSL: &str = r#"
struct EyesCamera {
    view_proj: mat4x4<f32>,
};

struct EyesInstance {
    model: mat4x4<f32>,
    entity_id_pad: vec4<u32>,
};

@group(0) @binding(0) var<uniform> cam: EyesCamera;
@group(0) @binding(1) var<storage, read> instances: array<EyesInstance>;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) entity_id: vec2<u32>,
    @location(1) world_normal: vec3<f32>,
};

struct FsOut {
    @location(0) entity_id: vec2<u32>,
    @location(1) normal_depth: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) instance_idx: u32) -> VsOut {
    let inst = instances[instance_idx];
    let m0 = inst.model[0].xyz;
    let m1 = inst.model[1].xyz;
    let m2 = inst.model[2].xyz;
    let c0 = cross(m1, m2);
    let c1 = cross(m2, m0);
    let c2 = cross(m0, m1);
    let det = dot(m0, c0);
    let sgn = select(1.0, -1.0, det < 0.0);
    let wn = (c0 * in.normal.x + c1 * in.normal.y + c2 * in.normal.z) * sgn;

    var out: VsOut;
    out.clip = cam.view_proj * (inst.model * vec4<f32>(in.position, 1.0));
    out.entity_id = inst.entity_id_pad.xy;
    out.world_normal = wn;
    return out;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> FsOut {
    let n_len = length(in.world_normal);
    var n = select(vec3<f32>(0.0, 1.0, 0.0), in.world_normal / n_len, n_len > 1e-6);
    if !front_facing {
        n = -n;
    }
    var out: FsOut;
    out.entity_id = in.entity_id;
    out.normal_depth = vec4<f32>(n, in.clip.z);
    return out;
}
"#;

// ============================================================================
// Cached State on `NativeAgentSession`
// ============================================================================

struct CachedEyesBuffers {
    scene_revision: u64,
    scene_hash: String,
    greybox_sig: u64,
    camera_key: [u32; 12],
    width: u32,
    height: u32,
    inv_view_proj: Mat4,
    entity_ids: Vec<u64>,
    normals: Vec<[f32; 3]>,
    depth_ndc: Vec<f32>,
    depth_m: Vec<f32>,
    unrendered_entities: Vec<Value>,
    render_ms: f64,
}

/// Heap-boxed perception state held on `NativeAgentSession`.
pub(crate) struct AgentEyesState {
    backend: wgpu::Backends,
    gbuffer: Option<EyesGbufferPass>,
    cached: Option<Arc<CachedEyesBuffers>>,
    custom_renderer: Option<((u32, u32), Box<Renderer>)>,
}

impl AgentEyesState {
    pub(crate) fn new(backend: wgpu::Backends) -> Self {
        Self {
            backend,
            gbuffer: None,
            cached: None,
            custom_renderer: None,
        }
    }
}

fn camera_cache_key(c: Camera) -> [u32; 12] {
    [
        c.eye[0].to_bits(),
        c.eye[1].to_bits(),
        c.eye[2].to_bits(),
        c.target[0].to_bits(),
        c.target[1].to_bits(),
        c.target[2].to_bits(),
        c.up[0].to_bits(),
        c.up[1].to_bits(),
        c.up[2].to_bits(),
        c.fovy_deg.to_bits(),
        c.znear.to_bits(),
        c.zfar.to_bits(),
    ]
}

// ============================================================================
// Camera & Resolution Validation
// ============================================================================

fn parse_resolution(
    args: &Value,
    default_size: (u32, u32),
    tool: &str,
    max_dim: u32,
    max_pixels: u64,
) -> Result<(u32, u32), String> {
    let dim_expect = format!("integer in 1..={max_dim}");
    let w = match args.get("width") {
        None | Some(Value::Null) => default_size.0,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format_eyes_error(tool, "width", &dim_expect, &format!("got {v}"))
            })?;
            if n == 0 || n > u64::from(max_dim) {
                return Err(format_eyes_error(
                    tool,
                    "width",
                    &dim_expect,
                    &format!("width {n} out of allowed range"),
                ));
            }
            n as u32
        }
    };
    let h = match args.get("height") {
        None | Some(Value::Null) => default_size.1,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format_eyes_error(tool, "height", &dim_expect, &format!("got {v}"))
            })?;
            if n == 0 || n > u64::from(max_dim) {
                return Err(format_eyes_error(
                    tool,
                    "height",
                    &dim_expect,
                    &format!("height {n} out of allowed range"),
                ));
            }
            n as u32
        }
    };
    let pixels = u64::from(w) * u64::from(h);
    if pixels > max_pixels {
        return Err(format_eyes_error(
            tool,
            "width/height",
            &format!("width * height <= {max_pixels} pixels ({max_dim}x{max_dim})"),
            &format!("requested {w}x{h} ({pixels} pixels) exceeds budget"),
        ));
    }
    Ok((w, h))
}

fn parse_vec3_checked(val: &Value, field: &str, tool: &str) -> Result<[f32; 3], String> {
    let arr = val.as_array().ok_or_else(|| {
        format_eyes_error(tool, field, "[x, y, z] finite float array", &format!("got {val}"))
    })?;
    if arr.len() != 3 {
        return Err(format_eyes_error(
            tool,
            field,
            "array of 3 finite floats [x, y, z]",
            &format!("got {} elements", arr.len()),
        ));
    }
    let mut out = [0.0f32; 3];
    for (i, item) in arr.iter().enumerate() {
        let f = item.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
            format_eyes_error(
                tool,
                &format!("{field}[{i}]"),
                "finite number",
                &format!("got {item}"),
            )
        })?;
        out[i] = f as f32;
    }
    Ok(out)
}

fn resolve_eyes_camera(
    session: &NativeAgentSession,
    args: &Value,
    tool: &str,
) -> Result<(Camera, String), String> {
    let base = session.effective_camera_pub();
    match args.get("camera") {
        None | Some(Value::Null) => Ok((base, "active".to_string())),
        Some(Value::String(name)) => {
            let trimmed = name.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("active")
                || trimmed.eq_ignore_ascii_case("default")
            {
                return Ok((base, "active".to_string()));
            }
            let found = session
                .unified_bridge()
                .scene
                .entities
                .values()
                .find(|e| e.camera.is_some() && e.name.eq_ignore_ascii_case(trimmed));
            let Some(cam_ent) = found else {
                let mut available: Vec<String> = session
                    .unified_bridge()
                    .scene
                    .entities
                    .values()
                    .filter(|e| e.camera.is_some())
                    .map(|e| e.name.clone())
                    .collect();
                available.sort();
                return Err(format_eyes_error(
                    tool,
                    "camera",
                    &format!("'active' or an existing camera entity name (available: {available:?})"),
                    &format!("unknown camera '{trimmed}'"),
                ));
            };
            let cdef = cam_ent.camera.as_ref().unwrap();
            let m = Mat4::from_cols_array_2d(&cam_ent.world_matrix);
            let eye = m.col(3).truncate();
            let (_, rot, _) = m.to_scale_rotation_translation();
            let fwd = (rot * Vec3::NEG_Z).normalize_or_zero();
            let up = (rot * Vec3::Y).normalize_or_zero();
            let cam = Camera {
                eye: eye.to_array(),
                target: (eye + fwd * 5.0).to_array(),
                up: if up.length_squared() > 1e-4 {
                    up.to_array()
                } else {
                    [0.0, 1.0, 0.0]
                },
                fovy_deg: cdef.fov_deg.clamp(1.0, 170.0),
                znear: cdef.znear.max(1e-3),
                zfar: cdef.zfar.max(cdef.znear + 1.0),
            };
            Ok((cam, cam_ent.name.clone()))
        }
        Some(Value::Object(obj)) => {
            let mut cam = base;
            if let Some(v) = obj.get("eye").filter(|v| !v.is_null()) {
                cam.eye = parse_vec3_checked(v, "camera.eye", tool)?;
            }
            if let Some(v) = obj.get("target").filter(|v| !v.is_null()) {
                cam.target = parse_vec3_checked(v, "camera.target", tool)?;
            }
            if let Some(v) = obj.get("up").filter(|v| !v.is_null()) {
                cam.up = parse_vec3_checked(v, "camera.up", tool)?;
            }
            if let Some(v) = obj.get("fovy_deg").filter(|v| !v.is_null()) {
                let f = v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                    format_eyes_error(tool, "camera.fovy_deg", "finite float in 1.0..=170.0", &format!("got {v}"))
                })? as f32;
                if !(1.0..=170.0).contains(&f) {
                    return Err(format_eyes_error(
                        tool,
                        "camera.fovy_deg",
                        "number in 1.0..=170.0",
                        &format!("got {f}"),
                    ));
                }
                cam.fovy_deg = f;
            }
            if let Some(v) = obj.get("znear").filter(|v| !v.is_null()) {
                let f = v.as_f64().filter(|x| x.is_finite() && *x > 0.0).ok_or_else(|| {
                    format_eyes_error(tool, "camera.znear", "positive finite float > 0", &format!("got {v}"))
                })? as f32;
                cam.znear = f;
            }
            if let Some(v) = obj.get("zfar").filter(|v| !v.is_null()) {
                let f = v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                    format_eyes_error(tool, "camera.zfar", "finite float > znear", &format!("got {v}"))
                })? as f32;
                cam.zfar = f;
            }
            if cam.zfar <= cam.znear {
                return Err(format_eyes_error(
                    tool,
                    "camera.znear/camera.zfar",
                    "zfar > znear > 0",
                    &format!("znear={} must be strictly less than zfar={}", cam.znear, cam.zfar),
                ));
            }
            let forward = Vec3::from_array(cam.target) - Vec3::from_array(cam.eye);
            if forward.length_squared() < 1e-8 {
                return Err(format_eyes_error(
                    tool,
                    "camera",
                    "distinct eye and target positions",
                    "camera.eye and camera.target are identical",
                ));
            }
            let up_v = Vec3::from_array(cam.up);
            if up_v.length_squared() < 1e-8 {
                return Err(format_eyes_error(
                    tool,
                    "camera.up",
                    "non-zero up vector not collinear with view direction",
                    "camera.up has zero length",
                ));
            }
            if forward.normalize().cross(up_v.normalize()).length() < 1e-4 {
                return Err(format_eyes_error(
                    tool,
                    "camera.up",
                    "up vector not collinear with (target - eye)",
                    "camera.up is parallel to the camera view direction",
                ));
            }
            Ok((cam, "custom".to_string()))
        }
        Some(other) => Err(format_eyes_error(
            tool,
            "camera",
            "string camera name ('active') or camera object { eye, target, ... }",
            &format!("got {other}"),
        )),
    }
}

fn camera_json(cam: Camera, label: &str) -> Value {
    json!({
        "label": label,
        "eye": cam.eye,
        "target": cam.target,
        "up": cam.up,
        "fovy_deg": cam.fovy_deg,
        "znear": cam.znear,
        "zfar": cam.zfar,
    })
}

// ============================================================================
// Tool 1: `capture_frame`
// ============================================================================

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (chunks, rem) = bytes.as_chunks::<3>();
    for &[b0, b1, b2] in chunks {
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match rem {
        [b0] => {
            let n = u32::from(*b0) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [b0, b1] => {
            let n = (u32::from(*b0) << 16) | (u32::from(*b1) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn build_inline_thumbnail(
    pixels: &[u8],
    width: u32,
    height: u32,
    requested_max_dim: u32,
) -> Result<Value, String> {
    let mut max_dim = requested_max_dim.clamp(MIN_THUMBNAIL_DIM, MAX_THUMBNAIL_DIM);
    loop {
        let long_side = width.max(height).max(1);
        let (tw, th) = if long_side <= max_dim {
            (width, height)
        } else {
            let scale = f64::from(max_dim) / f64::from(long_side);
            (
                ((f64::from(width) * scale).round() as u32).max(1),
                ((f64::from(height) * scale).round() as u32).max(1),
            )
        };
        let thumb_rgba = if tw == width && th == height {
            pixels.to_vec()
        } else {
            resample_rgba_bilinear(pixels, width, height, tw, th)
        };
        let png = encode_png_pub(&thumb_rgba, tw, th)?;
        if png.len() <= MAX_INLINE_THUMBNAIL_BYTES || max_dim <= MIN_THUMBNAIL_DIM {
            if png.len() > MAX_INLINE_THUMBNAIL_BYTES {
                return Err(format!(
                    "inline thumbnail PNG ({} bytes) still exceeds cap of {} bytes at {}x{}",
                    png.len(),
                    MAX_INLINE_THUMBNAIL_BYTES,
                    tw,
                    th
                ));
            }
            return Ok(json!({
                "mime_type": "image/png",
                "width": tw,
                "height": th,
                "png_bytes": png.len(),
                "max_bytes_cap": MAX_INLINE_THUMBNAIL_BYTES,
                "base64": encode_base64(&png),
            }));
        }
        max_dim = (max_dim / 2).max(MIN_THUMBNAIL_DIM);
    }
}

pub(crate) fn capture_frame_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "capture_frame";
    let (width, height) = parse_resolution(
        args,
        session.renderer().size(),
        TOOL,
        MAX_CAPTURE_DIM,
        MAX_CAPTURE_PIXELS,
    )?;
    let frames = match args.get("frames") {
        None | Some(Value::Null) => 1u32,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format_eyes_error(TOOL, "frames", "integer in 1..=64", &format!("got {v}"))
            })?;
            if n == 0 || n > u64::from(MAX_CAPTURE_FRAMES) {
                return Err(format_eyes_error(
                    TOOL,
                    "frames",
                    "integer in 1..=64",
                    &format!("got {n}"),
                ));
            }
            n as u32
        }
    };
    let inline_thumbnail = match args.get("inline_thumbnail") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(other) => {
            return Err(format_eyes_error(
                TOOL,
                "inline_thumbnail",
                "boolean",
                &format!("got {other}"),
            ));
        }
    };
    let thumbnail_max_dim = match args.get("thumbnail_max_dim") {
        None | Some(Value::Null) => 256u32,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format_eyes_error(
                    TOOL,
                    "thumbnail_max_dim",
                    "integer in 16..=512",
                    &format!("got {v}"),
                )
            })?;
            if n < u64::from(MIN_THUMBNAIL_DIM) || n > u64::from(MAX_THUMBNAIL_DIM) {
                return Err(format_eyes_error(
                    TOOL,
                    "thumbnail_max_dim",
                    "integer in 16..=512",
                    &format!("got {n}"),
                ));
            }
            n as u32
        }
    };
    let explicit_out_path = match args.get("path") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(resolve_project_path(s, "path", TOOL, false)?),
        Some(other) => {
            return Err(format_eyes_error(
                TOOL,
                "path",
                "PNG path string under 'evidence/agent/eyes/'",
                &format!("got {other}"),
            ));
        }
    };

    if session.renderer().backend() != RenderBackend::Wgpu {
        return Err(format_eyes_error(
            TOOL,
            "gpu",
            "active Vulkan/DX12/Metal GPU renderer",
            "renderer is running on Stub backend (no GPU adapter available)",
        ));
    }

    session.sync_scene_pub()?;
    let (cam, cam_label) = resolve_eyes_camera(session, args, TOOL)?;
    let cam_def = RenderCameraDef::from(cam);

    let t0 = Instant::now();
    let (cur_w, cur_h) = session.renderer().size();
    let (pixels, gpu_frame_ms) = if width == cur_w && height == cur_h && frames == 1 {
        let frame = session
            .renderer_mut()
            .try_capture_diagnostic(DiagnosticMode::Beauty, cam_def)
            .map_err(|e| format!("GPU capture_frame failed: {e}"))?;
        (frame.pixels, frame.gpu_frame_ms)
    } else if width == cur_w && height == cur_h {
        let saved_cam = session.take_camera_override_pub();
        session.set_camera_override_pub(Some(cam));
        let res = (|| -> Result<Vec<u8>, String> {
            session.sync_scene_pub()?;
            for _ in 0..frames {
                session.renderer_mut().frame();
            }
            pollster::block_on(session.renderer_mut().capture_rgba()).map_err(|e| e.to_string())
        })();
        session.set_camera_override_pub(saved_cam);
        let _ = session.sync_scene_pub();
        let px = res?;
        (px, 0.0)
    } else {
        // True native-resolution GPU render via cached secondary offscreen Renderer on same backend.
        let px = render_custom_resolution_beauty(session, width, height, cam, frames)?;
        (px, 0.0)
    };
    let frame_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let png_bytes = encode_png_pub(&pixels, width, height)?;
    let sha256 = hex_sha256_pub(&png_bytes);
    let out_path = match explicit_out_path {
        Some(p) => p,
        None => project_root()
            .map_err(|e| {
                format_eyes_error(
                    TOOL,
                    "path",
                    "valid project root containing Cargo.toml or .git",
                    &e,
                )
            })?
            .join(EYES_OUTPUT_ROOT_REL)
            .join("_captures")
            .join(format!("frame_{}.png", &sha256[..8])),
    };
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format_eyes_error(
                TOOL,
                "path",
                "writable path under 'evidence/agent/eyes/'",
                &format!("failed to create directory: {e}"),
            )
        })?;
    }
    fs::write(&out_path, &png_bytes).map_err(|e| {
        format_eyes_error(
            TOOL,
            "path",
            "writable PNG file path under 'evidence/agent/eyes/'",
            &format!("failed to write PNG: {e}"),
        )
    })?;

    let mut resp = json!({
        "ok": true,
        "path": relative_display_path(&out_path),
        "width": width,
        "height": height,
        "png_bytes": png_bytes.len(),
        "sha256": sha256,
        "frame_ms": round3(frame_ms),
        "gpu_frame_ms": round3(gpu_frame_ms),
        "frames_rendered": frames,
        "gpu": true,
        "camera_used": camera_json(cam, &cam_label),
    });
    if inline_thumbnail {
        let thumb = build_inline_thumbnail(&pixels, width, height, thumbnail_max_dim)?;
        resp.as_object_mut()
            .expect("json object")
            .insert("thumbnail".to_string(), thumb);
    }
    Ok(resp)
}

fn render_custom_resolution_beauty(
    session: &mut NativeAgentSession,
    width: u32,
    height: u32,
    cam: Camera,
    frames: u32,
) -> Result<Vec<u8>, String> {
    let backend = session.eyes_state_mut().backend;
    let needs_new = session
        .eyes_state_mut()
        .custom_renderer
        .as_ref()
        .is_none_or(|((w, h), _)| *w != width || *h != height);

    if needs_new {
        let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(backend));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("failed to request GPU adapter for {width}x{height} capture: {e}"))?;
        let r = pollster::block_on(Renderer::open_offscreen_on_adapter(
            width, height, &adapter, false,
        ))
        .map_err(|e| format!("failed to open {width}x{height} offscreen GPU renderer: {e}"))?;
        session.eyes_state_mut().custom_renderer = Some(((width, height), Box::new(r)));
    }

    // Take custom renderer out briefly so we can sync UnifiedBridge + lighting to it cleanly.
    let (dims, mut custom_r) = session
        .eyes_state_mut()
        .custom_renderer
        .take()
        .expect("just initialized");
    let res = (|| -> Result<Vec<u8>, String> {
        session.sync_secondary_renderer_pub(&mut custom_r, cam)?;
        for _ in 0..frames {
            custom_r.frame();
        }
        pollster::block_on(custom_r.capture_rgba()).map_err(|e| e.to_string())
    })();
    session.eyes_state_mut().custom_renderer = Some((dims, custom_r));
    res
}

// ============================================================================
// Shared G-Buffer Evaluation (cached by scene_revision + camera + resolution)
// ============================================================================

fn greybox_brushes_sig(brushes: &[aether_core::GreyboxBrush]) -> u64 {
    let bytes = serde_json::to_vec(brushes).unwrap_or_default();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn ensure_eyes_buffers(
    session: &mut NativeAgentSession,
    args: &Value,
    tool: &str,
) -> Result<(Arc<CachedEyesBuffers>, Camera, String), String> {
    if session.renderer().backend() != RenderBackend::Wgpu {
        return Err(format_eyes_error(
            tool,
            "gpu",
            "active Vulkan/DX12/Metal GPU renderer",
            "renderer is running on Stub backend (no GPU adapter available)",
        ));
    }
    session.sync_scene_pub()?;
    let (width, height) = parse_resolution(
        args,
        session.renderer().size(),
        tool,
        MAX_BUFFER_DIM,
        MAX_BUFFER_PIXELS,
    )?;
    let (cam, cam_label) = resolve_eyes_camera(session, args, tool)?;
    let cam_key = camera_cache_key(cam);
    let rev = session.unified_bridge().scene.revision();
    let scene_hash = session.unified_bridge().deterministic_scene_hash();
    let greybox_sig = greybox_brushes_sig(session.greybox_brushes_pub());

    if let Some(cached) = session.eyes_state_mut().cached.as_ref() {
        if cached.scene_revision == rev
            && cached.scene_hash == scene_hash
            && cached.greybox_sig == greybox_sig
            && cached.camera_key == cam_key
            && cached.width == width
            && cached.height == height
        {
            return Ok((Arc::clone(cached), cam, cam_label));
        }
    }

    let collection = session
        .unified_bridge()
        .collect_eyes_draws(session.greybox_brushes_pub());
    let unrendered_entities: Vec<Value> = collection
        .unrendered
        .into_iter()
        .map(|u| {
            json!({
                "entity_id": u.entity_id,
                "name": u.name,
                "mesh_key": u.mesh_path,
                "reason": u.reason,
            })
        })
        .collect();
    let t0 = Instant::now();

    // Temporarily take `gbuffer` out of `eyes` so we can borrow `renderer.device_queue()` simultaneously.
    let mut gbuffer_opt = session.eyes_state_mut().gbuffer.take();
    let render_res = (|| -> Result<EyesReadback, String> {
        let (device, queue) = session
            .renderer()
            .device_queue()
            .ok_or_else(|| "GPU device_queue unavailable on Renderer".to_string())?;
        let gb = gbuffer_opt.get_or_insert_with(|| EyesGbufferPass::new(device, width, height));
        gb.resize(device, width, height);
        gb.render_and_readback(device, queue, cam, &collection.draws)
    })();
    session.eyes_state_mut().gbuffer = gbuffer_opt;
    let readback = render_res?;
    let render_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let buf = Arc::new(CachedEyesBuffers {
        scene_revision: rev,
        scene_hash,
        greybox_sig,
        camera_key: cam_key,
        width,
        height,
        inv_view_proj: readback.inv_view_proj,
        entity_ids: readback.entity_ids,
        normals: readback.normals,
        depth_ndc: readback.depth_ndc,
        depth_m: readback.depth_m,
        unrendered_entities,
        render_ms,
    });
    session.eyes_state_mut().cached = Some(Arc::clone(&buf));
    Ok((buf, cam, cam_label))
}

// ============================================================================
// Tool 2: `capture_buffers`
// ============================================================================

fn entity_id_color(id: u64) -> [u8; 3] {
    if id == 0 {
        return [0, 0, 0];
    }
    let mut x = id.wrapping_mul(0x9e3779b97f4a7c15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 31;
    let r = 48 + ((x & 0xff) as u8 % 200);
    let g = 48 + (((x >> 8) & 0xff) as u8 % 200);
    let b = 48 + (((x >> 16) & 0xff) as u8 % 200);
    [r, g, b]
}

pub(crate) fn capture_buffers_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "capture_buffers";
    let out_dir = match args.get("out_dir") {
        None | Some(Value::Null) => project_root()
            .map_err(|e| {
                format_eyes_error(
                    TOOL,
                    "out_dir",
                    "valid project root containing Cargo.toml or .git",
                    &e,
                )
            })?
            .join(EYES_OUTPUT_ROOT_REL)
            .join("_captures")
            .join("buffers"),
        Some(Value::String(s)) => resolve_project_path(s, "out_dir", TOOL, false)?,
        Some(other) => {
            return Err(format_eyes_error(
                TOOL,
                "out_dir",
                "project-relative directory path",
                &format!("got {other}"),
            ));
        }
    };
    let prefix = args["prefix"]
        .as_str()
        .map(str::trim)
        .unwrap_or("");
    if prefix.contains('/')
        || prefix.contains('\\')
        || prefix.contains("..")
        || prefix.contains(':')
        || prefix.contains('\0')
    {
        return Err(format_eyes_error(
            TOOL,
            "prefix",
            "filename prefix without path separators, drive letters, or NUL bytes",
            &format!("invalid prefix '{prefix}'"),
        ));
    }

    let mut want_depth = true;
    let mut want_id = true;
    let mut want_normal = true;
    if let Some(arr) = args["buffers"].as_array() {
        want_depth = false;
        want_id = false;
        want_normal = false;
        for b in arr {
            match b.as_str().unwrap_or("") {
                "depth" => want_depth = true,
                "object_id" => want_id = true,
                "world_normal" => want_normal = true,
                other => {
                    return Err(format_eyes_error(
                        TOOL,
                        "buffers",
                        "array containing 'depth', 'object_id', and/or 'world_normal'",
                        &format!("unknown buffer '{other}'"),
                    ));
                }
            }
        }
    }

    // Validate camera, resolution, and GPU BEFORE creating out_dir so rejected calls leave no stray directories.
    let (buf, cam, cam_label) = ensure_eyes_buffers(session, args, TOOL)?;

    fs::create_dir_all(&out_dir).map_err(|e| {
        format_eyes_error(
            TOOL,
            "out_dir",
            "writable directory inside project root",
            &format!("failed to create directory: {e}"),
        )
    })?;
    let w = buf.width;
    let h = buf.height;
    let px_count = (w as usize) * (h as usize);

    let mut buffers_out = serde_json::Map::new();
    let mut counts: BTreeMap<u64, u64> = BTreeMap::new();
    for &eid in &buf.entity_ids {
        if eid != 0 {
            *counts.entry(eid).or_insert(0) += 1;
        }
    }

    if want_depth {
        let mut min_m = f32::INFINITY;
        let mut max_m = 0.0f32;
        let mut sum_m = 0.0f64;
        let mut valid = 0u64;
        for (i, &eid) in buf.entity_ids.iter().enumerate() {
            if eid != 0 {
                let d = buf.depth_m[i];
                min_m = min_m.min(d);
                max_m = max_m.max(d);
                sum_m += f64::from(d);
                valid += 1;
            }
        }
        if valid == 0 {
            min_m = 0.0;
        }
        let span = (max_m - min_m).max(1e-4);
        let mut rgba = vec![0u8; px_count * 4];
        for i in 0..px_count {
            let o = i * 4;
            if buf.entity_ids[i] == 0 {
                rgba[o..o + 4].copy_from_slice(&[0, 0, 0, 255]);
            } else {
                let norm = 1.0 - ((buf.depth_m[i] - min_m) / span).clamp(0.0, 1.0);
                let v = (norm * 255.0).round() as u8;
                rgba[o] = v;
                rgba[o + 1] = v;
                rgba[o + 2] = v;
                rgba[o + 3] = 255;
            }
        }
        let png = encode_png_pub(&rgba, w, h)?;
        let sha = hex_sha256_pub(&png);
        let png_path = out_dir.join(format!("{prefix}depth.png"));
        let raw_path = out_dir.join(format!("{prefix}depth.f32"));
        fs::write(&png_path, &png).map_err(|e| format!("write depth.png: {e}"))?;
        fs::write(&raw_path, cast_slice(&buf.depth_m)).map_err(|e| format!("write depth.f32: {e}"))?;
        buffers_out.insert(
            "depth".to_string(),
            json!({
                "path": relative_display_path(&png_path),
                "raw_path": relative_display_path(&raw_path),
                "sha256": sha,
                "min_m": round3(f64::from(min_m)),
                "max_m": round3(f64::from(max_m)),
                "mean_m": if valid > 0 { round3(sum_m / valid as f64) } else { 0.0 },
                "valid_pixels": valid,
            }),
        );
    }

    if want_id {
        let mut rgba = vec![0u8; px_count * 4];
        for i in 0..px_count {
            let o = i * 4;
            let c = entity_id_color(buf.entity_ids[i]);
            rgba[o] = c[0];
            rgba[o + 1] = c[1];
            rgba[o + 2] = c[2];
            rgba[o + 3] = 255;
        }
        let png = encode_png_pub(&rgba, w, h)?;
        let sha = hex_sha256_pub(&png);
        let png_path = out_dir.join(format!("{prefix}object_id.png"));
        let raw_path = out_dir.join(format!("{prefix}object_id.u64"));
        fs::write(&png_path, &png).map_err(|e| format!("write object_id.png: {e}"))?;
        fs::write(&raw_path, cast_slice(&buf.entity_ids))
            .map_err(|e| format!("write object_id.u64: {e}"))?;
        let legend: Vec<Value> = counts
            .iter()
            .map(|(&eid, &px)| {
                let name = session
                    .unified_bridge()
                    .scene
                    .get(EntityId(eid))
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| format!("entity_{eid}"));
                json!({
                    "entity_id": eid,
                    "name": name,
                    "color_rgb": entity_id_color(eid),
                    "pixel_count": px,
                })
            })
            .collect();
        buffers_out.insert(
            "object_id".to_string(),
            json!({
                "path": relative_display_path(&png_path),
                "raw_path": relative_display_path(&raw_path),
                "sha256": sha,
                "unique_entities": counts.len(),
                "legend": legend,
            }),
        );
    }

    if want_normal {
        let mut rgba = vec![0u8; px_count * 4];
        for i in 0..px_count {
            let o = i * 4;
            if buf.entity_ids[i] == 0 {
                rgba[o..o + 4].copy_from_slice(&[0, 0, 0, 255]);
            } else {
                let n = buf.normals[i];
                rgba[o] = ((n[0] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[o + 1] = ((n[1] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[o + 2] = ((n[2] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[o + 3] = 255;
            }
        }
        let png = encode_png_pub(&rgba, w, h)?;
        let sha = hex_sha256_pub(&png);
        let png_path = out_dir.join(format!("{prefix}world_normal.png"));
        fs::write(&png_path, &png).map_err(|e| format!("write world_normal.png: {e}"))?;
        buffers_out.insert(
            "world_normal".to_string(),
            json!({
                "path": relative_display_path(&png_path),
                "sha256": sha,
            }),
        );
    }

    Ok(json!({
        "ok": true,
        "width": w,
        "height": h,
        "frame_ms": round3(buf.render_ms),
        "gpu": true,
        "visible_entity_count": counts.len(),
        "unrendered_entities": buf.unrendered_entities,
        "camera_used": camera_json(cam, &cam_label),
        "buffers": buffers_out,
    }))
}

// ============================================================================
// Tool 3: `query_screen` (100% derived from GPU object-ID buffer)
// ============================================================================

pub(crate) fn query_screen_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "query_screen";
    let min_cov = args["min_coverage_pct"].as_f64().unwrap_or(0.0);
    if !min_cov.is_finite() || !(0.0..=100.0).contains(&min_cov) {
        return Err(format_eyes_error(
            TOOL,
            "min_coverage_pct",
            "number in 0.0..=100.0",
            &format!("got {min_cov}"),
        ));
    }

    let (buf, cam, cam_label) = ensure_eyes_buffers(session, args, TOOL)?;
    let w = buf.width as usize;
    let h = buf.height as usize;
    let total_pixels = (w * h) as u64;

    struct Acc {
        pixel_count: u64,
        min_x: u32,
        min_y: u32,
        max_x: u32,
        max_y: u32,
        min_depth: f32,
        max_depth: f32,
        sum_depth: f64,
    }

    let mut per_entity: BTreeMap<u64, Acc> = BTreeMap::new();
    let mut bg_pixels = 0u64;

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let eid = buf.entity_ids[idx];
            if eid == 0 {
                bg_pixels += 1;
                continue;
            }
            let d = buf.depth_m[idx];
            let xu = x as u32;
            let yu = y as u32;
            per_entity
                .entry(eid)
                .and_modify(|a| {
                    a.pixel_count += 1;
                    a.min_x = a.min_x.min(xu);
                    a.min_y = a.min_y.min(yu);
                    a.max_x = a.max_x.max(xu);
                    a.max_y = a.max_y.max(yu);
                    a.min_depth = a.min_depth.min(d);
                    a.max_depth = a.max_depth.max(d);
                    a.sum_depth += f64::from(d);
                })
                .or_insert(Acc {
                    pixel_count: 1,
                    min_x: xu,
                    min_y: yu,
                    max_x: xu,
                    max_y: yu,
                    min_depth: d,
                    max_depth: d,
                    sum_depth: f64::from(d),
                });
        }
    }

    let mut rows: Vec<(u64, Acc)> = per_entity.into_iter().collect();
    rows.sort_by(|a, b| b.1.pixel_count.cmp(&a.1.pixel_count).then_with(|| a.0.cmp(&b.0)));

    let mut entities_json = Vec::new();
    for (eid, a) in rows {
        let cov_pct = if total_pixels > 0 {
            (a.pixel_count as f64 / total_pixels as f64) * 100.0
        } else {
            0.0
        };
        if cov_pct < min_cov {
            continue;
        }
        let ent_opt = session.unified_bridge().scene.get(EntityId(eid));
        let name = ent_opt
            .map(|e| e.name.clone())
            .unwrap_or_else(|| format!("entity_{eid}"));
        let tags: Vec<String> = ent_opt
            .map(|e| e.tags.iter().cloned().collect())
            .unwrap_or_default();
        let runtime_id = session.unified_bridge().reverse_lookup_runtime_id(eid);
        let mat_name = ent_opt
            .and_then(|e| e.material)
            .and_then(|mid| session.unified_bridge().scene.materials.get(&mid))
            .map(|m| m.preset.clone());

        entities_json.push(json!({
            "entity_id": eid,
            "runtime_id": runtime_id,
            "name": name,
            "tags": tags,
            "material": mat_name,
            "pixel_count": a.pixel_count,
            "coverage_pct": round4(cov_pct),
            "bbox_px": [a.min_x, a.min_y, a.max_x, a.max_y],
            "bbox_size_px": [a.max_x - a.min_x + 1, a.max_y - a.min_y + 1],
            "bbox_norm": [
                round4(f64::from(a.min_x) / w as f64),
                round4(f64::from(a.min_y) / h as f64),
                round4(f64::from(a.max_x + 1) / w as f64),
                round4(f64::from(a.max_y + 1) / h as f64),
            ],
            "min_depth_m": round3(f64::from(a.min_depth)),
            "max_depth_m": round3(f64::from(a.max_depth)),
            "mean_depth_m": round3(a.sum_depth / a.pixel_count as f64),
        }));
    }

    let bg_cov = if total_pixels > 0 {
        (bg_pixels as f64 / total_pixels as f64) * 100.0
    } else {
        100.0
    };

    Ok(json!({
        "ok": true,
        "source": "gpu_object_id_buffer",
        "width": buf.width,
        "height": buf.height,
        "total_pixels": total_pixels,
        "visible_count": entities_json.len(),
        "background_pixels": bg_pixels,
        "background_coverage_pct": round4(bg_cov),
        "frame_ms": round3(buf.render_ms),
        "gpu": true,
        "unrendered_entities": buf.unrendered_entities,
        "camera_used": camera_json(cam, &cam_label),
        "entities": entities_json,
    }))
}

// ============================================================================
// Tool 4: `pick` (pixel -> entity, unprojected 3D world position, normal, material)
// ============================================================================

pub(crate) fn pick_cmd(session: &mut NativeAgentSession, args: &Value) -> Result<Value, String> {
    const TOOL: &str = "pick";
    let (buf, cam, cam_label) = ensure_eyes_buffers(session, args, TOOL)?;
    let x = args["x"].as_u64().ok_or_else(|| {
        format_eyes_error(TOOL, "x", &format!("integer in 0..{}", buf.width), &format!("got {}", args["x"]))
    })?;
    let y = args["y"].as_u64().ok_or_else(|| {
        format_eyes_error(TOOL, "y", &format!("integer in 0..{}", buf.height), &format!("got {}", args["y"]))
    })?;
    if x >= u64::from(buf.width) {
        return Err(format_eyes_error(
            TOOL,
            "x",
            &format!("integer in 0..{}", buf.width),
            &format!("x={x} is out of bounds for width={}", buf.width),
        ));
    }
    if y >= u64::from(buf.height) {
        return Err(format_eyes_error(
            TOOL,
            "y",
            &format!("integer in 0..{}", buf.height),
            &format!("y={y} is out of bounds for height={}", buf.height),
        ));
    }

    let idx = (y as usize) * (buf.width as usize) + (x as usize);
    let eid = buf.entity_ids[idx];
    if eid == 0 {
        return Ok(json!({
            "ok": true,
            "hit": false,
            "x": x,
            "y": y,
            "width": buf.width,
            "height": buf.height,
            "entity_id": Value::Null,
            "runtime_id": Value::Null,
            "entity_name": Value::Null,
            "world_position": Value::Null,
            "world_normal": Value::Null,
            "depth_m": Value::Null,
            "ndc_depth": Value::Null,
            "material": Value::Null,
            "frame_ms": round3(buf.render_ms),
            "gpu": true,
            "unrendered_entities": buf.unrendered_entities,
            "camera_used": camera_json(cam, &cam_label),
        }));
    }

    let ndc_z = buf.depth_ndc[idx];
    let ndc_x = ((x as f32 + 0.5) / buf.width as f32) * 2.0 - 1.0;
    let ndc_y = 1.0 - ((y as f32 + 0.5) / buf.height as f32) * 2.0;
    let clip = buf.inv_view_proj * Vec4::new(ndc_x, ndc_y, ndc_z, 1.0);
    let world_pos = if clip.w.abs() > 1e-7 {
        (clip.truncate() / clip.w).to_array()
    } else {
        [0.0, 0.0, 0.0]
    };
    let normal = buf.normals[idx];
    let depth_m = buf.depth_m[idx];

    let ent_opt = session.unified_bridge().scene.get(EntityId(eid));
    let entity_name = ent_opt
        .map(|e| e.name.clone())
        .unwrap_or_else(|| format!("entity_{eid}"));
    let tags: Vec<String> = ent_opt
        .map(|e| e.tags.iter().cloned().collect())
        .unwrap_or_default();
    let runtime_id = session.unified_bridge().reverse_lookup_runtime_id(eid);
    let material = session.unified_bridge().entity_material_info(eid);

    Ok(json!({
        "ok": true,
        "hit": true,
        "x": x,
        "y": y,
        "width": buf.width,
        "height": buf.height,
        "entity_id": eid,
        "runtime_id": runtime_id,
        "entity_name": entity_name,
        "tags": tags,
        "world_position": [round4(f64::from(world_pos[0])), round4(f64::from(world_pos[1])), round4(f64::from(world_pos[2]))],
        "world_normal": [round4(f64::from(normal[0])), round4(f64::from(normal[1])), round4(f64::from(normal[2]))],
        "depth_m": round4(f64::from(depth_m)),
        "ndc_depth": round6(f64::from(ndc_z)),
        "material": material,
        "frame_ms": round3(buf.render_ms),
        "gpu": true,
        "unrendered_entities": buf.unrendered_entities,
        "camera_used": camera_json(cam, &cam_label),
    }))
}

// ============================================================================
// Tool 5: `compare_image` (SSIM, PSNR/MAE/RMSE, heat map PNG, top differing regions)
// ============================================================================

fn decode_rgba8_image(path: &Path, field: &str, tool: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let bytes = fs::read(path).map_err(|e| {
        format_eyes_error(
            tool,
            field,
            "readable PNG/WebP image inside the project folder",
            &format!("failed to read '{}': {e}", relative_display_path(path)),
        )
    })?;

    // Try PNG decoder first (fast, lossless, exact).
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| {
            format_eyes_error(
                tool,
                field,
                "valid PNG image file",
                &format!("corrupt PNG '{}': {e}", relative_display_path(path)),
            )
        })?;
        let mut raw = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut raw).map_err(|e| {
            format_eyes_error(
                tool,
                field,
                "valid PNG image file",
                &format!("failed to decode PNG frame '{}': {e}", relative_display_path(path)),
            )
        })?;
        let w = info.width;
        let h = info.height;
        let px = (w as usize) * (h as usize);
        let mut rgba = Vec::with_capacity(px * 4);
        match info.color_type {
            png::ColorType::Rgba => rgba.extend_from_slice(&raw[..px * 4]),
            png::ColorType::Rgb => {
                let (chunks, _) = raw[..px * 3].as_chunks::<3>();
                for &[r, g, b] in chunks {
                    rgba.extend_from_slice(&[r, g, b, 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                let (chunks, _) = raw[..px * 2].as_chunks::<2>();
                for &[g, a] in chunks {
                    rgba.extend_from_slice(&[g, g, g, a]);
                }
            }
            png::ColorType::Grayscale => {
                for &g in &raw[..px] {
                    rgba.extend_from_slice(&[g, g, g, 255]);
                }
            }
            other => {
                return Err(format_eyes_error(
                    tool,
                    field,
                    "RGB/RGBA/Grayscale PNG",
                    &format!("unsupported PNG color type {other:?}"),
                ));
            }
        }
        return Ok((rgba, w, h));
    }

    // Fallback to `image` crate (WebP / HDR / EXR).
    let img = image::load_from_memory(&bytes).map_err(|e| {
        format_eyes_error(
            tool,
            field,
            "valid PNG/WebP/HDR/EXR image file",
            &format!("failed to decode '{}': {e}", relative_display_path(path)),
        )
    })?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((rgba.into_raw(), w, h))
}

fn resample_rgba_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 4];
    for dy in 0..dh {
        let fy = ((dy as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = fy - y0 as f32;
        for dx in 0..dw {
            let fx = ((dx as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = fx - x0 as f32;
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let out = ((dy * dw + dx) * 4) as usize;
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - tx) + src[i10 + c] as f32 * tx;
                let bot = src[i01 + c] as f32 * (1.0 - tx) + src[i11 + c] as f32 * tx;
                dst[out + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

fn ssim_region(luma_a: &[f64], luma_b: &[f64], w: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    const C1: f64 = 6.5025; // (0.01 * 255)^2
    const C2: f64 = 58.5225; // (0.03 * 255)^2
    let rw = x1.saturating_sub(x0);
    let rh = y1.saturating_sub(y0);
    if rw == 0 || rh == 0 {
        return 1.0;
    }
    let win = 8usize.min(rw).min(rh).max(1);
    let step = (win / 2).max(1);
    let mut ssim_sum = 0.0f64;
    let mut win_count = 0u64;

    let mut wy = y0;
    while wy + win <= y1 {
        let mut wx = x0;
        while wx + win <= x1 {
            let n = (win * win) as f64;
            let mut sum_a = 0.0;
            let mut sum_b = 0.0;
            for dy in 0..win {
                let row = (wy + dy) * w;
                for dx in 0..win {
                    let idx = row + wx + dx;
                    sum_a += luma_a[idx];
                    sum_b += luma_b[idx];
                }
            }
            let mu_a = sum_a / n;
            let mu_b = sum_b / n;
            let mut var_a = 0.0;
            let mut var_b = 0.0;
            let mut cov = 0.0;
            for dy in 0..win {
                let row = (wy + dy) * w;
                for dx in 0..win {
                    let idx = row + wx + dx;
                    let da = luma_a[idx] - mu_a;
                    let db = luma_b[idx] - mu_b;
                    var_a += da * da;
                    var_b += db * db;
                    cov += da * db;
                }
            }
            var_a /= n;
            var_b /= n;
            cov /= n;
            let num = (2.0 * mu_a * mu_b + C1) * (2.0 * cov + C2);
            let den = (mu_a * mu_a + mu_b * mu_b + C1) * (var_a + var_b + C2);
            ssim_sum += if den > 0.0 { num / den } else { 1.0 };
            win_count += 1;
            wx += step;
        }
        wy += step;
    }
    if win_count == 0 {
        1.0
    } else {
        (ssim_sum / win_count as f64).clamp(-1.0, 1.0)
    }
}

fn heatmap_color(t: f64) -> [u8; 3] {
    // High-contrast perceptual ramp: dark navy -> blue -> cyan -> yellow -> red -> white
    let t = t.clamp(0.0, 1.0);
    let stops: [(f64, [f64; 3]); 6] = [
        (0.00, [10.0, 14.0, 32.0]),
        (0.15, [28.0, 78.0, 216.0]),
        (0.35, [20.0, 184.0, 166.0]),
        (0.60, [250.0, 204.0, 21.0]),
        (0.85, [239.0, 68.0, 68.0]),
        (1.00, [255.0, 255.0, 255.0]),
    ];
    for pair in stops.windows(2) {
        let (t0, c0) = pair[0];
        let (t1, c1) = pair[1];
        if t <= t1 {
            let u = ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0);
            return [
                (c0[0] + (c1[0] - c0[0]) * u).round() as u8,
                (c0[1] + (c1[1] - c0[1]) * u).round() as u8,
                (c0[2] + (c1[2] - c0[2]) * u).round() as u8,
            ];
        }
    }
    [255, 255, 255]
}

pub(crate) fn compare_image_cmd(args: &Value) -> Result<Value, String> {
    const TOOL: &str = "compare_image";
    let t0 = Instant::now();

    let cap_raw = args["captured_path"].as_str().ok_or_else(|| {
        format_eyes_error(TOOL, "captured_path", "existing image path inside project folder", "missing field")
    })?;
    let ref_raw = args["reference_path"].as_str().ok_or_else(|| {
        format_eyes_error(TOOL, "reference_path", "existing image path inside project folder", "missing field")
    })?;
    let cap_path = resolve_project_path(cap_raw, "captured_path", TOOL, true)?;
    let ref_path = resolve_project_path(ref_raw, "reference_path", TOOL, true)?;

    let heatmap_path = match args.get("heatmap_path") {
        None | Some(Value::Null) => project_root()
            .map_err(|e| {
                format_eyes_error(
                    TOOL,
                    "heatmap_path",
                    "valid project root containing Cargo.toml or .git",
                    &e,
                )
            })?
            .join(EYES_OUTPUT_ROOT_REL)
            .join("_captures")
            .join("diff_heatmap.png"),
        Some(Value::String(s)) => resolve_project_path(s, "heatmap_path", TOOL, false)?,
        Some(other) => {
            return Err(format_eyes_error(
                TOOL,
                "heatmap_path",
                "project-relative PNG path",
                &format!("got {other}"),
            ));
        }
    };

    let grid_cols = args["grid_cols"].as_u64().unwrap_or(8).clamp(1, 64) as usize;
    let grid_rows = args["grid_rows"].as_u64().unwrap_or(8).clamp(1, 64) as usize;
    let top_k = args["top_k"].as_u64().unwrap_or(5).clamp(1, 64) as usize;
    let resize_to_ref = args["resize_to_reference"].as_bool().unwrap_or(false);

    let (mut cap_rgba, mut cw, mut ch) = decode_rgba8_image(&cap_path, "captured_path", TOOL)?;
    let (ref_rgba, rw, rh) = decode_rgba8_image(&ref_path, "reference_path", TOOL)?;

    if cw != rw || ch != rh {
        if resize_to_ref {
            cap_rgba = resample_rgba_bilinear(&cap_rgba, cw, ch, rw, rh);
            cw = rw;
            ch = rh;
        } else {
            return Err(format_eyes_error(
                TOOL,
                "captured_path/reference_path",
                "matching image dimensions (or set resize_to_reference: true)",
                &format!("dimension mismatch: captured is {cw}x{ch}, reference is {rw}x{rh}"),
            ));
        }
    }

    let w = cw as usize;
    let h = ch as usize;
    let px = w * h;
    let mut luma_a = Vec::with_capacity(px);
    let mut luma_b = Vec::with_capacity(px);
    let mut per_px_diff = Vec::with_capacity(px);
    let mut per_px_max_diff = Vec::with_capacity(px);

    let mut abs_sum = 0.0f64;
    let mut sq_sum = 0.0f64;
    let mut max_abs = 0u8;
    let mut changed_px = 0u64;
    // Visual-gate thresholds share this walk: mean CIE76 ΔE and the 99th-percentile channel diff.
    let mut delta_e_sum = 0.0f64;
    let mut diff_hist = [0u32; 256];

    for i in 0..px {
        let o = i * 4;
        let ar = cap_rgba[o] as f64;
        let ag = cap_rgba[o + 1] as f64;
        let ab = cap_rgba[o + 2] as f64;
        let br = ref_rgba[o] as f64;
        let bg = ref_rgba[o + 1] as f64;
        let bb = ref_rgba[o + 2] as f64;

        luma_a.push(0.2126 * ar + 0.7152 * ag + 0.0722 * ab);
        luma_b.push(0.2126 * br + 0.7152 * bg + 0.0722 * bb);

        let dr = (ar - br).abs();
        let dg = (ag - bg).abs();
        let db = (ab - bb).abs();
        let px_mean = (dr + dg + db) / 3.0;
        let px_max = dr.max(dg).max(db) as u8;
        per_px_diff.push(px_mean);
        per_px_max_diff.push(px_max);

        abs_sum += dr + dg + db;
        sq_sum += dr * dr + dg * dg + db * db;
        max_abs = max_abs.max(px_max);
        if px_max > 2 {
            changed_px += 1;
        }
        delta_e_sum += delta_e76(srgb8_to_lab(ar, ag, ab), srgb8_to_lab(br, bg, bb));
        diff_hist[usize::from(px_max)] += 1;
    }

    let total_channels = (px * 3).max(1) as f64;
    let mae = abs_sum / total_channels;
    let mse = sq_sum / total_channels;
    let rmse = mse.sqrt();
    let psnr_db = if mse <= 1e-12 {
        99.99
    } else {
        10.0 * ((255.0 * 255.0) / mse).log10()
    };
    let ssim = ssim_region(&luma_a, &luma_b, w, 0, 0, w, h);
    let changed_pixel_pct = (changed_px as f64 / px.max(1) as f64) * 100.0;
    let mean_delta_e = delta_e_sum / px.max(1) as f64;
    let p99_abs_diff = percentile_from_hist(&diff_hist, px, 0.99);

    // Difference heat map PNG (scaled so 64/255 mean channel diff saturates hot).
    let mut heatmap_rgba = vec![0u8; px * 4];
    for (i, &diff_val) in per_px_diff.iter().enumerate().take(px) {
        let o = i * 4;
        let t = (diff_val / 64.0).clamp(0.0, 1.0);
        let c = heatmap_color(t);
        heatmap_rgba[o] = c[0];
        heatmap_rgba[o + 1] = c[1];
        heatmap_rgba[o + 2] = c[2];
        heatmap_rgba[o + 3] = 255;
    }
    let heatmap_png = encode_png_pub(&heatmap_rgba, cw, ch)?;
    let heatmap_sha = hex_sha256_pub(&heatmap_png);
    if let Some(parent) = heatmap_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create heatmap dir: {e}"))?;
    }
    fs::write(&heatmap_path, &heatmap_png).map_err(|e| format!("write heatmap: {e}"))?;

    // Partition into grid_cols x grid_rows regions and rank by mean_diff descending.
    struct RegionScore {
        row: usize,
        col: usize,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
        mean_diff: f64,
        max_diff: f64,
        changed_pct: f64,
        local_ssim: f64,
    }
    let mut regions = Vec::with_capacity(grid_cols * grid_rows);
    for r in 0..grid_rows {
        let y0 = (r * h) / grid_rows;
        let y1 = ((r + 1) * h) / grid_rows;
        if y1 <= y0 {
            continue;
        }
        for c in 0..grid_cols {
            let x0 = (c * w) / grid_cols;
            let x1 = ((c + 1) * w) / grid_cols;
            if x1 <= x0 {
                continue;
            }
            let mut sum = 0.0;
            let mut max_d = 0.0f64;
            let mut chg = 0u64;
            let mut cnt = 0u64;
            for y in y0..y1 {
                let row_off = y * w;
                for x in x0..x1 {
                    let idx = row_off + x;
                    let d = per_px_diff[idx];
                    sum += d;
                    max_d = max_d.max(d);
                    if per_px_max_diff[idx] > 2 {
                        chg += 1;
                    }
                    cnt += 1;
                }
            }
            let local_ssim = ssim_region(&luma_a, &luma_b, w, x0, y0, x1, y1);
            regions.push(RegionScore {
                row: r,
                col: c,
                x0,
                y0,
                x1: x1 - 1,
                y1: y1 - 1,
                mean_diff: sum / cnt.max(1) as f64,
                max_diff: max_d,
                changed_pct: (chg as f64 / cnt.max(1) as f64) * 100.0,
                local_ssim,
            });
        }
    }
    regions.sort_by(|a, b| {
        b.mean_diff
            .total_cmp(&a.mean_diff)
            .then_with(|| b.max_diff.total_cmp(&a.max_diff))
            .then_with(|| a.row.cmp(&b.row))
            .then_with(|| a.col.cmp(&b.col))
    });

    let top_regions: Vec<Value> = regions
        .into_iter()
        .take(top_k)
        .enumerate()
        .map(|(rank, rg)| {
            json!({
                "rank": rank + 1,
                "grid_cell": [rg.col, rg.row],
                "bbox_px": [rg.x0, rg.y0, rg.x1, rg.y1],
                "bbox_norm": [
                    round4(rg.x0 as f64 / w as f64),
                    round4(rg.y0 as f64 / h as f64),
                    round4((rg.x1 + 1) as f64 / w as f64),
                    round4((rg.y1 + 1) as f64 / h as f64),
                ],
                "mean_diff": round4(rg.mean_diff),
                "max_diff": round4(rg.max_diff),
                "changed_pixel_pct": round4(rg.changed_pct),
                "local_ssim": round6(rg.local_ssim),
            })
        })
        .collect();

    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(json!({
        "ok": true,
        "ssim": round6(ssim),
        "psnr_db": round3(psnr_db),
        "mae": round4(mae),
        "rmse": round4(rmse),
        "max_abs_diff": max_abs,
        "changed_pixel_pct": round4(changed_pixel_pct),
        "mean_delta_e": round4(mean_delta_e),
        "p99_abs_diff": p99_abs_diff,
        "width": cw,
        "height": ch,
        "captured_path": relative_display_path(&cap_path),
        "reference_path": relative_display_path(&ref_path),
        "heatmap_path": relative_display_path(&heatmap_path),
        "heatmap_sha256": heatmap_sha,
        "top_regions": top_regions,
        "elapsed_ms": round3(elapsed_ms),
    }))
}

fn srgb8_to_lab(r: f64, g: f64, b: f64) -> [f64; 3] {
    fn lin(c: f64) -> f64 {
        let u = c / 255.0;
        if u <= 0.04045 {
            u / 12.92
        } else {
            ((u + 0.055) / 1.055).powf(2.4)
        }
    }
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let x = r * 0.4124564 + g * 0.3575761 + b * 0.1804375;
    let y = r * 0.2126729 + g * 0.7151522 + b * 0.0721750;
    let z = r * 0.0193339 + g * 0.1191920 + b * 0.9503041;
    fn f(t: f64) -> f64 {
        const DELTA: f64 = 6.0 / 29.0;
        if t > DELTA * DELTA * DELTA {
            t.cbrt()
        } else {
            t / (3.0 * DELTA * DELTA) + 4.0 / 29.0
        }
    }
    const XN: f64 = 0.95047;
    const YN: f64 = 1.0;
    const ZN: f64 = 1.08883;
    let fx = f(x / XN);
    let fy = f(y / YN);
    let fz = f(z / ZN);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn delta_e76(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dl = a[0] - b[0];
    let da = a[1] - b[1];
    let db = a[2] - b[2];
    (dl * dl + da * da + db * db).sqrt()
}

fn percentile_from_hist(hist: &[u32; 256], n: usize, p: f64) -> u8 {
    if n == 0 {
        return 0;
    }
    let need = ((n as f64) * p).ceil().max(1.0) as u64;
    let mut acc = 0u64;
    for (v, &c) in hist.iter().enumerate() {
        acc += u64::from(c);
        if acc >= need {
            return v as u8;
        }
    }
    255
}

fn round3(v: f64) -> f64 {
    (v * 1_000.0).round() / 1_000.0
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}
