//! Agent tools for game UI, input, and spatial audio on `aether.agent.v1` / MCP / HTTP:
//! - `ui_screen_set`: build or edit a UI screen from JSON data (or preset)
//! - `ui_bind_value`: bind/update values in the UI data model
//! - `ui_capture`: render the UI alone to a PNG with layout boxes and frame timing
//! - `ui_inspect`: inspect resolved widget rects, text runs, and data model
//! - `input_list_actions`: list contexts, actions, bindings, and active prompt glyphs
//! - `input_rebind`: rebind a keyboard, mouse, or gamepad action with conflict check & optional save
//! - `input_inject_test`: inject synthetic input events and measure event-to-action latency
//! - `audio_play_at`: trigger a spatial 3D sound at a point on a bus
//! - `audio_measure_loudness`: measure received dB SPL & geometry occlusion at a 3D point
//! - `audio_music_control`: play/crossfade/stop music stems and inspect bus ducking state

use crate::app::{encode_png_pub, hex_sha256_pub, NativeAgentSession};
use aether_core::audio::SfxPreset;
use aether_core::game_audio::{
    synth_music_stem, AudioBusId, GameAudioRuntime, MusicTrack, PlaySoundRequest,
};
use aether_core::game_input::{
    ActiveInputDevice, GameInputSystem, GamepadBtn, GamepadState, InputSourceKind, KeyCode,
    MouseBtn, RawInputEvent,
};
use aether_core::ui_font::{FontStack, GlyphAtlas};
use aether_core::ui_runtime::{
    rasterize_draw_list_software, UiDrawList, UiRuntime, UiScreenDoc, UiTheme, UiValue,
};
use aether_core::ui_widgets::{
    build_data_driven_hud_screen, emit_hud_overlay, emit_inventory_screen, emit_settings_screen,
    HudState, InventoryWidgetState, SettingsWidgetState,
};
use aether_render::UiRenderPass;
use schemars::r#gen::SchemaSettings;
use schemars::schema::{RootSchema, Schema, SchemaObject};
use schemars::visit::{visit_schema_object, Visitor};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub struct UiInputAudioHostState {
    pub fonts: FontStack,
    pub atlas: GlyphAtlas,
    pub ui: UiRuntime,
    pub hud: HudState,
    pub inventory: InventoryWidgetState,
    pub settings_ui: SettingsWidgetState,
    pub active_preset: Option<String>,
    pub ui_pass: Option<UiRenderPass>,
    pub input: GameInputSystem,
    pub audio: GameAudioRuntime,
}

impl Default for UiInputAudioHostState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiInputAudioHostState {
    pub fn new() -> Self {
        let mut ui = UiRuntime::new(build_data_driven_hud_screen());
        ui.data.set_i64("ammo_mag", 24);
        ui.data.set_i64("ammo_reserve", 90);
        ui.data.set_f32("health", 82.0);
        ui.data.set_f32("hud_ammo_alpha", 1.0);
        ui.data.set_bool("show_prompt", true);
        ui.data.set_text("interact_glyph", "F");
        ui.data.set_text("interact_verb", "Inspect Supply Crate");
        Self {
            fonts: FontStack::with_system_defaults(),
            atlas: GlyphAtlas::default(),
            ui,
            hud: HudState::default(),
            inventory: InventoryWidgetState::demo(),
            settings_ui: SettingsWidgetState::default(),
            active_preset: None,
            ui_pass: None,
            input: GameInputSystem::default(),
            audio: GameAudioRuntime::new(48_000),
        }
    }
}

// ============================================================================
// Typed Strict Schemas (`schemars` 0.8 Draft-07)
// ============================================================================

struct StrictVisitor;

impl Visitor for StrictVisitor {
    fn visit_schema_object(&mut self, schema: &mut SchemaObject) {
        if let Some(obj) = &mut schema.object {
            if !obj.properties.is_empty() && obj.additional_properties.is_none() {
                obj.additional_properties = Some(Box::new(Schema::Bool(false)));
            }
        }
        visit_schema_object(self, schema);
    }
}

fn strict_schema<T: JsonSchema>() -> RootSchema {
    let mut settings = SchemaSettings::draft07();
    settings.inline_subschemas = true;
    let mut root = settings.into_generator().into_root_schema_for::<T>();
    StrictVisitor.visit_root_schema(&mut root);
    root
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UiScreenSetArgs {
    /// Optional built-in preset screen: `"hud"`, `"inventory"`, `"settings"`, or `"data_hud"`.
    pub preset: Option<String>,
    /// Optional full `UiScreenDoc` JSON object to replace the active data-driven screen.
    pub screen: Option<Value>,
    /// Optional `UiTheme` JSON object override.
    pub theme: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UiBindValueArgs {
    /// Single key to bind (optional if `values` map is provided).
    pub key: Option<String>,
    /// Value for `key` (number, bool, string, array, or object).
    pub value: Option<Value>,
    /// Batch map of `{ key: value }` pairs to bind in one call.
    pub values: Option<BTreeMap<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UiCaptureArgs {
    /// Output width in pixels (`64..=3840`, default `1280`).
    pub width: Option<u32>,
    /// Output height in pixels (`64..=2160`, default `720`).
    pub height: Option<u32>,
    /// DPI scale factor (`0.5..=3.0`, default `1.0`).
    pub dpi_scale: Option<f32>,
    /// Clear backdrop color `[r, g, b, a]` in `0..=1`. Defaults to transparent `[0, 0, 0, 0]`.
    pub clear_color: Option<[f32; 4]>,
    /// Output `.png` path inside the project folder (default `evidence/ui/ui_capture.png`).
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UiInspectArgs {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub dpi_scale: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InputListActionsArgs {
    /// Optional context filter (`"on_foot"`, `"vehicle"`, `"build_mode"`, `"menu"`).
    pub context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InputRebindArgs {
    /// Input context name (e.g. `"on_foot"`, `"menu"`, `"vehicle"`, `"build_mode"`).
    pub context: String,
    /// Action name to rebind (e.g. `"interact"`, `"jump"`, `"reload"`).
    pub action: String,
    /// Source kind: `"key"`, `"mouse_button"`, or `"gamepad_button"`.
    pub source_kind: String,
    /// Source value name (e.g. `"g"`, `"space"`, `"left"`, `"rb"`, `"south"`).
    pub source_value: String,
    /// When `true`, swaps with a conflicting action in the same context instead of returning a conflict.
    pub allow_swap: Option<bool>,
    /// Optional project-relative `.json` path to save updated input settings atomically.
    pub save_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InputInjectTestArgs {
    /// Key name to press (e.g. `"f"`, `"space"`, `"g"`).
    pub key: Option<String>,
    /// Gamepad button name to press (e.g. `"south"`, `"north"`, `"rb"`).
    pub gamepad_button: Option<String>,
    /// Optional raw mouse delta `[dx, dy]`.
    pub mouse_delta: Option<[f32; 2]>,
    /// Frame delta time in seconds (`0.001..=0.25`, default `0.016`).
    pub dt: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AudioPlayAtArgs {
    /// Sound preset (`"impact"`, `"fire_crackle"`, `"chime"`, `"whoosh"`, `"footstep"`, `"tone"`).
    pub preset: Option<String>,
    /// Optional tone frequency in Hz when `preset == "tone"` (default `440.0`).
    pub freq_hz: Option<f32>,
    /// World 3D position `[x, y, z]`.
    pub position: [f32; 3],
    /// Mix bus name (default `"sfx_world"`).
    pub bus: Option<String>,
    /// Source loudness at 1 m in dB SPL (`20..=130`, default `88.0`).
    pub base_db_spl: Option<f32>,
    /// Whether to loop the voice (default `true` so loudness queries can sample it).
    pub looping: Option<bool>,
    /// Optional voice label.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AudioMeasureLoudnessArgs {
    /// 3D query point `[x, y, z]` where an AI creature or listener measures loudness.
    pub position: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AudioMusicControlArgs {
    /// Action: `"play"`, `"crossfade"`, `"stop"`, or `"status"`.
    pub action: String,
    /// Track label (e.g. `"exploration_a"`, `"tension_b"`).
    pub track_name: Option<String>,
    /// Fundamental frequency in Hz for procedural stem generation (default `196.0`).
    pub freq_hz: Option<f32>,
    /// Crossfade duration in seconds (default `2.0`).
    pub crossfade_s: Option<f32>,
    /// Optional bus gain override `[bus_name, gain_db]`.
    pub bus_gain_db: Option<(String, f32)>,
}

pub fn register_ui_input_audio_schemas(push: &mut impl FnMut(&'static str, &str, RootSchema)) {
    push(
        "ui_screen_set",
        "Build or replace the active UI screen from a JSON UiScreenDoc, theme, or preset (hud/inventory/settings).",
        strict_schema::<UiScreenSetArgs>(),
    );
    push(
        "ui_bind_value",
        "Bind or update one or more game values in the UI data model, immediately refreshing bound widgets.",
        strict_schema::<UiBindValueArgs>(),
    );
    push(
        "ui_capture",
        "Render the active UI screen alone (no 3D scene) to a PNG and return layout boxes, SHA-256, and timing.",
        strict_schema::<UiCaptureArgs>(),
    );
    push(
        "ui_inspect",
        "Inspect the resolved UI layout tree, pixel rects, text runs, and bound data values.",
        strict_schema::<UiInspectArgs>(),
    );
    push(
        "input_list_actions",
        "List input contexts, actions, axes, KBM/gamepad bindings, active device, and resolved UI prompt glyphs.",
        strict_schema::<InputListActionsArgs>(),
    );
    push(
        "input_rebind",
        "Rebind a keyboard, mouse, or gamepad action in a context with conflict detection and optional settings persistence.",
        strict_schema::<InputRebindArgs>(),
    );
    push(
        "input_inject_test",
        "Inject synthetic key, mouse, or gamepad events through the live input pipeline and return triggered actions and latency.",
        strict_schema::<InputInjectTestArgs>(),
    );
    push(
        "audio_play_at",
        "Trigger a spatial 3D sound at a world position on a mix bus, returning voice ID and received loudness.",
        strict_schema::<AudioPlayAtArgs>(),
    );
    push(
        "audio_measure_loudness",
        "Measure received sound loudness in dB SPL and geometry wall occlusion at any 3D world point (for AI hearing).",
        strict_schema::<AudioMeasureLoudnessArgs>(),
    );
    push(
        "audio_music_control",
        "Play, equal-power crossfade, stop, or inspect streaming music tracks and bus ducking levels.",
        strict_schema::<AudioMusicControlArgs>(),
    );
}

// ============================================================================
// Tool Handlers
// ============================================================================

fn find_project_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors() {
            if ancestor.join("Cargo.toml").is_file() && ancestor.join("crates").is_dir() {
                return ancestor.to_path_buf();
            }
        }
        return cwd;
    }
    PathBuf::from(".")
}

/// Validate that `rel` is a safe relative path inside one of `allowed_roots` with `allowed_ext`.
/// Returns `(normalized_project_rel_path, resolved_abs_path_under_project_root)`.
fn resolve_confined_path(
    rel: &str,
    allowed_roots: &[&str],
    allowed_ext: &str,
) -> Result<(String, PathBuf), String> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err("path must be relative to the project root".to_string());
    }
    let mut normal_parts: Vec<String> = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Normal(os) => normal_parts.push(os.to_string_lossy().to_string()),
            Component::CurDir => {}
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => {
                return Err("path must not contain '..' or root prefixes".to_string());
            }
        }
    }
    if normal_parts.len() < 2 {
        return Err(format!(
            "path '{rel}' must be inside one of the allowed directories: {allowed_roots:?}"
        ));
    }
    let root = normal_parts[0].to_ascii_lowercase();
    if !allowed_roots
        .iter()
        .any(|&allowed| root == allowed.to_ascii_lowercase())
    {
        return Err(format!(
            "path '{rel}' is outside allowed directories {allowed_roots:?}"
        ));
    }
    let ext_ok = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(allowed_ext));
    if !ext_ok {
        return Err(format!(
            "path '{rel}' must have '.{allowed_ext}' extension"
        ));
    }
    let norm_rel = normal_parts.join("/");
    let mut abs_path = find_project_root();
    for part in &normal_parts {
        abs_path.push(part);
    }
    Ok((norm_rel, abs_path))
}

fn json_to_ui_value(v: &Value) -> UiValue {
    match v {
        Value::Bool(b) => UiValue::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                UiValue::Int(i)
            } else {
                UiValue::Float(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => UiValue::Text(s.clone()),
        Value::Array(arr) => UiValue::List(arr.iter().map(json_to_ui_value).collect()),
        Value::Object(map) => UiValue::Map(
            map.iter()
                .map(|(k, val)| (k.clone(), json_to_ui_value(val)))
                .collect(),
        ),
        Value::Null => UiValue::Text(String::new()),
    }
}

fn build_active_draw_list(
    st: &mut UiInputAudioHostState,
    w: u32,
    h: u32,
    dpi_scale: f32,
) -> UiDrawList {
    let mut dl = UiDrawList::default();
    let theme = st.ui.screen.theme.clone();
    match st.active_preset.as_deref() {
        Some("hud") => {
            st.ui.resolved.clear();
            st.ui.rects_by_id.clear();
            emit_hud_overlay(
                &st.hud,
                &theme,
                w as f32,
                h as f32,
                dpi_scale,
                &st.fonts,
                &mut st.atlas,
                &mut dl,
            );
        }
        Some("inventory") => {
            st.ui.resolved.clear();
            st.ui.rects_by_id.clear();
            emit_inventory_screen(
                &st.inventory,
                &mut st.ui,
                &theme,
                w as f32,
                h as f32,
                dpi_scale,
                &st.fonts,
                &mut st.atlas,
                &mut dl,
            );
        }
        Some("settings") => {
            st.ui.resolved.clear();
            st.ui.rects_by_id.clear();
            emit_settings_screen(
                &st.settings_ui,
                &mut st.ui,
                &theme,
                w as f32,
                h as f32,
                dpi_scale,
                &st.fonts,
                &mut st.atlas,
                &mut dl,
            );
        }
        _ => {
            st.ui.resolve_and_build(
                w as f32,
                h as f32,
                dpi_scale,
                &st.fonts,
                &mut st.atlas,
                &mut dl,
            );
        }
    }
    dl
}

pub(crate) fn ui_screen_set_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: UiScreenSetArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid ui_screen_set args: {e}"))?;
    let st = session.ui_input_audio_mut();

    if let Some(preset) = &parsed.preset {
        match preset.as_str() {
            "hud" | "inventory" | "settings" => {
                st.active_preset = Some(preset.clone());
            }
            "data_hud" => {
                st.active_preset = None;
                st.ui.set_screen(build_data_driven_hud_screen());
            }
            other => {
                return Err(format!(
                    "unknown UI preset '{other}'; expected one of: hud, inventory, settings, data_hud"
                ));
            }
        }
    }
    if let Some(screen_val) = &parsed.screen {
        let doc: UiScreenDoc = serde_json::from_value(screen_val.clone())
            .map_err(|e| format!("invalid UiScreenDoc JSON: {e}"))?;
        st.active_preset = None;
        st.ui.set_screen(doc);
    }
    if let Some(theme_val) = &parsed.theme {
        let theme: UiTheme = serde_json::from_value(theme_val.clone())
            .map_err(|e| format!("invalid UiTheme JSON: {e}"))?;
        st.ui.screen.theme = theme;
    }

    Ok(json!({
        "ok": true,
        "screen_name": st.ui.screen.name,
        "active_preset": st.active_preset,
        "theme_name": st.ui.screen.theme.name,
    }))
}

pub(crate) fn ui_bind_value_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: UiBindValueArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid ui_bind_value args: {e}"))?;
    let st = session.ui_input_audio_mut();
    let mut updated = Vec::new();

    if let (Some(k), Some(v)) = (&parsed.key, &parsed.value) {
        let uv = json_to_ui_value(v);
        st.ui.data.set(k.clone(), uv);
        updated.push(k.clone());
    }
    if let Some(map) = &parsed.values {
        for (k, v) in map {
            st.ui.data.set(k.clone(), json_to_ui_value(v));
            updated.push(k.clone());
        }
    }
    if updated.is_empty() {
        return Err("provide either `key`+`value` or `values` object to ui_bind_value".to_string());
    }

    // Mirror common HUD fields so `hud` preset also reflects bindings immediately.
    if let Some(hp) = st.ui.data.get_f32("health") {
        st.hud.health = hp.clamp(0.0, st.hud.max_health);
    }
    if let Some(mag) = st.ui.data.get_f32("ammo_mag") {
        st.hud.ammo_mag = mag.max(0.0) as u32;
    }
    if let Some(res) = st.ui.data.get_f32("ammo_reserve") {
        st.hud.ammo_reserve = res.max(0.0) as u32;
    }
    if let Some(UiValue::Text(g)) = st.ui.data.get("interact_glyph") {
        st.hud.interact_glyph = g.clone();
    }

    Ok(json!({
        "ok": true,
        "updated_keys": updated,
        "total_bound_keys": st.ui.data.values.len(),
    }))
}

pub(crate) fn ui_capture_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: UiCaptureArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid ui_capture args: {e}"))?;
    let w = parsed.width.unwrap_or(1280).clamp(64, 3840);
    let h = parsed.height.unwrap_or(720).clamp(64, 2160);
    let dpi = parsed.dpi_scale.unwrap_or(1.0).clamp(0.5, 3.0);
    let clear = parsed.clear_color.unwrap_or([0.0, 0.0, 0.0, 0.0]);
    let rel_path = parsed
        .path
        .as_deref()
        .unwrap_or("evidence/ui/ui_capture.png");
    let (norm_rel_path, out_path) =
        resolve_confined_path(rel_path, &["evidence", "target"], "png")?;

    let (rgba, backend, cpu_ms, total_ms, quad_count, text_runs, layout_boxes) = {
        let (st, renderer) = session.ui_input_audio_and_renderer_mut();
        let dl = build_active_draw_list(st, w, h, dpi);
        let boxes: BTreeMap<String, [f32; 4]> = st
            .ui
            .rects_by_id
            .iter()
            .map(|(k, r)| (k.clone(), [r.x, r.y, r.w, r.h]))
            .collect();

        if let Some((device, queue)) = renderer.device_queue() {
            let pass = st.ui_pass.get_or_insert_with(|| UiRenderPass::new(device, queue));
            let (pixels, metrics) = pass.render_offscreen_rgba(
                device,
                queue,
                w,
                h,
                dpi,
                None,
                wgpu::Color {
                    r: f64::from(clear[0]),
                    g: f64::from(clear[1]),
                    b: f64::from(clear[2]),
                    a: f64::from(clear[3]),
                },
                &st.atlas,
                &dl,
            )?;
            (
                pixels,
                "gpu",
                metrics.cpu_ms,
                metrics.total_ms,
                metrics.quad_count,
                metrics.text_runs,
                boxes,
            )
        } else {
            let t0 = std::time::Instant::now();
            let clear_u8 = [
                (clear[0].clamp(0.0, 1.0) * 255.0) as u8,
                (clear[1].clamp(0.0, 1.0) * 255.0) as u8,
                (clear[2].clamp(0.0, 1.0) * 255.0) as u8,
                (clear[3].clamp(0.0, 1.0) * 255.0) as u8,
            ];
            let pixels = rasterize_draw_list_software(w, h, clear_u8, &st.atlas, &dl);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            (
                pixels,
                "software_fallback",
                ms,
                ms,
                dl.quads.len() as u32,
                dl.text_runs as u32,
                boxes,
            )
        }
    };

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create capture dir: {e}"))?;
    }
    let png = encode_png_pub(&rgba, w, h)?;
    let sha256 = hex_sha256_pub(&png);
    std::fs::write(&out_path, &png)
        .map_err(|e| format!("failed to write PNG '{}': {e}", out_path.display()))?;

    Ok(json!({
        "ok": true,
        "path": norm_rel_path,
        "sha256": sha256,
        "width": w,
        "height": h,
        "dpi_scale": dpi,
        "backend": backend,
        "ui_cpu_ms": cpu_ms,
        "ui_total_ms": total_ms,
        "quad_count": quad_count,
        "text_runs": text_runs,
        "layout_boxes": layout_boxes,
    }))
}

pub(crate) fn ui_inspect_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: UiInspectArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid ui_inspect args: {e}"))?;
    let w = parsed.width.unwrap_or(1920).clamp(64, 3840);
    let h = parsed.height.unwrap_or(1080).clamp(64, 2160);
    let dpi = parsed.dpi_scale.unwrap_or(1.0).clamp(0.5, 3.0);
    let st = session.ui_input_audio_mut();
    let dl = build_active_draw_list(st, w, h, dpi);
    Ok(json!({
        "ok": true,
        "screen_name": st.ui.screen.name,
        "active_preset": st.active_preset,
        "quad_count": dl.quads.len(),
        "text_runs": dl.text_runs,
        "resolved_nodes": st.ui.resolved,
        "data_model": st.ui.data.values,
    }))
}

pub(crate) fn input_list_actions_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: InputListActionsArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("invalid input_list_actions args: {e}"))?;
    let inp = &session.ui_input_audio_mut().input;
    let mut contexts = Vec::new();
    for ctx in &inp.map.contexts {
        if let Some(f) = &parsed.context {
            if &ctx.name != f {
                continue;
            }
        }
        let bindings: Vec<Value> = ctx
            .bindings
            .iter()
            .map(|b| {
                json!({
                    "action": b.action,
                    "source": b.source,
                    "label": b.source.display_label(inp.active_device),
                    "trigger": b.trigger,
                    "scale": b.scale,
                    "glyph": inp.glyph_for_action(&ctx.name, &b.action),
                })
            })
            .collect();
        contexts.push(json!({
            "name": ctx.name,
            "blocks_lower": ctx.blocks_lower,
            "bindings": bindings,
        }));
    }
    Ok(json!({
        "ok": true,
        "active_device": inp.active_device,
        "context_stack": inp.active_contexts(),
        "settings": inp.settings,
        "latency_stats": inp.latency_stats(),
        "contexts": contexts,
    }))
}

fn parse_input_source(kind: &str, value: &str) -> Result<InputSourceKind, String> {
    let k = kind.trim().to_ascii_lowercase();
    let v = value.trim().to_ascii_lowercase();
    match k.as_str() {
        "key" => {
            let key: KeyCode = serde_json::from_value(Value::String(v.clone()))
                .map_err(|_| format!("unknown key '{value}'; e.g. w, a, s, d, f, g, r, space, tab, escape"))?;
            Ok(InputSourceKind::Key(key))
        }
        "mouse_button" | "mouse" => {
            let btn: MouseBtn = serde_json::from_value(Value::String(v.clone()))
                .map_err(|_| format!("unknown mouse button '{value}'; expected left, right, middle, back, forward"))?;
            Ok(InputSourceKind::MouseButton(btn))
        }
        "gamepad_button" | "gamepad" => {
            let btn: GamepadBtn = serde_json::from_value(Value::String(v.clone()))
                .map_err(|_| format!("unknown gamepad button '{value}'; expected south, east, west, north, lb, rb, l3, r3, start, select, dpad_up/down/left/right"))?;
            Ok(InputSourceKind::GamepadButton(btn))
        }
        _ => Err(format!(
            "unknown source_kind '{kind}'; expected 'key', 'mouse_button', or 'gamepad_button'"
        )),
    }
}

pub(crate) fn input_rebind_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: InputRebindArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("invalid input_rebind args: {e}"))?;
    let source = parse_input_source(&parsed.source_kind, &parsed.source_value)?;
    // Validate save_path before applying mutation so disallowed paths always error cleanly.
    let save_target = match &parsed.save_path {
        Some(save_rel) => Some(resolve_confined_path(
            save_rel,
            &["evidence", "saves", "settings"],
            "json",
        )?),
        None => None,
    };
    let st = session.ui_input_audio_mut();
    let res = st.input.rebind(
        &parsed.context,
        &parsed.action,
        source.is_gamepad(),
        source,
        parsed.allow_swap.unwrap_or(false),
    )?;
    if res.applied {
        if let Some((_, abs_p)) = &save_target {
            st.input.settings.save_atomic(abs_p)?;
        }
        // Keep HUD interact glyph synced when interact is rebound
        if parsed.action == "interact" {
            let glyph = st.input.glyph_for_action(&parsed.context, "interact");
            st.hud.interact_glyph = glyph.label.clone();
            st.ui.data.set_text("interact_glyph", glyph.label);
        }
    }
    Ok(json!({
        "ok": true,
        "result": res,
        "saved_path": save_target.as_ref().map(|(rel, _)| rel.as_str()),
        "glyph": st.input.glyph_for_action(&parsed.context, &parsed.action),
    }))
}

pub(crate) fn input_inject_test_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: InputInjectTestArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("invalid input_inject_test args: {e}"))?;
    let st = session.ui_input_audio_mut();
    let ts = st.input.now_ns();

    if let Some(k) = &parsed.key {
        let InputSourceKind::Key(code) = parse_input_source("key", k)? else {
            unreachable!()
        };
        st.input.feed_event(RawInputEvent::Key {
            key: code,
            down: true,
            timestamp_ns: ts,
        });
    }
    if let Some(gb) = &parsed.gamepad_button {
        let InputSourceKind::GamepadButton(btn) = parse_input_source("gamepad_button", gb)? else {
            unreachable!()
        };
        let mut gp = GamepadState {
            connected: true,
            device_kind: ActiveInputDevice::GamepadXbox,
            ..Default::default()
        };
        gp.set_button(btn, true);
        st.input.feed_event(RawInputEvent::Gamepad(gp, ts));
    }
    if let Some([dx, dy]) = parsed.mouse_delta {
        st.input.feed_event(RawInputEvent::MouseDelta {
            dx,
            dy,
            timestamp_ns: ts,
        });
    }

    let dt = parsed.dt.unwrap_or(1.0 / 60.0).clamp(0.001, 0.25);
    let (events, axes) = st.input.step(dt);
    let look = st.input.consume_mouse_look(false);

    // Release injected digital key so subsequent calls start clean
    if let Some(k) = &parsed.key {
        if let Ok(InputSourceKind::Key(code)) = parse_input_source("key", k) {
            st.input.feed_event(RawInputEvent::Key {
                key: code,
                down: false,
                timestamp_ns: st.input.now_ns(),
            });
            let _ = st.input.step(0.016);
        }
    }

    Ok(json!({
        "ok": true,
        "events": events,
        "axes": axes,
        "mouse_look": look,
        "latency_stats": st.input.latency_stats(),
    }))
}

pub(crate) fn audio_play_at_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: AudioPlayAtArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("invalid audio_play_at args: {e}"))?;
    let bus = parsed
        .bus
        .as_deref()
        .and_then(AudioBusId::from_name)
        .unwrap_or(AudioBusId::World);
    let preset_str = parsed.preset.as_deref().unwrap_or("chime");
    let sr = 48_000u32;
    let samples = if preset_str.eq_ignore_ascii_case("tone") {
        let hz = parsed.freq_hz.unwrap_or(440.0).clamp(40.0, 8000.0);
        (0..sr as usize)
            .map(|i| (std::f32::consts::TAU * hz * (i as f32 / sr as f32)).sin() * 0.7)
            .collect()
    } else {
        let p = match preset_str.to_ascii_lowercase().as_str() {
            "impact" => SfxPreset::Impact,
            "fire_crackle" | "fire" => SfxPreset::FireCrackle,
            "whoosh" => SfxPreset::Whoosh,
            "footstep" => SfxPreset::Footstep,
            _ => SfxPreset::Chime,
        };
        aether_core::audio::synth_sfx(p, sr)
    };

    let (st, physics) = session.ui_input_audio_and_physics_mut();
    let voice_id = st.audio.play_sound_at(PlaySoundRequest {
        name: parsed
            .name
            .unwrap_or_else(|| format!("agent_sfx_{preset_str}")),
        bus,
        priority: 3,
        spatial: true,
        position: parsed.position,
        min_dist: 1.0,
        max_dist: 65.0,
        volume_db: 0.0,
        base_db_spl: parsed.base_db_spl.unwrap_or(88.0),
        pitch: 1.0,
        looping: parsed.looping.unwrap_or(true),
        samples,
        sample_rate: sr,
    });
    st.audio.update_acoustics(physics, 0.0);
    // Drive the real software stereo mixer so the host tool genuinely mixes PCM samples
    // and reports honest headless mixer telemetry (no OS audio device is attached in headless host).
    let mixed_frames = 1024usize;
    let pcm = st.audio.mix_stereo(mixed_frames);
    let rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
    let peak = pcm.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    let listener_report = st
        .audio
        .measure_loudness_at(st.audio.listener.position, Some(physics));

    Ok(json!({
        "ok": true,
        "voice_id": voice_id,
        "active_voices": st.audio.voices.len(),
        "live_audio_device_attached": false,
        "mixed_frames": mixed_frames,
        "mixed_rms_db": aether_core::game_audio::linear_to_db(rms),
        "mixed_peak": peak,
        "listener_loudness": listener_report,
    }))
}

pub(crate) fn audio_measure_loudness_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: AudioMeasureLoudnessArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("invalid audio_measure_loudness args: {e}"))?;
    let (st, physics) = session.ui_input_audio_and_physics_mut();
    let report = st.audio.measure_loudness_at(parsed.position, Some(physics));
    Ok(json!({
        "ok": true,
        "report": report,
    }))
}

pub(crate) fn audio_music_control_cmd(
    session: &mut NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    let parsed: AudioMusicControlArgs = serde_json::from_value(args.clone())
        .map_err(|e| format!("invalid audio_music_control args: {e}"))?;
    let st = session.ui_input_audio_mut();
    let sr = st.audio.sample_rate;

    if let Some((bus_name, db)) = &parsed.bus_gain_db {
        let bus = AudioBusId::from_name(bus_name)
            .ok_or_else(|| format!("unknown audio bus '{bus_name}'"))?;
        st.audio.set_bus_gain_db(bus, *db);
    }

    let mut mixed_frames = 0usize;
    let mut mixed_rms = 0.0f32;
    match parsed.action.as_str() {
        "play" => {
            let name = parsed.track_name.unwrap_or_else(|| "stem_a".to_string());
            let hz = parsed.freq_hz.unwrap_or(196.0).clamp(40.0, 2000.0);
            st.audio
                .music
                .play(MusicTrack::from_mono(name, synth_music_stem(hz, 4.0, sr), sr));
            mixed_frames = 2048;
            let pcm = st.audio.mix_stereo(mixed_frames);
            mixed_rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
        }
        "crossfade" => {
            let name = parsed.track_name.unwrap_or_else(|| "stem_b".to_string());
            let hz = parsed.freq_hz.unwrap_or(293.66).clamp(40.0, 2000.0);
            let dur = parsed.crossfade_s.unwrap_or(2.0).clamp(0.05, 30.0);
            st.audio.music.crossfade_to(
                MusicTrack::from_mono(name, synth_music_stem(hz, 4.0, sr), sr),
                dur,
            );
            // Advance the real stereo mixer by 25% of the crossfade (clamped) so crossfade progress
            // and blended stereo PCM RMS are genuinely exercised.
            mixed_frames = ((dur * 0.25) * sr as f32).clamp(512.0, 24_000.0) as usize;
            let pcm = st.audio.mix_stereo(mixed_frames);
            mixed_rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
        }
        "stop" => st.audio.music.stop(),
        "status" => {}
        other => {
            return Err(format!(
                "unknown music action '{other}'; expected play, crossfade, stop, or status"
            ));
        }
    }

    Ok(json!({
        "ok": true,
        "live_audio_device_attached": false,
        "mixed_frames": mixed_frames,
        "mixed_rms_db": aether_core::game_audio::linear_to_db(mixed_rms),
        "current_track": st.audio.music.current.as_ref().map(|t| t.name.clone()),
        "next_track": st.audio.music.next.as_ref().map(|t| t.name.clone()),
        "crossfade_progress": st.audio.music.crossfade_progress(),
        "music_bus_gain_db": st.audio.buses[AudioBusId::Music as usize].gain_db,
        "music_bus_duck_linear": st.audio.buses[AudioBusId::Music as usize].duck_linear,
    }))
}
