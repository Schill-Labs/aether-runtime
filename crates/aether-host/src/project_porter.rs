//! Seamless Unity & Unreal (plus Godot/Bevy) Full-Project Migration Engine.
//!
//! Deeply analyzes legal project directories or uploaded text bundles:
//! - Unity: `.meta` GUID index, `.unity` scenes, `.prefab` assets, `.mat` URP/Standard PBR
//!   materials, `.anim` YAML AnimationClips, `.cs` C# scripts -> Aether Blueprints.
//! - Unreal: `.uproject`, `Config/DefaultEngine.ini`, `.t3d` levels (cm Z-up LH -> m Y-up RH),
//!   companion JSON exports, `Source/*.h` / `Source/*.cpp` C++ classes -> Aether Blueprints.
//! - Godot (`.tscn`, `project.godot`, `.gd`) & Bevy (`.scn.ron`) support.
//! - Gracefully records binary packages (`.uasset`, `.umap`, `.unitypackage`, `.pak`) without
//!   aborting valid scenes/assets, and ships official 1-click Unity C# & Unreal Python exporters.

use crate::game_port::{PortedEntity, PortedLight, PortedScene};
use crate::unified_bridge::UnifiedBridge;
use aether_agent::ToolRuntime;
use aether_core::scripting::{
    ast_to_logic_graph, ast_to_source, parse_script_source, LogicContextHost, ScriptActionCall,
    ScriptBinOp, ScriptCompiler, ScriptExpr, ScriptHandler, ScriptModule, ScriptStmt,
    ScriptTrigger, ScriptVm,
};
use aether_core::world_doc::{
    CameraDef, EntityId, LightDef, LightKind, MaterialEdgeDef, MaterialGraphDef, MaterialId,
    MaterialNodeDef, MaterialShaderModel, MeshRef, ScriptComponentRef,
    Transform as UnifiedTransform, UnifiedEntity, UnifiedScene,
};
use aether_core::{CompareOp, LogicContext, LogicGraph, LogicNodeKind, LogicTrigger, MathOpKind};
use aether_render::{
    find_windows_dxc_exe, measure_capture_quality, Camera, DiagnosticMode, Light,
    MaterialCompileTarget, MaterialEdge, MaterialGraph, MaterialNode, MaterialNodeKind,
    MaterialParam, MaterialShadingModel, PointLight, RenderCameraDef, Renderer,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Component, Path};

const MAX_WALK_DEPTH: usize = 10;
const MAX_WALK_FILES: usize = 4096;
const MAX_ZIP_ENTRY_BYTES: usize = 64 * 1024 * 1024;

const SKIP_DIRS: &[&str] = &[
    "library",
    "temp",
    "intermediate",
    "saved",
    "binaries",
    ".git",
    "node_modules",
    "deriveddatacache",
    "obj",
    ".vs",
    ".idea",
    ".vscode",
];

// ============================================================================
// Public Data Structures
// ============================================================================

#[derive(Clone, Debug)]
pub struct PortedMaterial {
    pub name: String,
    pub guid: Option<String>,
    pub shader: String,
    pub albedo: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub emission: [f32; 3],
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub textures: HashMap<String, String>,
}

impl PortedMaterial {
    pub fn to_json(&self) -> Value {
        let sorted_textures: BTreeMap<&String, &String> = self.textures.iter().collect();
        json!({
            "name": self.name,
            "guid": self.guid,
            "shader": self.shader,
            "albedo": self.albedo,
            "metallic": self.metallic,
            "roughness": self.roughness,
            "emission": self.emission,
            "alpha_cutoff": self.alpha_cutoff,
            "double_sided": self.double_sided,
            "textures": sorted_textures,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PortedAnimKeyframe {
    pub time: f32,
    pub bone_path: String,
    pub property: String,
    pub value: [f32; 3],
}

impl PortedAnimKeyframe {
    pub fn to_json(&self) -> Value {
        json!({
            "time": self.time,
            "bone_path": self.bone_path,
            "property": self.property,
            "value": self.value,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PortedAnimation {
    pub name: String,
    pub duration_s: f32,
    pub keyframes: Vec<PortedAnimKeyframe>,
}

impl PortedAnimation {
    pub fn to_json(&self) -> Value {
        let keyframes: Vec<Value> = self.keyframes.iter().map(PortedAnimKeyframe::to_json).collect();
        json!({
            "name": self.name,
            "duration_s": self.duration_s,
            "keyframe_count": self.keyframes.len(),
            "keyframes": keyframes,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PortedBlueprintSpec {
    pub source_file: String,
    pub class_name: String,
    pub detected_patterns: Vec<String>,
    pub aether_nodes: Vec<Value>,
    pub physics_hint: Option<String>,
    pub anim_preset_hint: Option<String>,
}

impl PortedBlueprintSpec {
    pub fn to_json(&self) -> Value {
        json!({
            "source_file": self.source_file,
            "class_name": self.class_name,
            "detected_patterns": self.detected_patterns,
            "aether_nodes": self.aether_nodes,
            "physics_hint": self.physics_hint,
            "anim_preset_hint": self.anim_preset_hint,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ProjectMigrationReport {
    pub engine: String,
    pub project_name: String,
    pub source_root: String,
    pub scenes_parsed: Vec<String>,
    pub entities: Vec<PortedEntity>,
    pub lights: Vec<PortedLight>,
    pub camera: Option<Camera>,
    pub materials: Vec<PortedMaterial>,
    pub animations: Vec<PortedAnimation>,
    pub blueprints: Vec<PortedBlueprintSpec>,
    pub discovered_meshes: Vec<String>,
    pub discovered_hdrs: Vec<String>,
    pub discovered_textures: Vec<String>,
    pub binary_packages_detected: Vec<String>,
    pub auto_upgrades: Vec<String>,
    pub warnings: Vec<String>,
    pub ready_to_run: bool,
}

impl ProjectMigrationReport {
    pub fn suggested_camera(&self) -> Camera {
        if let Some(cam) = self.camera {
            return cam;
        }
        if self.entities.is_empty() {
            return Camera {
                eye: [6.0, 4.0, 8.0],
                target: [0.0, 1.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 400.0,
            };
        }
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for e in &self.entities {
            let p = Vec3::from_array(e.position);
            let s = e.scale.max(0.25);
            min = min.min(p - Vec3::splat(s));
            max = max.max(p + Vec3::splat(s));
        }
        let center = (min + max) * 0.5;
        let extent = (max - min).length().max(4.0);
        Camera {
            eye: (center + Vec3::new(extent * 0.75, extent * 0.45 + 1.5, extent * 0.95)).to_array(),
            target: center.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: (extent * 20.0).max(400.0),
        }
    }

    pub fn recommended_anim_preset(&self) -> Option<&str> {
        let mut best: Option<&str> = None;
        for bp in &self.blueprints {
            if let Some(hint) = bp.anim_preset_hint.as_deref() {
                if hint == "biped_shooter" {
                    return Some("biped_shooter");
                }
                if hint == "open_world_survival" {
                    best = Some("open_world_survival");
                } else if best.is_none() {
                    best = Some(hint);
                }
            }
        }
        best
    }

    pub fn to_json(&self) -> Value {
        let entities: Vec<Value> = self
            .entities
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "source_type": e.source_type,
                    "kind": e.kind,
                    "material": e.material,
                    "position": e.position,
                    "yaw": e.yaw,
                    "scale": e.scale,
                    "scripts": e.scripts,
                    "mesh_hint": e.mesh_hint,
                })
            })
            .collect();
        let lights: Vec<Value> = self
            .lights
            .iter()
            .map(|l| {
                json!({
                    "name": l.name,
                    "kind": l.kind,
                    "position": l.position,
                    "color": l.color,
                    "intensity": l.intensity,
                    "radius": l.radius,
                    "cast_shadows": l.cast_shadows,
                })
            })
            .collect();
        let camera_json = self.camera.map(|c| {
            json!({
                "eye": c.eye,
                "target": c.target,
                "up": c.up,
                "fovy_deg": c.fovy_deg,
                "znear": c.znear,
                "zfar": c.zfar,
            })
        });
        let materials: Vec<Value> = self.materials.iter().map(PortedMaterial::to_json).collect();
        let animations: Vec<Value> = self.animations.iter().map(PortedAnimation::to_json).collect();
        let blueprints: Vec<Value> = self
            .blueprints
            .iter()
            .map(PortedBlueprintSpec::to_json)
            .collect();

        json!({
            "engine": self.engine,
            "project_name": self.project_name,
            "source_root": self.source_root,
            "scenes_parsed": self.scenes_parsed,
            "entities": entities,
            "lights": lights,
            "camera": camera_json,
            "materials": materials,
            "animations": animations,
            "blueprints": blueprints,
            "discovered_meshes": self.discovered_meshes,
            "discovered_hdrs": self.discovered_hdrs,
            "discovered_textures": self.discovered_textures,
            "binary_packages_detected": self.binary_packages_detected,
            "auto_upgrades": self.auto_upgrades,
            "warnings": self.warnings,
            "ready_to_run": self.ready_to_run,
            "counts": {
                "scenes": self.scenes_parsed.len(),
                "entities": self.entities.len(),
                "lights": self.lights.len(),
                "materials": self.materials.len(),
                "animations": self.animations.len(),
                "blueprints": self.blueprints.len(),
                "meshes": self.discovered_meshes.len(),
                "hdrs": self.discovered_hdrs.len(),
                "textures": self.discovered_textures.len(),
                "binary_packages": self.binary_packages_detected.len(),
            },
            "recommended_anim_preset": self.recommended_anim_preset(),
        })
    }
}

// ============================================================================
// Core Entry Points
// ============================================================================

#[derive(Clone, Debug)]
struct ProjectEntry {
    rel_path: String,
    text: Option<String>,
}

/// Recursively scan a Unity, Unreal, Godot, Bevy, or `.aetherport` (dir or zip) project
/// and produce a complete `ProjectMigrationReport`.
pub fn port_project_directory(
    root: &Path,
    engine_hint: Option<&str>,
) -> Result<ProjectMigrationReport, String> {
    if !root.exists() {
        return Err(format!("project path does not exist: {}", root.display()));
    }

    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut top_dirs = BTreeSet::new();
    let mut hit_file_limit = false;

    if root.is_file() {
        let rel = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project_file")
            .to_string();
        let lower = rel.to_ascii_lowercase();
        if is_binary_package_path(&lower) {
            return Err(format!(
                "refused proprietary/DRM binary package '{}'; run AetherExportUnity.cs or aether_export_unreal.py inside the source editor",
                root.display()
            ));
        }

        let raw_bytes = fs::read(root).map_err(|e| format!("read {}: {e}", root.display()))?;
        let looks_like_zip = raw_bytes.starts_with(b"PK\x03\x04")
            || lower.ends_with(".zip")
            || lower.ends_with(".aetherport");
        if looks_like_zip {
            let zip_entries = read_zip_entries(&raw_bytes)?;
            for (zpath, zbytes) in zip_entries {
                if entries.len() >= MAX_WALK_FILES {
                    hit_file_limit = true;
                    break;
                }
                if path_contains_skipped_dir(&zpath) {
                    continue;
                }
                if let Some((first, _)) = zpath.split_once('/') {
                    top_dirs.insert(first.to_ascii_lowercase());
                }
                let text = if is_text_parseable(&zpath) {
                    String::from_utf8(zbytes).ok()
                } else {
                    None
                };
                entries.push(ProjectEntry {
                    rel_path: zpath,
                    text,
                });
            }
            if hit_file_limit {
                warnings.push(format!(
                    "Archive walk reached maximum scan budget ({MAX_WALK_FILES} files); remaining entries were skipped."
                ));
            }
        } else {
            let text = if is_text_parseable(&rel) {
                String::from_utf8(raw_bytes).ok()
            } else {
                None
            };
            entries.push(ProjectEntry {
                rel_path: rel,
                text,
            });
        }
    } else if root.is_dir() {
        walk_project_dir(
            root,
            root,
            0,
            &mut entries,
            &mut top_dirs,
            &mut hit_file_limit,
        )?;
        if hit_file_limit {
            warnings.push(format!(
                "Project walk reached maximum scan budget ({MAX_WALK_FILES} files); remaining files were skipped."
            ));
        }
    } else {
        return Err(format!(
            "project path is neither a directory nor a regular file: {}",
            root.display()
        ));
    }

    let default_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.strip_suffix(".aetherport")
                .or_else(|| s.strip_suffix(".zip"))
                .unwrap_or(s)
                .to_string()
        })
        .unwrap_or_else(|| "ImportedProject".to_string());

    analyze_project_entries(
        &entries,
        &top_dirs,
        root.display().to_string(),
        default_name,
        engine_hint,
        warnings,
    )
}

/// Collect parseable source/shader/script texts from a directory or `.aetherport` zip archive.
pub fn collect_project_text_sources(root: &Path) -> Result<Vec<(String, String)>, String> {
    if !root.exists() {
        return Err(format!("project path does not exist: {}", root.display()));
    }
    let mut out = Vec::new();
    if root.is_file() {
        let lower = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = fs::read(root).map_err(|e| format!("read {}: {e}", root.display()))?;
        if bytes.starts_with(b"PK\x03\x04") || lower.ends_with(".zip") || lower.ends_with(".aetherport") {
            let map = read_zip_entries(&bytes)?;
            for (k, v) in map {
                if is_text_parseable(&k) {
                    if let Ok(s) = String::from_utf8(v) {
                        out.push((k, s));
                    }
                }
            }
        } else if is_text_parseable(&lower) {
            if let Ok(s) = String::from_utf8(bytes) {
                out.push((lower, s));
            }
        }
        return Ok(out);
    }

    let mut entries = Vec::new();
    let mut top_dirs = BTreeSet::new();
    let mut hit_limit = false;
    walk_project_dir(root, root, 0, &mut entries, &mut top_dirs, &mut hit_limit)?;
    for e in entries {
        if let Some(t) = e.text {
            out.push((e.rel_path, t));
        }
    }
    Ok(out)
}

/// Migrate an in-memory bundle of `relative_path -> UTF-8 text` (for browser drag-and-drop
/// uploads via `/api/port/upload` or MCP `native_port_project`) using the exact same
/// Unity/Unreal/Godot/Bevy deep pipeline.
pub fn port_uploaded_bundle(
    files: &HashMap<String, String>,
    engine_hint: Option<&str>,
) -> Result<ProjectMigrationReport, String> {
    if files.is_empty() {
        return Err("uploaded project bundle is empty".into());
    }

    let mut keys: Vec<&String> = files.keys().collect();
    keys.sort();

    let mut entries = Vec::with_capacity(keys.len().min(MAX_WALK_FILES));
    let mut top_dirs = BTreeSet::new();
    let mut warnings = Vec::new();

    for key in keys {
        if entries.len() >= MAX_WALK_FILES {
            warnings.push(format!(
                "Uploaded bundle exceeded {MAX_WALK_FILES} files; remaining entries were skipped."
            ));
            break;
        }
        let Some(rel_path) = sanitize_relative_path(key) else {
            warnings.push(format!("Skipped unsafe or empty bundle path '{key}'."));
            continue;
        };
        if path_contains_skipped_dir(&rel_path) {
            continue;
        }
        if let Some((first, _)) = rel_path.split_once('/') {
            top_dirs.insert(first.to_ascii_lowercase());
        }
        let raw = &files[key];
        let text = if is_text_parseable(&rel_path) {
            Some(raw.clone())
        } else {
            None
        };
        entries.push(ProjectEntry { rel_path, text });
    }

    let default_name = infer_bundle_project_name(&entries);

    analyze_project_entries(
        &entries,
        &top_dirs,
        "uploaded://bundle".to_string(),
        default_name,
        engine_hint,
        warnings,
    )
}

/// Apply a `ProjectMigrationReport` directly into live Aether session state (`ToolRuntime` +
/// `LogicGraph`), spawning all ported entities, configuring the camera, and wiring synthesized
/// Blueprint logic chains.
pub fn apply_report_to_session_state(
    report: &ProjectMigrationReport,
    runtime: &mut ToolRuntime,
    blueprint: &mut LogicGraph,
) -> Value {
    *runtime = ToolRuntime::new();
    blueprint.nodes.clear();
    blueprint.edges.clear();

    // Index materials by lowercase name for smart PBR preset matching.
    let mut mat_by_name: HashMap<String, &PortedMaterial> = HashMap::new();
    for m in &report.materials {
        mat_by_name.insert(m.name.to_ascii_lowercase(), m);
    }

    let mut entities_spawned = 0usize;
    let mut scripts_attached = 0usize;
    let mut first_entity_id: u32 = 1;

    for ent in &report.entities {
        let created = runtime.call(
            "spawn",
            json!({
                "kind": ent.kind,
                "x": ent.position[0],
                "y": ent.position[1],
                "z": ent.position[2],
                "yaw": ent.yaw,
                "scale": ent.scale.clamp(0.1, 8.0),
                "tag": ent.name,
            }),
        );
        if let Ok(val) = created {
            if let Some(id) = val["id"].as_i64() {
                if entities_spawned == 0 && id > 0 {
                    first_entity_id = id as u32;
                }
                entities_spawned += 1;

                // Match ported material properties if a material matches the entity name/hint.
                let material_preset = mat_by_name
                    .get(&ent.name.to_ascii_lowercase())
                    .map(|m| map_pbr_to_aether_material(m))
                    .unwrap_or(ent.material);
                let _ = runtime.call(
                    "set_material",
                    json!({ "id": id, "material": material_preset }),
                );

                for script in &ent.scripts {
                    let lower = script.to_ascii_lowercase();
                    let builtin = if lower.contains("bob") || lower.contains("float") {
                        "bob"
                    } else if lower.contains("pulse") {
                        "pulse_scale"
                    } else {
                        "spin_y"
                    };
                    if runtime
                        .call("attach_script", json!({ "id": id, "name": builtin }))
                        .is_ok()
                    {
                        scripts_attached += 1;
                    }
                }
            }
        }
    }

    // Apply camera from report (or auto-framed from ported bounds).
    let cam = report.suggested_camera();
    let eye = Vec3::from_array(cam.eye);
    let dir = (Vec3::from_array(cam.target) - eye)
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z);
    runtime.world.camera.x = eye.x;
    runtime.world.camera.y = eye.y;
    runtime.world.camera.z = eye.z;
    runtime.world.camera.yaw = (-dir.x).atan2(-dir.z);
    runtime.world.camera.pitch = dir.y.clamp(-0.99, 0.99).asin();

    // Wire synthesized Blueprint nodes into `LogicGraph`.
    let mut next_node_id: u32 = 1;
    let mut blueprint_nodes_added = 0usize;
    let mut blueprint_edges_added = 0usize;

    for bp in &report.blueprints {
        let mut prev_id: Option<u32> = None;
        let mut prev_was_branch = false;

        for node_val in &bp.aether_nodes {
            let Some(kind) = json_value_to_logic_node(node_val, first_entity_id) else {
                continue;
            };
            let is_trigger = matches!(
                kind,
                LogicNodeKind::OnTick
                    | LogicNodeKind::OnBeginPlay
                    | LogicNodeKind::OnInputAction(_)
                    | LogicNodeKind::OnOverlap(_)
            );
            let is_branch = matches!(kind, LogicNodeKind::Branch);
            let id = next_node_id;
            next_node_id += 1;

            blueprint.add_node(id, kind);
            blueprint_nodes_added += 1;

            if !is_trigger {
                if let Some(pid) = prev_id {
                    let branch_match = if prev_was_branch { Some(true) } else { None };
                    blueprint.add_edge(pid, id, branch_match);
                    blueprint_edges_added += 1;
                }
            }
            prev_id = Some(id);
            prev_was_branch = is_branch;
        }
    }

    let world_hash = runtime
        .call("world_hash", json!({}))
        .ok()
        .and_then(|v| v.get("hash").cloned())
        .unwrap_or(Value::Null);

    json!({
        "ok": true,
        "engine": report.engine,
        "project_name": report.project_name,
        "entities_spawned": entities_spawned,
        "lights_ported": report.lights.len(),
        "materials_ported": report.materials.len(),
        "animations_ported": report.animations.len(),
        "scripts_attached": scripts_attached,
        "blueprint_nodes_added": blueprint_nodes_added,
        "blueprint_edges_added": blueprint_edges_added,
        "recommended_anim_preset": report.recommended_anim_preset(),
        "world_hash": world_hash,
        "ready_to_run": report.ready_to_run,
    })
}

// ============================================================================
// Directory Walking & Core Pipeline Orchestration
// ============================================================================

fn walk_project_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    entries: &mut Vec<ProjectEntry>,
    top_dirs: &mut BTreeSet<String>,
    hit_file_limit: &mut bool,
) -> Result<(), String> {
    if depth > MAX_WALK_DEPTH {
        return Ok(());
    }
    let read_dir = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    let mut children: Vec<_> = read_dir.filter_map(Result::ok).collect();
    children.sort_by_key(|e| e.file_name());

    for entry in children {
        if entries.len() >= MAX_WALK_FILES {
            *hit_file_limit = true;
            return Ok(());
        }
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        let lower_name = file_name.to_ascii_lowercase();

        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if SKIP_DIRS.contains(&lower_name.as_str()) {
                continue;
            }
            if depth == 0 {
                top_dirs.insert(lower_name);
            }
            walk_project_dir(root, &path, depth + 1, entries, top_dirs, hit_file_limit)?;
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let text = if is_text_parseable(&rel) {
                fs::read_to_string(&path).ok()
            } else {
                None
            };
            entries.push(ProjectEntry {
                rel_path: rel,
                text,
            });
        }
    }
    Ok(())
}

fn sanitize_relative_path(raw: &str) -> Option<String> {
    let normalized = raw.replace('\\', "/");
    let p = Path::new(&normalized);
    let mut parts = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                // A colon means a drive letter or an alternate data stream. `Path` only
                // reports `Prefix` for these on Windows, so reject them on every platform.
                if s.contains(':') {
                    return None;
                }
                if !s.is_empty() {
                    parts.push(s.to_string());
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn path_contains_skipped_dir(rel_path: &str) -> bool {
    let mut parts = rel_path.split('/').peekable();
    while let Some(seg) = parts.next() {
        if parts.peek().is_some() && SKIP_DIRS.contains(&seg.to_ascii_lowercase().as_str()) {
            return true;
        }
    }
    false
}

fn infer_bundle_project_name(entries: &[ProjectEntry]) -> String {
    for e in entries {
        let lower = e.rel_path.to_ascii_lowercase();
        if lower.ends_with(".uproject") {
            if let Some(stem) = Path::new(&e.rel_path).file_stem().and_then(|s| s.to_str()) {
                return stem.to_string();
            }
        }
    }
    if let Some(first) = entries.first() {
        if let Some((top, _)) = first.rel_path.split_once('/') {
            let l = top.to_ascii_lowercase();
            if !matches!(l.as_str(), "assets" | "source" | "config" | "content" | "scenes") {
                return top.to_string();
            }
        }
    }
    "UploadedProject".to_string()
}

fn is_text_parseable(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    lower.ends_with(".meta")
        || lower.ends_with(".unity")
        || lower.ends_with(".prefab")
        || lower.ends_with(".mat")
        || lower.ends_with(".anim")
        || lower.ends_with(".cs")
        || lower.ends_with(".uproject")
        || lower.ends_with(".ini")
        || lower.ends_with(".t3d")
        || lower.ends_with(".json")
        || lower.ends_with(".h")
        || lower.ends_with(".hpp")
        || lower.ends_with(".cpp")
        || lower.ends_with(".tscn")
        || lower.ends_with(".gd")
        || lower.ends_with("project.godot")
        || lower.ends_with(".ron")
        || lower.ends_with(".aether")
        || lower.ends_with(".shader")
        || lower.ends_with(".hlsl")
        || lower.ends_with(".cginc")
        || lower.ends_with(".usf")
        || lower.ends_with(".ush")
        || lower.ends_with(".wgsl")
}

fn analyze_project_entries(
    entries: &[ProjectEntry],
    top_dirs: &BTreeSet<String>,
    source_root: String,
    mut project_name: String,
    engine_hint: Option<&str>,
    mut warnings: Vec<String>,
) -> Result<ProjectMigrationReport, String> {
    let engine = detect_project_engine(entries, top_dirs, engine_hint)?;

    let mut scenes_parsed = Vec::new();
    let mut entities = Vec::new();
    let mut lights = Vec::new();
    let mut camera: Option<Camera> = None;
    let mut materials = Vec::new();
    let mut animations = Vec::new();
    let mut blueprints = Vec::new();
    let mut discovered_meshes = Vec::new();
    let mut discovered_hdrs = Vec::new();
    let mut discovered_textures = Vec::new();
    let mut binary_packages_detected = Vec::new();
    let mut extra_upgrades: Vec<String> = Vec::new();

    // ------------------------------------------------------------------------
    // Pass 1: Build Unity `.meta` GUID index + Discover assets & binary packages
    // ------------------------------------------------------------------------
    let mut guid_to_path: HashMap<String, String> = HashMap::new();
    let mut path_to_guid: HashMap<String, String> = HashMap::new();

    for entry in entries {
        let lower = entry.rel_path.to_ascii_lowercase();

        if lower.ends_with(".glb") || lower.ends_with(".gltf") || lower.ends_with(".obj") {
            discovered_meshes.push(entry.rel_path.clone());
        } else if lower.ends_with(".hdr") {
            discovered_hdrs.push(entry.rel_path.clone());
        } else if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            discovered_textures.push(entry.rel_path.clone());
        } else if is_binary_package_path(&lower) {
            binary_packages_detected.push(entry.rel_path.clone());
        } else if lower.ends_with(".meta") {
            if let Some(text) = entry.text.as_deref() {
                if let Some(guid) = extract_meta_guid(text) {
                    let asset_path = entry.rel_path[..entry.rel_path.len() - 5].to_string();
                    guid_to_path.insert(guid.to_ascii_lowercase(), asset_path.clone());
                    path_to_guid.insert(asset_path.to_ascii_lowercase(), guid);
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // Pass 2: Parse Project Metadata (`.uproject`, `DefaultEngine.ini`, `project.godot`, `manifest.json`)
    // ------------------------------------------------------------------------
    let mut aetherport_manifest_seen = false;
    for entry in entries {
        let lower = entry.rel_path.to_ascii_lowercase();
        let Some(text) = entry.text.as_deref() else {
            continue;
        };

        if lower == "manifest.json" || lower.ends_with("/manifest.json") {
            if let Ok(manifest) = serde_json::from_str::<AetherPortManifest>(text) {
                if manifest.format.starts_with("aetherport") {
                    aetherport_manifest_seen = true;
                    if !manifest.project_name.is_empty() {
                        project_name = manifest.project_name;
                    }
                    extra_upgrades.push(format!(
                        ".aetherport v1 Bundle Imported ({}, scale_to_meters={})",
                        manifest.coordinate_space, manifest.scale_to_meters
                    ));
                }
            }
        } else if lower.ends_with(".uproject") {
            parse_unreal_uproject(
                &entry.rel_path,
                text,
                &mut project_name,
                &mut extra_upgrades,
                &mut warnings,
            );
        } else if lower.ends_with("defaultengine.ini") {
            parse_unreal_default_engine_ini(text, &mut project_name, &mut extra_upgrades);
        } else if lower.ends_with("project.godot") {
            if let Some(name) = parse_godot_project_name(text) {
                project_name = name;
            }
        }
    }
    let _ = aetherport_manifest_seen;

    // ------------------------------------------------------------------------
    // Pass 3: Deep Engine Pipelines (Scenes, Materials, Shaders, Animations, Scripts, JSON, .aether)
    // ------------------------------------------------------------------------
    let mut aether_entries: Vec<&ProjectEntry> = Vec::new();
    let mut script_json_entries: Vec<&ProjectEntry> = Vec::new();

    for entry in entries {
        let lower = entry.rel_path.to_ascii_lowercase();
        let Some(text) = entry.text.as_deref() else {
            continue;
        };

        // Defer `.aether` and `scripts/*.json` until after companion JSON so we can merge cleanly.
        if lower.ends_with(".aether") {
            aether_entries.push(entry);
            continue;
        }
        if lower.ends_with(".json") && (lower.starts_with("scripts/") || lower.contains("/scripts/")) {
            script_json_entries.push(entry);
            continue;
        }

        // --- Unity Scenes & Prefabs ---
        if lower.ends_with(".unity") || lower.ends_with(".prefab") {
            match PortedScene::from_path_or_source(None, Some(text), Some("unity")) {
                Ok(mut scene) => {
                    resolve_unity_scene_guids(text, &guid_to_path, &mut scene.entities);
                    scenes_parsed.push(entry.rel_path.clone());
                    if camera.is_none() {
                        camera = scene.camera;
                    }
                    entities.extend(scene.entities);
                    lights.extend(scene.lights);
                    warnings.extend(scene.warnings);
                }
                Err(err) => {
                    warnings.push(format!("Unity YAML '{}' skipped: {err}", entry.rel_path));
                }
            }
        }
        // --- Unity PBR Materials ---
        else if lower.ends_with(".mat") {
            if let Some(mat) =
                parse_unity_material(&entry.rel_path, text, &guid_to_path, &path_to_guid)
            {
                materials.push(mat);
            }
        }
        // --- ShaderLab / HLSL / Unreal `.usf`/`.ush` Shaders ---
        else if lower.ends_with(".shader")
            || lower.ends_with(".hlsl")
            || lower.ends_with(".cginc")
            || lower.ends_with(".usf")
            || lower.ends_with(".ush")
            || lower.ends_with(".wgsl")
        {
            let lang = if lower.ends_with(".shader") {
                "shaderlab"
            } else if lower.ends_with(".usf") || lower.ends_with(".ush") {
                "unreal_mat"
            } else {
                "hlsl"
            };
            if let Ok(unit) = transpile_shader_to_material_graph(&entry.rel_path, lang, text) {
                let mut textures = HashMap::new();
                for (k, v) in &unit.material_graph_def.textures {
                    textures.insert(k.clone(), v.clone());
                }
                if !materials.iter().any(|m| m.name == unit.material_name) {
                    materials.push(PortedMaterial {
                        name: unit.material_name.clone(),
                        guid: None,
                        shader: format!("Transpiled/{}", unit.shading_model),
                        albedo: [
                            unit.material_graph_def.base_color[0],
                            unit.material_graph_def.base_color[1],
                            unit.material_graph_def.base_color[2],
                        ],
                        metallic: unit.material_graph_def.metallic,
                        roughness: unit.material_graph_def.roughness,
                        emission: unit.material_graph_def.emissive,
                        alpha_cutoff: unit.material_graph_def.alpha_cutoff,
                        double_sided: unit.material_graph_def.double_sided,
                        textures,
                    });
                }
                extra_upgrades.push(format!(
                    "Shader '{}' -> MaterialGraph ({} WGSL bytes, Naga-validated)",
                    entry.rel_path, unit.validated_wgsl_bytes
                ));
            }
        }
        // --- Unity YAML AnimationClips ---
        else if lower.ends_with(".anim") {
            if let Some(anim) = parse_unity_animation(&entry.rel_path, text) {
                animations.push(anim);
            }
        }
        // --- Unity C# Scripts ---
        else if lower.ends_with(".cs") {
            if let Some(bp) = analyze_csharp_script(&entry.rel_path, text) {
                blueprints.push(bp);
            }
        }
        // --- Unreal .t3d Level Exports ---
        else if lower.ends_with(".t3d") {
            match PortedScene::from_path_or_source(None, Some(text), Some("unreal")) {
                Ok(mut scene) => {
                    extract_unreal_t3d_post_hints(text, &mut extra_upgrades);
                    scene.entities.retain(|e| {
                        let c = e.source_type.to_ascii_lowercase();
                        !c.contains("postprocessvolume")
                            && !c.contains("exponentialheightfog")
                            && !c.contains("skyatmosphere")
                    });
                    scenes_parsed.push(entry.rel_path.clone());
                    if camera.is_none() {
                        camera = scene.camera;
                    }
                    entities.extend(scene.entities);
                    lights.extend(scene.lights);
                    warnings.extend(scene.warnings);
                }
                Err(err) => {
                    warnings.push(format!("Unreal .t3d '{}' skipped: {err}", entry.rel_path));
                }
            }
        }
        // --- Unreal C++ Source Files ---
        else if lower.ends_with(".cpp") || lower.ends_with(".h") || lower.ends_with(".hpp") {
            if let Some(bp) = analyze_unreal_cpp(&entry.rel_path, text) {
                blueprints.push(bp);
            }
        }
        // --- Companion JSON Exports (Unreal / Unity / Blueprint Graphs) ---
        else if lower.ends_with(".json") {
            if lower == "manifest.json"
                || lower.ends_with("/manifest.json")
                || lower.ends_with("parity_report.json")
                || lower.ends_with("parity/report.json")
            {
                continue;
            }
            parse_companion_json_export(
                &entry.rel_path,
                text,
                &engine,
                &mut project_name,
                &mut scenes_parsed,
                &mut entities,
                &mut lights,
                &mut camera,
                &mut materials,
                &mut animations,
                &mut blueprints,
            );
        }
        // --- Godot Scenes & GDScript ---
        else if lower.ends_with(".tscn") {
            match PortedScene::from_path_or_source(None, Some(text), Some("godot")) {
                Ok(scene) => {
                    scenes_parsed.push(entry.rel_path.clone());
                    if camera.is_none() {
                        camera = scene.camera;
                    }
                    entities.extend(scene.entities);
                    lights.extend(scene.lights);
                    warnings.extend(scene.warnings);
                }
                Err(err) => {
                    warnings.push(format!("Godot .tscn '{}' skipped: {err}", entry.rel_path));
                }
            }
        } else if lower.ends_with(".gd") {
            if let Some(bp) = analyze_gdscript(&entry.rel_path, text) {
                blueprints.push(bp);
            }
        }
        // --- Bevy RON Scenes ---
        else if lower.ends_with(".scn.ron") || lower.ends_with(".ron") {
            if let Ok(scene) = PortedScene::from_path_or_source(None, Some(text), Some("bevy")) {
                scenes_parsed.push(entry.rel_path.clone());
                if camera.is_none() {
                    camera = scene.camera;
                }
                entities.extend(scene.entities);
                lights.extend(scene.lights);
                warnings.extend(scene.warnings);
            }
        }
    }

    // Parse `.aether` scene files (UnifiedScene::from_aether_text) & merge non-duplicate items
    for entry in aether_entries {
        if let Some(text) = entry.text.as_deref() {
            match UnifiedScene::from_aether_text(text) {
                Ok(uscene) => {
                    scenes_parsed.push(entry.rel_path.clone());
                    if (project_name == "ImportedProject" || project_name == "UploadedProject")
                        && !uscene.name.is_empty()
                    {
                        project_name = uscene.name.clone();
                    }
                    for mat in uscene.materials.values() {
                        if !materials.iter().any(|m| m.name == mat.name) {
                            let mut texs = HashMap::new();
                            for (k, v) in &mat.textures {
                                texs.insert(k.clone(), v.clone());
                            }
                            materials.push(PortedMaterial {
                                name: mat.name.clone(),
                                guid: None,
                                shader: format!("Aether/{:?}", mat.shader_model),
                                albedo: [mat.base_color[0], mat.base_color[1], mat.base_color[2]],
                                metallic: mat.metallic,
                                roughness: mat.roughness,
                                emission: mat.emissive,
                                alpha_cutoff: mat.alpha_cutoff,
                                double_sided: mat.double_sided,
                                textures: texs,
                            });
                        }
                    }
                    let port_eng = match engine.as_str() {
                        "unity" => crate::game_port::PortEngine::Unity,
                        "unreal" => crate::game_port::PortEngine::Unreal,
                        "godot" => crate::game_port::PortEngine::Godot,
                        _ => crate::game_port::PortEngine::Bevy,
                    };
                    if let Ok(ps) = crate::game_port::ported_scene_from_aether(&entry.rel_path, text, port_eng) {
                        if camera.is_none() {
                            camera = ps.camera;
                        }
                        for ent in ps.entities {
                            if !entities.iter().any(|e| e.name == ent.name) {
                                entities.push(ent);
                            }
                        }
                        for lgt in ps.lights {
                            if !lights.iter().any(|l| l.name == lgt.name) {
                                lights.push(lgt);
                            }
                        }
                    }
                }
                Err(err) => {
                    warnings.push(format!(".aether scene '{}' skipped: {err}", entry.rel_path));
                }
            }
        }
    }

    // Parse `scripts/*.json` blueprint/material dumps (deduplicating against companion JSON)
    for entry in script_json_entries {
        if let Some(text) = entry.text.as_deref() {
            if let Ok(val) = serde_json::from_str::<Value>(text) {
                if val.get("expressions").is_some() || val.get("shading_model").is_some() {
                    if let Ok(unit) = transpile_shader_to_material_graph(&entry.rel_path, "unreal_mat", text) {
                        if !materials.iter().any(|m| m.name == unit.material_name) {
                            materials.push(PortedMaterial {
                                name: unit.material_name.clone(),
                                guid: None,
                                shader: format!("Transpiled/{}", unit.shading_model),
                                albedo: [
                                    unit.material_graph_def.base_color[0],
                                    unit.material_graph_def.base_color[1],
                                    unit.material_graph_def.base_color[2],
                                ],
                                metallic: unit.material_graph_def.metallic,
                                roughness: unit.material_graph_def.roughness,
                                emission: unit.material_graph_def.emissive,
                                alpha_cutoff: unit.material_graph_def.alpha_cutoff,
                                double_sided: unit.material_graph_def.double_sided,
                                textures: HashMap::new(),
                            });
                        }
                    }
                } else if let Some(bp) = parse_single_blueprint_json(&entry.rel_path, &val) {
                    if !blueprints.iter().any(|b| b.class_name == bp.class_name) {
                        blueprints.push(bp);
                    }
                }
            }
        }
    }

    // Graceful note for any binary engine packages detected (never abort valid project content!)
    if !binary_packages_detected.is_empty() {
        let count = binary_packages_detected.len();
        let companion_hint = if engine == "unity" {
            "AetherExportUnity.cs (Menu: Aether Engine -> Export Project to Aether Studio)"
        } else if engine == "unreal" {
            "aether_export_unreal.py (Unreal Editor Python Script)"
        } else {
            "the 1-click official companion export script (AetherExportUnity.cs / aether_export_unreal.py)"
        };
        warnings.push(format!(
            "Detected {count} proprietary binary package(s) (.uasset/.umap/.unitypackage/.pak). \
             They were safely skipped without blocking migration; run {companion_hint} inside the \
             source editor to legally export their geometry, materials, and Blueprint graphs."
        ));
    }

    let mut auto_upgrades = vec![
        "BC7 4x VRAM GPU Texture Compression".to_string(),
        "DX12 DXR 1.1 Hardware Ray-Traced GI & Reflections".to_string(),
        "Hi-Z MicroMesh Occlusion Culling".to_string(),
        "Troy Sobotka AgX Filmic Cinema Post".to_string(),
        "Coordinate System Auto-Converted to Aether RH Y-up Meters".to_string(),
    ];
    if !materials.is_empty() && engine == "unity" {
        extra_upgrades.push(
            "Unity Smoothness -> Aether Metallic-Roughness PBR Pipeline Auto-Converted".to_string(),
        );
    }
    for up in extra_upgrades {
        if !auto_upgrades.contains(&up) {
            auto_upgrades.push(up);
        }
    }

    let ready_to_run = !scenes_parsed.is_empty()
        || !entities.is_empty()
        || !lights.is_empty()
        || !materials.is_empty()
        || !animations.is_empty()
        || !blueprints.is_empty()
        || !discovered_meshes.is_empty();

    Ok(ProjectMigrationReport {
        engine,
        project_name,
        source_root,
        scenes_parsed,
        entities,
        lights,
        camera,
        materials,
        animations,
        blueprints,
        discovered_meshes,
        discovered_hdrs,
        discovered_textures,
        binary_packages_detected,
        auto_upgrades,
        warnings,
        ready_to_run,
    })
}

fn is_binary_package_path(lower: &str) -> bool {
    lower.ends_with(".uasset")
        || lower.ends_with(".umap")
        || lower.ends_with(".unitypackage")
        || lower.ends_with(".pak")
        || lower.ends_with(".ucas")
        || lower.ends_with(".utoc")
        || lower.ends_with(".assetbundle")
}

fn detect_project_engine(
    entries: &[ProjectEntry],
    top_dirs: &BTreeSet<String>,
    engine_hint: Option<&str>,
) -> Result<String, String> {
    if let Some(hint) = engine_hint {
        match hint.trim().to_ascii_lowercase().as_str() {
            "unity" | "unity3d" => return Ok("unity".into()),
            "unreal" | "ue" | "ue4" | "ue5" | "t3d" => return Ok("unreal".into()),
            "godot" | "tscn" => return Ok("godot".into()),
            "bevy" | "ron" => return Ok("bevy".into()),
            "mixed" => return Ok("mixed".into()),
            "" | "auto" => {}
            other => {
                return Err(format!(
                    "unsupported project engine hint '{other}' (expected unity|unreal|godot|bevy|mixed|auto)"
                ));
            }
        }
    }

    // Check `.aetherport` `manifest.json` first so Unreal bundles with `assets/` aren't misclassified as Unity.
    let mut is_aetherport_bundle = false;
    for e in entries {
        let lower = e.rel_path.to_ascii_lowercase();
        if lower == "manifest.json" || lower.ends_with("/manifest.json") {
            if let Some(text) = e.text.as_deref() {
                if let Ok(manifest) = serde_json::from_str::<AetherPortManifest>(text) {
                    if manifest.format.starts_with("aetherport") {
                        is_aetherport_bundle = true;
                        let eng = manifest.source_engine.trim().to_ascii_lowercase();
                        if matches!(eng.as_str(), "unity" | "unreal" | "godot" | "bevy") {
                            return Ok(eng);
                        }
                    }
                }
            }
        }
    }

    let mut has_unity = !is_aetherport_bundle
        && (top_dirs.contains("projectsettings") || top_dirs.contains("assets"));
    let mut has_unreal = false;
    let mut has_godot = false;
    let mut has_bevy = false;

    for e in entries {
        let lower = e.rel_path.to_ascii_lowercase();
        if (!is_aetherport_bundle && lower.starts_with("assets/"))
            || lower.starts_with("projectsettings/")
            || lower.ends_with(".unity")
            || lower.ends_with(".prefab")
            || lower.ends_with(".mat")
            || lower.ends_with(".anim")
            || lower.ends_with(".meta")
            || lower.ends_with(".cs")
            || lower.ends_with(".shader")
            || lower.ends_with(".unitypackage")
        {
            has_unity = true;
        }
        if lower.ends_with(".uproject")
            || lower.ends_with(".t3d")
            || lower.ends_with(".uasset")
            || lower.ends_with(".umap")
            || lower.ends_with("defaultengine.ini")
            || lower.ends_with(".usf")
            || lower.ends_with(".ush")
        {
            has_unreal = true;
        }
        if (lower.ends_with(".cpp") || lower.ends_with(".h") || lower.ends_with(".hpp"))
            && (lower.starts_with("source/")
                || e.text.as_deref().is_some_and(|t| {
                    t.contains("UCLASS")
                        || t.contains("AActor")
                        || t.contains("ACharacter")
                        || t.contains("UPROPERTY")
                        || t.contains("CoreMinimal.h")
                }))
        {
            has_unreal = true;
        }
        if lower.ends_with(".tscn") || lower.ends_with("project.godot") || lower.ends_with(".gd") {
            has_godot = true;
        }
        if lower.ends_with(".scn.ron")
            || (lower.ends_with(".ron")
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.contains("entities:") || t.contains("Transform(")))
        {
            has_bevy = true;
        }
        if lower.ends_with(".json") {
            if let Some(text) = e.text.as_deref() {
                if let Ok(val) = serde_json::from_str::<Value>(text) {
                    if let Some(eng) = val.get("engine").and_then(Value::as_str) {
                        match eng.to_ascii_lowercase().as_str() {
                            "unity" => has_unity = true,
                            "unreal" | "ue4" | "ue5" => has_unreal = true,
                            "godot" => has_godot = true,
                            "bevy" => has_bevy = true,
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    let count = usize::from(has_unity)
        + usize::from(has_unreal)
        + usize::from(has_godot)
        + usize::from(has_bevy);

    if count > 1 {
        Ok("mixed".into())
    } else if has_unity {
        Ok("unity".into())
    } else if has_unreal {
        Ok("unreal".into())
    } else if has_godot {
        Ok("godot".into())
    } else if has_bevy {
        Ok("bevy".into())
    } else {
        Ok("mixed".into())
    }
}

// ============================================================================
// Unity Deep Pipeline Helpers
// ============================================================================

fn extract_meta_guid(text: &str) -> Option<String> {
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("guid:") {
            let guid = rest.trim().trim_matches('"').trim_matches('\'');
            if !guid.is_empty() {
                return Some(guid.to_string());
            }
        }
    }
    None
}

fn extract_guid_from_inline(text: &str) -> Option<String> {
    let idx = text.find("guid:")?;
    let after = text[idx + "guid:".len()..].trim_start();
    let token: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if token.is_empty() || token == "0" {
        None
    } else {
        Some(token)
    }
}

fn extract_unity_file_id_local(rest: &str) -> Option<String> {
    let idx = rest.find("fileID:")?;
    let after = rest[idx + "fileID:".len()..].trim_start();
    let id: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    (!id.is_empty()).then_some(id)
}

/// Resolve `guid:` references in parsed Unity scene/prefab entities using the `.meta` GUID index.
/// Resolves scripts (`m_Script`), meshes (`MeshFilter`/`SkinnedMeshRenderer`), and materials.
fn resolve_unity_scene_guids(
    yaml_text: &str,
    guid_to_path: &HashMap<String, String>,
    entities: &mut [PortedEntity],
) {
    // Map GameObject fileID -> GameObject name, mesh path, and material paths.
    let mut go_names: HashMap<String, String> = HashMap::new();
    let mut go_mesh: HashMap<String, String> = HashMap::new();
    let mut go_materials: HashMap<String, Vec<String>> = HashMap::new();

    for section in yaml_text.split("--- !u!") {
        let section = section.trim();
        if section.is_empty() || section.starts_with('%') {
            continue;
        }
        let mut lines = section.lines();
        let header = lines.next().unwrap_or("");
        let mut parts = header.split_whitespace();
        let class_id = parts.next().unwrap_or("");
        let file_id = parts
            .find_map(|tok| tok.strip_prefix('&'))
            .unwrap_or("")
            .to_string();
        let body: Vec<&str> = lines.collect();

        match class_id {
            "1" => {
                if let Some(name) = body
                    .iter()
                    .find_map(|l| l.trim().strip_prefix("m_Name:"))
                    .map(|s| s.trim().trim_matches('"').to_string())
                {
                    go_names.insert(file_id, name);
                }
            }
            "33" | "137" => {
                // MeshFilter (33) or SkinnedMeshRenderer (137)
                let mut go_id = String::new();
                let mut mesh_guid = None;
                let mut mat_guids = Vec::new();
                let mut in_mats = false;
                for line in &body {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("m_GameObject:") {
                        if let Some(fid) = extract_unity_file_id_local(rest) {
                            go_id = fid;
                        }
                    } else if let Some(rest) = t.strip_prefix("m_Mesh:") {
                        mesh_guid = extract_guid_from_inline(rest);
                    } else if t.starts_with("m_Materials:") {
                        in_mats = true;
                        if let Some(g) = extract_guid_from_inline(t) {
                            mat_guids.push(g);
                        }
                    } else if in_mats {
                        if t.starts_with('-') {
                            if let Some(g) = extract_guid_from_inline(t) {
                                mat_guids.push(g);
                            }
                        } else if !t.is_empty() {
                            in_mats = false;
                        }
                    }
                }
                if !go_id.is_empty() {
                    if let Some(g) = mesh_guid {
                        let resolved = guid_to_path
                            .get(&g.to_ascii_lowercase())
                            .cloned()
                            .unwrap_or_else(|| format!("guid:{g}"));
                        go_mesh.insert(go_id.clone(), resolved);
                    }
                    if !mat_guids.is_empty() {
                        let resolved_mats: Vec<String> = mat_guids
                            .into_iter()
                            .map(|g| {
                                guid_to_path
                                    .get(&g.to_ascii_lowercase())
                                    .cloned()
                                    .unwrap_or_else(|| format!("guid:{g}"))
                            })
                            .collect();
                        go_materials.entry(go_id).or_default().extend(resolved_mats);
                    }
                }
            }
            "23" => {
                // MeshRenderer
                let mut go_id = String::new();
                let mut mat_guids = Vec::new();
                let mut in_mats = false;
                for line in &body {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("m_GameObject:") {
                        if let Some(fid) = extract_unity_file_id_local(rest) {
                            go_id = fid;
                        }
                    } else if t.starts_with("m_Materials:") {
                        in_mats = true;
                        if let Some(g) = extract_guid_from_inline(t) {
                            mat_guids.push(g);
                        }
                    } else if in_mats {
                        if t.starts_with('-') {
                            if let Some(g) = extract_guid_from_inline(t) {
                                mat_guids.push(g);
                            }
                        } else if !t.is_empty() {
                            in_mats = false;
                        }
                    }
                }
                if !go_id.is_empty() && !mat_guids.is_empty() {
                    let resolved_mats: Vec<String> = mat_guids
                        .into_iter()
                        .map(|g| {
                            guid_to_path
                                .get(&g.to_ascii_lowercase())
                                .cloned()
                                .unwrap_or_else(|| format!("guid:{g}"))
                        })
                        .collect();
                    go_materials.entry(go_id).or_default().extend(resolved_mats);
                }
            }
            _ => {}
        }
    }

    // Build GameObject name -> mesh / material lookup for attaching to PortedEntity.
    let mut name_to_mesh: HashMap<String, String> = HashMap::new();
    for (go_id, mesh_path) in go_mesh {
        if let Some(go_name) = go_names.get(&go_id) {
            name_to_mesh.insert(go_name.clone(), mesh_path);
        }
    }
    let mut name_to_mat: HashMap<String, String> = HashMap::new();
    for (go_id, mats) in go_materials {
        if let (Some(go_name), Some(first_mat)) = (go_names.get(&go_id), mats.first()) {
            name_to_mat.insert(go_name.clone(), first_mat.clone());
        }
    }

    for ent in entities.iter_mut() {
        // Resolve script GUIDs inside `ent.scripts`.
        for script in &mut ent.scripts {
            if let Some(g) = extract_guid_from_inline(script) {
                if let Some(resolved) = guid_to_path.get(&g.to_ascii_lowercase()) {
                    *script = resolved.clone();
                }
            }
        }
        // Attach resolved mesh hint if missing.
        if ent.mesh_hint.is_none() {
            if let Some(mesh_path) = name_to_mesh.get(&ent.name) {
                ent.mesh_hint = Some(mesh_path.clone());
            }
        }
        // Refine material preset if a resolved material path gives a stronger hint.
        if let Some(mat_path) = name_to_mat.get(&ent.name) {
            let m = mat_path.to_ascii_lowercase();
            if m.contains("gold") || m.contains("emiss") || m.contains("glow") {
                ent.material = "gold_emit";
            } else if m.contains("glass") || m.contains("teal") || m.contains("water") {
                ent.material = "teal_glass";
            } else if m.contains("ice") || m.contains("crystal") || m.contains("frost") {
                ent.material = "ice";
            } else if m.contains("ember") || m.contains("lava") || m.contains("fire") {
                ent.material = "ember";
            } else if m.contains("ceramic") || m.contains("marble") || m.contains("stone") {
                ent.material = "ceramic";
            }
        }
    }
}

/// Parse a Unity `.mat` YAML material (URP Lit, HDRP, or Built-in Standard).
fn parse_unity_material(
    rel_path: &str,
    text: &str,
    guid_to_path: &HashMap<String, String>,
    path_to_guid: &HashMap<String, String>,
) -> Option<PortedMaterial> {
    let fallback_name = Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("UnityMaterial")
        .to_string();

    let mut name = fallback_name;
    let guid = path_to_guid.get(&rel_path.to_ascii_lowercase()).cloned();
    let mut shader_guid: Option<String> = None;
    let mut is_urp = false;
    let mut is_standard = false;

    let mut albedo = [0.8f32, 0.8, 0.8];
    let mut metallic = 0.0f32;
    let mut roughness = 0.5f32;
    let mut emission = [0.0f32, 0.0, 0.0];
    let mut alpha_cutoff = 0.5f32;
    let mut double_sided = false;
    let mut textures: HashMap<String, String> = HashMap::new();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum MatSection {
        None,
        TexEnvs,
        Floats,
        Colors,
    }
    let mut section = MatSection::None;
    let mut pending_tex_slot: Option<String> = None;
    let mut pending_color_key: Option<String> = None;

    for raw in text.lines() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(rest) = t.strip_prefix("m_Name:") {
            let parsed = rest.trim().trim_matches('"').trim_matches('\'');
            if !parsed.is_empty() {
                name = parsed.to_string();
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("m_Shader:") {
            shader_guid = extract_guid_from_inline(rest);
            continue;
        }
        if t.starts_with("m_TexEnvs:") {
            section = MatSection::TexEnvs;
            pending_tex_slot = None;
            continue;
        }
        if t.starts_with("m_Floats:") || t.starts_with("m_Ints:") {
            section = MatSection::Floats;
            pending_tex_slot = None;
            pending_color_key = None;
            continue;
        }
        if t.starts_with("m_Colors:") {
            section = MatSection::Colors;
            pending_tex_slot = None;
            pending_color_key = None;
            continue;
        }
        if t.starts_with("stringTagMap:") || t.starts_with("disabledShaderPasses:") {
            section = MatSection::None;
            continue;
        }

        match section {
            MatSection::TexEnvs => {
                if let Some(after_dash) = t.strip_prefix("- ") {
                    if let Some((slot, _)) = after_dash.split_once(':') {
                        let slot = slot.trim().to_string();
                        if slot == "_BaseMap" {
                            is_urp = true;
                        } else if slot == "_MainTex" {
                            is_standard = true;
                        }
                        pending_tex_slot = Some(slot);
                    }
                } else if let Some(rest) = t.strip_prefix("m_Texture:") {
                    if let (Some(slot), Some(g)) = (pending_tex_slot.as_ref(), extract_guid_from_inline(rest)) {
                        let resolved = guid_to_path
                            .get(&g.to_ascii_lowercase())
                            .cloned()
                            .unwrap_or_else(|| format!("guid:{g}"));
                        textures.insert(slot.clone(), resolved);
                    }
                }
            }
            MatSection::Floats => {
                if let Some(after_dash) = t.strip_prefix("- ") {
                    if let Some((k, v)) = after_dash.split_once(':') {
                        let key = k.trim();
                        if let Ok(val) = v.trim().parse::<f32>() {
                            match key {
                                "_Metallic" => metallic = val.clamp(0.0, 1.0),
                                "_Smoothness" => {
                                    is_urp = true;
                                    roughness = (1.0 - val).clamp(0.04, 1.0);
                                }
                                "_Glossiness" | "_GlossMapScale" => {
                                    is_standard = true;
                                    roughness = (1.0 - val).clamp(0.04, 1.0);
                                }
                                "_Roughness" => roughness = val.clamp(0.04, 1.0),
                                "_Cutoff" => alpha_cutoff = val.clamp(0.0, 1.0),
                                "_Cull" if val <= 0.5 => {
                                    double_sided = true;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            MatSection::Colors => {
                if let Some(after_dash) = t.strip_prefix("- ") {
                    if let Some((k, v)) = after_dash.split_once(':') {
                        let key = k.trim();
                        if key == "_BaseColor" {
                            is_urp = true;
                        } else if key == "_Color" {
                            is_standard = true;
                        }
                        if let Some(rgb) = parse_yaml_rgba(v) {
                            match key {
                                "_BaseColor" | "_Color" => albedo = rgb,
                                "_EmissionColor" => emission = rgb,
                                _ => {}
                            }
                            pending_color_key = None;
                        } else {
                            pending_color_key = Some(key.to_string());
                        }
                    }
                } else if let Some(key) = pending_color_key.clone() {
                    if let Some(rgb) = parse_yaml_rgba(t) {
                        match key.as_str() {
                            "_BaseColor" | "_Color" => albedo = rgb,
                            "_EmissionColor" => emission = rgb,
                            _ => {}
                        }
                        pending_color_key = None;
                    }
                }
            }
            MatSection::None => {}
        }
    }

    let shader = shader_guid
        .and_then(|g| guid_to_path.get(&g.to_ascii_lowercase()).cloned())
        .unwrap_or_else(|| {
            if is_urp {
                "Universal Render Pipeline/Lit".to_string()
            } else if is_standard {
                "Standard".to_string()
            } else {
                "Unity/PBR".to_string()
            }
        });

    Some(PortedMaterial {
        name,
        guid,
        shader,
        albedo,
        metallic,
        roughness,
        emission,
        alpha_cutoff,
        double_sided,
        textures,
    })
}

fn parse_yaml_rgba(text: &str) -> Option<[f32; 3]> {
    let r = extract_yaml_scalar_local(text, "r:")?;
    let g = extract_yaml_scalar_local(text, "g:")?;
    let b = extract_yaml_scalar_local(text, "b:")?;
    Some([r, g, b])
}

fn parse_yaml_xyz(text: &str) -> Option<[f32; 3]> {
    let x = extract_yaml_scalar_local(text, "x:")?;
    let y = extract_yaml_scalar_local(text, "y:")?;
    let z = extract_yaml_scalar_local(text, "z:")?;
    Some([x, y, z])
}

fn extract_yaml_scalar_local(rest: &str, key: &str) -> Option<f32> {
    let idx = rest.find(key)?;
    let after = rest[idx + key.len()..].trim_start();
    let token: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        .collect();
    token.parse().ok()
}

/// Parse a Unity `.anim` YAML AnimationClip (`m_Name`, `m_StopTime`, `m_PositionCurves`,
/// `m_RotationCurves`, `m_EulerCurves`, `m_ScaleCurves`).
fn parse_unity_animation(rel_path: &str, text: &str) -> Option<PortedAnimation> {
    let fallback_name = Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("UnityClip")
        .to_string();

    let mut name = fallback_name;
    let mut duration_s = 0.0f32;
    let mut keyframes: Vec<PortedAnimKeyframe> = Vec::new();

    let mut active_prop: Option<&'static str> = None;
    let mut cur_bone_path = String::new();
    let mut cur_points: Vec<(f32, [f32; 3])> = Vec::new();
    let mut pending_time: Option<f32> = None;

    let flush_curve = |prop: Option<&'static str>,
                       bone_path: &mut String,
                       points: &mut Vec<(f32, [f32; 3])>,
                       out: &mut Vec<PortedAnimKeyframe>| {
        if let Some(p) = prop {
            if !points.is_empty() {
                let path = if bone_path.is_empty() {
                    "Root".to_string()
                } else {
                    bone_path.clone()
                };
                for (time, value) in points.drain(..) {
                    out.push(PortedAnimKeyframe {
                        time,
                        bone_path: path.clone(),
                        property: p.to_string(),
                        value,
                    });
                }
            }
        } else {
            points.clear();
        }
        bone_path.clear();
    };

    for raw in text.lines() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(rest) = t.strip_prefix("m_Name:") {
            let parsed = rest.trim().trim_matches('"').trim_matches('\'');
            if !parsed.is_empty() {
                name = parsed.to_string();
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("m_StopTime:") {
            if let Ok(v) = rest.trim().parse::<f32>() {
                duration_s = v.max(0.0);
            }
            continue;
        }

        if t.starts_with("m_PositionCurves:") {
            flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            active_prop = Some("position");
            pending_time = None;
            continue;
        }
        if t.starts_with("m_RotationCurves:") {
            flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            active_prop = Some("rotation");
            pending_time = None;
            continue;
        }
        if t.starts_with("m_EulerCurves:") {
            flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            active_prop = Some("euler");
            pending_time = None;
            continue;
        }
        if t.starts_with("m_ScaleCurves:") {
            flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            active_prop = Some("scale");
            pending_time = None;
            continue;
        }
        if t.starts_with("m_FloatCurves:")
            || t.starts_with("m_PPtrCurves:")
            || t.starts_with("m_EditorCurves:")
            || t.starts_with("m_EulerEditorCurves:")
            || t.starts_with("m_AnimationClipSettings:")
            || t.starts_with("m_Events:")
        {
            flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            active_prop = None;
            pending_time = None;
            continue;
        }

        if active_prop.is_none() {
            continue;
        }

        if t.starts_with("- curve:") {
            flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            pending_time = None;
            continue;
        }
        if let Some(rest) = t.strip_prefix("path:") {
            let p = rest.trim().trim_matches('"').trim_matches('\'');
            cur_bone_path = p.to_string();
            // In standard Unity YAML, `path:` appears right after `m_Curve:` at the end of a curve entry.
            if !cur_points.is_empty() {
                flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("time:") {
            pending_time = rest.trim().parse::<f32>().ok();
            continue;
        }
        if let Some(rest) = t.strip_prefix("value:") {
            if let (Some(tm), Some(xyz)) = (pending_time, parse_yaml_xyz(rest)) {
                cur_points.push((tm, xyz));
                pending_time = None;
            }
            continue;
        }
    }

    flush_curve(active_prop, &mut cur_bone_path, &mut cur_points, &mut keyframes);

    if duration_s <= 0.0 {
        duration_s = keyframes
            .iter()
            .map(|k| k.time)
            .fold(0.0f32, f32::max);
    }

    Some(PortedAnimation {
        name,
        duration_s,
        keyframes,
    })
}

/// Analyze a Unity C# script (`.cs`) and synthesize an Aether Blueprint specification.
fn analyze_csharp_script(rel_path: &str, text: &str) -> Option<PortedBlueprintSpec> {
    let class_name = extract_class_name(text, &["class "]).unwrap_or_else(|| {
        Path::new(rel_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("UnityScript")
            .to_string()
    });
    let lower = text.to_ascii_lowercase();

    let mut patterns = Vec::new();
    let mut check = |label: &str, matched: bool| {
        if matched {
            patterns.push(label.to_string());
        }
    };

    let has_monobehaviour = text.contains("MonoBehaviour");
    let has_char_ctrl = text.contains("CharacterController");
    let has_rigidbody = text.contains("Rigidbody");
    let has_navmesh = text.contains("NavMeshAgent");
    let has_animator = text.contains("Animator");
    let has_audio = text.contains("AudioSource")
        || text.contains("AudioClip")
        || text.contains("PlayOneShot");
    let has_input = text.contains("Input.GetAxis")
        || text.contains("Input.GetButton")
        || text.contains("Input.GetKey")
        || text.contains("InputSystem")
        || text.contains("PlayerInput")
        || text.contains("InputAction");
    let has_health_damage = lower.contains("health")
        || lower.contains("damage")
        || text.contains("TakeDamage")
        || text.contains("ApplyDamage");
    let has_weapon = lower.contains("weapon")
        || lower.contains("shoot")
        || text.contains("Raycast")
        || lower.contains("bullet")
        || lower.contains("ammo")
        || lower.contains("fireweapon")
        || lower.contains("muzzle");
    let has_patrol = lower.contains("patrol")
        || lower.contains("waypoint")
        || text.contains("SetDestination");
    let has_spawn = text.contains("Instantiate") || lower.contains("spawn");
    let has_weather = lower.contains("weather")
        || lower.contains("rain")
        || lower.contains("fogdensity")
        || lower.contains("timeofday");
    let has_survival = lower.contains("survival")
        || lower.contains("craft")
        || lower.contains("inventory")
        || lower.contains("hunger")
        || lower.contains("campfire")
        || lower.contains("gather");

    check("MonoBehaviour", has_monobehaviour);
    check("CharacterController", has_char_ctrl);
    check("Rigidbody", has_rigidbody);
    check("NavMeshAgent", has_navmesh);
    check("Animator", has_animator);
    check("AudioSource", has_audio);
    check("Input", has_input);
    check("HealthDamage", has_health_damage);
    check("WeaponCombat", has_weapon);
    check("PatrolAI", has_patrol);
    check("Spawner", has_spawn);
    check("WeatherEnvironment", has_weather);

    let mut aether_nodes = Vec::new();
    if text.contains("Start(") || text.contains("Awake(") || has_health_damage {
        aether_nodes.push(json!({ "kind": "OnBeginPlay", "label": format!("{class_name}.Start") }));
        if has_health_damage {
            aether_nodes.push(json!({ "kind": "SetVar", "name": "health", "value": 100.0 }));
        }
    }

    // Main runtime tick chain
    aether_nodes.push(json!({ "kind": "OnTick", "label": format!("{class_name}.Update") }));

    if has_input || has_health_damage || has_patrol {
        if has_health_damage {
            aether_nodes.push(json!({ "kind": "GetVar", "name": "health" }));
            aether_nodes.push(json!({ "kind": "Compare", "op": "gt", "rhs": 0.0 }));
        }
        aether_nodes.push(json!({ "kind": "Branch", "label": "ActiveCondition" }));
    }

    if has_char_ctrl || has_navmesh || has_patrol || has_input {
        aether_nodes.push(json!({
            "kind": "SetTransform",
            "entity": 1,
            "delta_pos": [0.0, 0.0, -0.15]
        }));
    }
    if has_rigidbody {
        aether_nodes.push(json!({
            "kind": "ApplyImpulse",
            "entity": 1,
            "impulse": [0.0, 4.5, 0.0]
        }));
    }
    if has_weapon {
        aether_nodes.push(json!({ "kind": "OnInputAction", "action": "Fire" }));
        aether_nodes.push(json!({ "kind": "PlaySound", "preset": "thump" }));
        aether_nodes.push(json!({
            "kind": "EmitEvent",
            "event": format!("{class_name}.FireWeapon")
        }));
    } else if has_audio {
        aether_nodes.push(json!({ "kind": "PlaySound", "preset": "blip" }));
    }

    if has_spawn {
        aether_nodes.push(json!({
            "kind": "SpawnPrefab",
            "prefab": "orb",
            "pos": [0.0, 1.0, -3.0]
        }));
    }
    if has_weather {
        aether_nodes.push(json!({ "kind": "SetWeather", "preset": "storm" }));
    }
    if !has_weapon {
        aether_nodes.push(json!({
            "kind": "EmitEvent",
            "event": format!("{class_name}.TickReady")
        }));
    }

    let physics_hint = if has_char_ctrl {
        Some("character_controller".to_string())
    } else if has_navmesh {
        Some("navmesh_agent".to_string())
    } else if has_rigidbody {
        Some("rigid_body".to_string())
    } else if has_weapon {
        Some("ballistic_raycast".to_string())
    } else {
        None
    };

    let anim_preset_hint = if has_weapon {
        Some("biped_shooter".to_string())
    } else if has_survival {
        Some("open_world_survival".to_string())
    } else if has_char_ctrl || has_animator || has_navmesh || has_health_damage || has_patrol {
        Some("action_rpg_hero".to_string())
    } else {
        None
    };

    Some(PortedBlueprintSpec {
        source_file: rel_path.to_string(),
        class_name,
        detected_patterns: patterns,
        aether_nodes,
        physics_hint,
        anim_preset_hint,
    })
}

// ============================================================================
// Unreal Deep Pipeline Helpers
// ============================================================================

fn parse_unreal_uproject(
    rel_path: &str,
    text: &str,
    project_name: &mut String,
    upgrades: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    if let Some(stem) = Path::new(rel_path).file_stem().and_then(|s| s.to_str()) {
        if !stem.is_empty() {
            *project_name = stem.to_string();
        }
    }
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        warnings.push(format!("Could not parse JSON in '{rel_path}'."));
        return;
    };
    if let Some(modules) = val.get("Modules").and_then(Value::as_array) {
        if project_name.is_empty() || project_name == "ImportedProject" {
            if let Some(name) = modules
                .first()
                .and_then(|m| m.get("Name"))
                .and_then(Value::as_str)
            {
                *project_name = name.to_string();
            }
        }
    }
    if let Some(plugins) = val.get("Plugins").and_then(Value::as_array) {
        for p in plugins {
            let enabled = p.get("Enabled").and_then(Value::as_bool).unwrap_or(true);
            if !enabled {
                continue;
            }
            if let Some(pname) = p.get("Name").and_then(Value::as_str) {
                let lower = pname.to_ascii_lowercase();
                if lower.contains("niagara") {
                    upgrades.push(
                        "Unreal Niagara VFX -> Aether GPU Compute Particle Engine".to_string(),
                    );
                } else if lower.contains("enhancedinput") {
                    upgrades.push(
                        "Unreal Enhanced Input -> Aether Context Input + DualSense Haptics"
                            .to_string(),
                    );
                } else if lower.contains("chaos") {
                    upgrades.push(
                        "Unreal Chaos Destruction -> Aether Rigid-Body + Fracture Physics"
                            .to_string(),
                    );
                }
            }
        }
    }
}

fn parse_unreal_default_engine_ini(
    text: &str,
    project_name: &mut String,
    upgrades: &mut Vec<String>,
) {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        let lower_key = key.to_ascii_lowercase();
        let lower_val = val.to_ascii_lowercase();

        if lower_key == "projectname" && !val.is_empty() && project_name == "ImportedProject" {
            *project_name = val.trim_matches('"').to_string();
        } else if lower_key == "r.raytracing" && (lower_val == "true" || lower_val == "1") {
            upgrades.push(
                "Unreal r.RayTracing -> Aether DX12 DXR 1.1 Hardware Ray-Traced GI & Reflections"
                    .to_string(),
            );
        } else if lower_key == "r.dynamicglobalilluminationmethod" && lower_val == "1" {
            upgrades.push(
                "Unreal Lumen GI -> Aether ReSTIR GI + DXR 1.1 Radiance Cache".to_string(),
            );
        } else if lower_key == "r.reflectionmethod" && lower_val == "1" {
            upgrades.push(
                "Unreal Lumen Reflections -> Aether DXR 1.1 Hardware Reflections".to_string(),
            );
        } else if lower_key.starts_with("r.defaultfeature.autoexposure") {
            upgrades.push(
                "Unreal Auto-Exposure -> Aether Troy Sobotka AgX Filmic Exposure Adaptation"
                    .to_string(),
            );
        } else if lower_key.starts_with("r.nanite") && (lower_val == "true" || lower_val == "1") {
            upgrades.push(
                "Unreal Nanite -> Aether Hi-Z MicroMesh Occlusion Culling".to_string(),
            );
        }
    }
}

fn extract_unreal_t3d_post_hints(text: &str, upgrades: &mut Vec<String>) {
    let lower = text.to_ascii_lowercase();
    if lower.contains("postprocessvolume") {
        upgrades.push(
            "Unreal PostProcessVolume -> Aether Troy Sobotka AgX Filmic Cinema Post".to_string(),
        );
    }
    if lower.contains("exponentialheightfog") {
        upgrades.push(
            "Unreal ExponentialHeightFog -> Aether Volumetric Atmospheric Height Fog".to_string(),
        );
    }
    if lower.contains("skyatmosphere") {
        upgrades.push(
            "Unreal SkyAtmosphere -> Aether Physically-Based Atmospheric Sky".to_string(),
        );
    }
}

/// Analyze an Unreal Engine C++ `.h` / `.cpp` file and synthesize an Aether Blueprint spec.
fn analyze_unreal_cpp(rel_path: &str, text: &str) -> Option<PortedBlueprintSpec> {
    let lower_path = rel_path.to_ascii_lowercase();
    let looks_unreal = lower_path.starts_with("source/")
        || text.contains("AActor")
        || text.contains("ACharacter")
        || text.contains("APawn")
        || text.contains("UPROPERTY")
        || text.contains("UFUNCTION")
        || text.contains("UCLASS")
        || text.contains("UCharacterMovementComponent")
        || text.contains("LineTraceSingleByChannel")
        || text.contains("CoreMinimal.h");
    if !looks_unreal {
        return None;
    }

    let class_name = extract_unreal_cpp_class_name(text).unwrap_or_else(|| {
        Path::new(rel_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("UnrealActor")
            .to_string()
    });
    let lower = text.to_ascii_lowercase();

    let mut patterns = Vec::new();
    let mut check = |label: &str, matched: bool| {
        if matched {
            patterns.push(label.to_string());
        }
    };

    let has_aactor = text.contains("AActor");
    let has_acharacter = text.contains("ACharacter");
    let has_char_move =
        text.contains("UCharacterMovementComponent") || text.contains("GetCharacterMovement");
    let has_uproperty = text.contains("UPROPERTY");
    let has_begin_play = text.contains("BeginPlay");
    let has_tick = text.contains("::Tick(")
        || text.contains("void Tick(")
        || text.contains("PrimaryActorTick");
    let has_sound = text.contains("PlaySound") || text.contains("UAudioComponent");
    let has_damage = text.contains("ApplyDamage")
        || text.contains("TakeDamage")
        || lower.contains("health");
    let has_trace = text.contains("LineTraceSingleByChannel")
        || text.contains("LineTraceMultiByChannel")
        || lower.contains("weapon")
        || lower.contains("fireweapon")
        || lower.contains("shoot");
    let has_spawn = text.contains("SpawnActor");
    let has_input = text.contains("SetupPlayerInputComponent")
        || text.contains("BindAction")
        || text.contains("AddMovementInput")
        || text.contains("UEnhancedInputComponent");
    let has_survival = lower.contains("survival")
        || lower.contains("craft")
        || lower.contains("inventory")
        || lower.contains("campfire");

    check("AActor", has_aactor);
    check("ACharacter", has_acharacter);
    check("UCharacterMovementComponent", has_char_move);
    check("UPROPERTY", has_uproperty);
    check("BeginPlay", has_begin_play);
    check("Tick", has_tick);
    check("PlaySound", has_sound);
    check("ApplyDamage", has_damage);
    check("LineTraceSingleByChannel", has_trace);
    check("SpawnActor", has_spawn);
    check("InputBinding", has_input);

    let mut aether_nodes = Vec::new();
    if has_begin_play || has_damage {
        aether_nodes.push(json!({
            "kind": "OnBeginPlay",
            "label": format!("{class_name}::BeginPlay")
        }));
        if has_damage {
            aether_nodes.push(json!({ "kind": "SetVar", "name": "health", "value": 100.0 }));
        }
    }

    aether_nodes.push(json!({
        "kind": "OnTick",
        "label": format!("{class_name}::Tick")
    }));

    if has_damage || has_input {
        if has_damage {
            aether_nodes.push(json!({ "kind": "GetVar", "name": "health" }));
            aether_nodes.push(json!({ "kind": "Compare", "op": "gt", "rhs": 0.0 }));
        }
        aether_nodes.push(json!({ "kind": "Branch", "label": "ActorActive" }));
    }

    if has_acharacter || has_char_move || has_input {
        aether_nodes.push(json!({
            "kind": "SetTransform",
            "entity": 1,
            "delta_pos": [0.0, 0.0, -0.2]
        }));
    }
    if has_trace {
        aether_nodes.push(json!({ "kind": "OnInputAction", "action": "Fire" }));
        aether_nodes.push(json!({ "kind": "PlaySound", "preset": "thump" }));
        aether_nodes.push(json!({
            "kind": "EmitEvent",
            "event": format!("{class_name}.LineTraceHit")
        }));
    } else if has_sound {
        aether_nodes.push(json!({ "kind": "PlaySound", "preset": "chime" }));
    }
    if has_spawn {
        aether_nodes.push(json!({
            "kind": "SpawnPrefab",
            "prefab": "orb",
            "pos": [0.0, 1.0, -2.5]
        }));
    }
    if !has_trace {
        aether_nodes.push(json!({
            "kind": "EmitEvent",
            "event": format!("{class_name}.Tick")
        }));
    }

    let physics_hint = if has_acharacter || has_char_move {
        Some("character_controller".to_string())
    } else if has_trace {
        Some("ballistic_raycast".to_string())
    } else if text.contains("AddImpulse") || text.contains("SetSimulatePhysics") {
        Some("rigid_body".to_string())
    } else {
        None
    };

    let anim_preset_hint = if has_trace {
        Some("biped_shooter".to_string())
    } else if has_survival {
        Some("open_world_survival".to_string())
    } else if has_acharacter || has_char_move || has_damage {
        Some("action_rpg_hero".to_string())
    } else {
        None
    };

    Some(PortedBlueprintSpec {
        source_file: rel_path.to_string(),
        class_name,
        detected_patterns: patterns,
        aether_nodes,
        physics_hint,
        anim_preset_hint,
    })
}

/// Analyze a Godot `.gd` script into an Aether Blueprint spec.
fn analyze_gdscript(rel_path: &str, text: &str) -> Option<PortedBlueprintSpec> {
    let class_name = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("class_name "))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| {
            Path::new(rel_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("GodotScript")
                .to_string()
        });
    let lower = text.to_ascii_lowercase();
    let mut patterns = Vec::new();
    if text.contains("CharacterBody3D") {
        patterns.push("CharacterBody3D".into());
    }
    if text.contains("RigidBody3D") {
        patterns.push("RigidBody3D".into());
    }
    if text.contains("Input.") {
        patterns.push("Input".into());
    }
    if text.contains("AudioStreamPlayer") {
        patterns.push("AudioStreamPlayer".into());
    }
    let has_weapon = lower.contains("shoot") || lower.contains("weapon") || text.contains("RayCast3D");
    if has_weapon {
        patterns.push("WeaponCombat".into());
    }

    let mut nodes = vec![json!({ "kind": "OnTick", "label": format!("{class_name}._process") })];
    if text.contains("move_and_slide") || text.contains("CharacterBody3D") {
        nodes.push(json!({ "kind": "SetTransform", "entity": 1, "delta_pos": [0.0, 0.0, -0.15] }));
    }
    if has_weapon {
        nodes.push(json!({ "kind": "PlaySound", "preset": "thump" }));
    }
    nodes.push(json!({ "kind": "EmitEvent", "event": format!("{class_name}.Ready") }));

    Some(PortedBlueprintSpec {
        source_file: rel_path.to_string(),
        class_name,
        detected_patterns: patterns,
        aether_nodes: nodes,
        physics_hint: if text.contains("CharacterBody3D") {
            Some("character_controller".into())
        } else if text.contains("RigidBody3D") {
            Some("rigid_body".into())
        } else {
            None
        },
        anim_preset_hint: if has_weapon {
            Some("biped_shooter".into())
        } else if text.contains("CharacterBody3D") {
            Some("action_rpg_hero".into())
        } else {
            None
        },
    })
}

fn parse_godot_project_name(text: &str) -> Option<String> {
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("config/name=") {
            let name = rest.trim().trim_matches('"');
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

// ============================================================================
// Companion JSON Export Parser (Unreal / Unity Exporter Output)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn parse_companion_json_export(
    rel_path: &str,
    text: &str,
    detected_engine: &str,
    project_name: &mut String,
    scenes_parsed: &mut Vec<String>,
    entities: &mut Vec<PortedEntity>,
    lights: &mut Vec<PortedLight>,
    camera: &mut Option<Camera>,
    materials: &mut Vec<PortedMaterial>,
    animations: &mut Vec<PortedAnimation>,
    blueprints: &mut Vec<PortedBlueprintSpec>,
) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(obj) = val.as_object() else {
        return;
    };

    let is_export = obj.contains_key("actors")
        || obj.contains_key("entities")
        || obj.contains_key("materials")
        || obj.contains_key("blueprints")
        || obj.contains_key("lights")
        || obj.contains_key("animations");
    if !is_export {
        return;
    }

    if let Some(name) = obj.get("project_name").and_then(Value::as_str) {
        if !name.is_empty() && (project_name == "ImportedProject" || project_name == "UploadedProject") {
            *project_name = name.to_string();
        }
    }

    let coord_space = obj
        .get("coordinate_space")
        .or_else(|| obj.get("engine"))
        .and_then(Value::as_str)
        .unwrap_or(detected_engine)
        .to_ascii_lowercase();

    let mut parsed_any_scene = false;

    // Parse "actors" or "entities"
    for key in ["actors", "entities"] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for (idx, item) in arr.iter().enumerate() {
                let name = item
                    .get("name")
                    .or_else(|| item.get("label"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("ExportedActor_{idx}"));
                let source_type = item
                    .get("source_type")
                    .or_else(|| item.get("class"))
                    .and_then(Value::as_str)
                    .unwrap_or("Actor")
                    .to_string();

                let raw_pos = parse_json_vec3(
                    item.get("position").or_else(|| item.get("location")),
                    [0.0, 0.0, 0.0],
                );
                let pos = convert_coords_to_aether(raw_pos, &coord_space);

                let raw_yaw = item
                    .get("yaw")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .or_else(|| {
                        item.get("rotation_deg")
                            .and_then(|r| r.get("yaw").or_else(|| r.get(2)))
                            .and_then(Value::as_f64)
                            .map(|deg| -(deg as f32).to_radians())
                    })
                    .unwrap_or(0.0);

                let scale = item
                    .get("scale")
                    .map(|s| {
                        if let Some(f) = s.as_f64() {
                            f as f32
                        } else {
                            let v = parse_json_vec3(Some(s), [1.0, 1.0, 1.0]);
                            (v[0].abs() + v[1].abs() + v[2].abs()) / 3.0
                        }
                    })
                    .unwrap_or(1.0)
                    .clamp(0.1, 8.0);

                let mesh_hint = item
                    .get("mesh_hint")
                    .or_else(|| item.get("mesh"))
                    .and_then(Value::as_str)
                    .map(str::to_string);

                let scripts: Vec<String> = item
                    .get("scripts")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();

                let (default_kind, default_mat) = classify_kind_and_material_local(
                    &name,
                    &format!("{source_type} {}", mesh_hint.as_deref().unwrap_or("")),
                );
                let kind = item
                    .get("kind")
                    .and_then(Value::as_str)
                    .map(normalize_entity_kind)
                    .unwrap_or(default_kind);
                let material = item
                    .get("material")
                    .and_then(Value::as_str)
                    .map(normalize_material_preset)
                    .unwrap_or(default_mat);

                entities.push(PortedEntity {
                    name,
                    source_type,
                    kind,
                    material,
                    position: pos,
                    yaw: raw_yaw,
                    scale,
                    scripts,
                    mesh_hint,
                });
                parsed_any_scene = true;
            }
        }
    }

    // Parse "lights"
    if let Some(arr) = obj.get("lights").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("Light_{idx}"));
            let kind = match item
                .get("kind")
                .or_else(|| item.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("point")
                .to_ascii_lowercase()
                .as_str()
            {
                "directional" | "sun" => "directional",
                "spot" => "spot",
                _ => "point",
            };
            let raw_pos = parse_json_vec3(
                item.get("position").or_else(|| item.get("location")),
                [0.0, 3.0, 0.0],
            );
            let position = convert_coords_to_aether(raw_pos, &coord_space);
            let color = parse_json_vec3(item.get("color"), [1.0, 0.95, 0.88]);
            let intensity = item
                .get("intensity")
                .and_then(Value::as_f64)
                .map(|v| {
                    let f = v as f32;
                    if f > 100.0 { f * 0.004 } else { f }.max(0.1)
                })
                .unwrap_or(8.0);
            let radius = item
                .get("radius")
                .or_else(|| item.get("attenuation_radius"))
                .and_then(Value::as_f64)
                .map(|v| {
                    let f = v as f32;
                    if coord_space.contains("unreal") && f > 50.0 {
                        (f * 0.01).max(1.0)
                    } else {
                        f.max(1.0)
                    }
                })
                .unwrap_or(10.0);
            let cast_shadows = item
                .get("cast_shadows")
                .and_then(Value::as_bool)
                .unwrap_or(true);

            lights.push(PortedLight {
                name,
                kind,
                position,
                color,
                intensity,
                radius,
                cast_shadows,
            });
            parsed_any_scene = true;
        }
    }

    // Parse "camera"
    if camera.is_none() {
        if let Some(cam_val) = obj.get("camera") {
            let raw_eye = parse_json_vec3(
                cam_val.get("eye").or_else(|| cam_val.get("location")),
                [0.0, 3.0, 8.0],
            );
            let eye = convert_coords_to_aether(raw_eye, &coord_space);
            let target = if cam_val.get("target").is_some() {
                convert_coords_to_aether(
                    parse_json_vec3(cam_val.get("target"), [0.0, 1.0, 0.0]),
                    &coord_space,
                )
            } else {
                let yaw = cam_val
                    .get("yaw")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32;
                let fwd = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
                (Vec3::from_array(eye) + fwd * 6.0).to_array()
            };
            *camera = Some(Camera {
                eye,
                target,
                up: [0.0, 1.0, 0.0],
                fovy_deg: cam_val
                    .get("fovy_deg")
                    .or_else(|| cam_val.get("fov"))
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(55.0),
                znear: 0.1,
                zfar: 400.0,
            });
            parsed_any_scene = true;
        }
    }

    // Parse "materials"
    if let Some(arr) = obj.get("materials").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("ExportedMaterial_{idx}"));
            let guid = item.get("guid").and_then(Value::as_str).map(str::to_string);
            let shader = item
                .get("shader")
                .and_then(Value::as_str)
                .unwrap_or("PBR/Lit")
                .to_string();
            let albedo = parse_json_vec3(
                item.get("albedo").or_else(|| item.get("base_color")),
                [0.8, 0.8, 0.8],
            );
            let metallic = item
                .get("metallic")
                .and_then(Value::as_f64)
                .map(|v| (v as f32).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let roughness = item
                .get("roughness")
                .and_then(Value::as_f64)
                .map(|v| (v as f32).clamp(0.04, 1.0))
                .or_else(|| {
                    item.get("smoothness")
                        .and_then(Value::as_f64)
                        .map(|s| (1.0 - s as f32).clamp(0.04, 1.0))
                })
                .unwrap_or(0.5);
            let emission = parse_json_vec3(item.get("emission"), [0.0, 0.0, 0.0]);
            let alpha_cutoff = item
                .get("alpha_cutoff")
                .and_then(Value::as_f64)
                .map(|v| (v as f32).clamp(0.0, 1.0))
                .unwrap_or(0.5);
            let double_sided = item
                .get("double_sided")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut textures = HashMap::new();
            if let Some(tex_obj) = item.get("textures").and_then(Value::as_object) {
                for (k, v) in tex_obj {
                    if let Some(s) = v.as_str() {
                        textures.insert(k.clone(), s.to_string());
                    }
                }
            }
            materials.push(PortedMaterial {
                name,
                guid,
                shader,
                albedo,
                metallic,
                roughness,
                emission,
                alpha_cutoff,
                double_sided,
                textures,
            });
        }
    }

    // Parse "animations"
    if let Some(arr) = obj.get("animations").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("ExportedAnim_{idx}"));
            let duration_s = item
                .get("duration_s")
                .or_else(|| item.get("duration"))
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .unwrap_or(1.0);
            let mut keyframes = Vec::new();
            if let Some(kfs) = item.get("keyframes").and_then(Value::as_array) {
                for kf in kfs {
                    let time = kf.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    let bone_path = kf
                        .get("bone_path")
                        .or_else(|| kf.get("bone"))
                        .and_then(Value::as_str)
                        .unwrap_or("Root")
                        .to_string();
                    let property = kf
                        .get("property")
                        .and_then(Value::as_str)
                        .unwrap_or("position")
                        .to_string();
                    let value = parse_json_vec3(kf.get("value"), [0.0, 0.0, 0.0]);
                    keyframes.push(PortedAnimKeyframe {
                        time,
                        bone_path,
                        property,
                        value,
                    });
                }
            }
            animations.push(PortedAnimation {
                name,
                duration_s,
                keyframes,
            });
        }
    }

    // Parse "blueprints"
    if let Some(arr) = obj.get("blueprints").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            if let Some(bp) = parse_single_blueprint_json_with_index(rel_path, item, idx) {
                blueprints.push(bp);
            }
        }
    }

    if parsed_any_scene {
        scenes_parsed.push(rel_path.to_string());
    }
}

// ============================================================================
// Conversion & Classification Utilities
// ============================================================================

fn parse_json_vec3(val: Option<&Value>, fallback: [f32; 3]) -> [f32; 3] {
    let Some(v) = val else {
        return fallback;
    };
    if let Some(arr) = v.as_array() {
        if arr.len() >= 3 {
            let x = arr[0].as_f64().unwrap_or(fallback[0] as f64) as f32;
            let y = arr[1].as_f64().unwrap_or(fallback[1] as f64) as f32;
            let z = arr[2].as_f64().unwrap_or(fallback[2] as f64) as f32;
            return [x, y, z];
        }
    }
    if let Some(obj) = v.as_object() {
        let get_axis = |a: &str, b: &str, d: f32| {
            obj.get(a)
                .or_else(|| obj.get(b))
                .and_then(Value::as_f64)
                .map(|n| n as f32)
                .unwrap_or(d)
        };
        return [
            get_axis("x", "r", fallback[0]),
            get_axis("y", "g", fallback[1]),
            get_axis("z", "b", fallback[2]),
        ];
    }
    fallback
}

fn convert_coords_to_aether(v: [f32; 3], coord_space: &str) -> [f32; 3] {
    if coord_space == "unreal_cm" || coord_space == "unreal" || coord_space == "ue5" {
        // Unreal cm (+X fwd, +Y right, +Z up) -> Aether meters (+X right, +Y up, -Z fwd)
        [v[1] * 0.01, v[2] * 0.01, -v[0] * 0.01]
    } else if coord_space == "unity_lh" || coord_space == "unity" {
        // Unity LH (+Z fwd) -> Aether RH (-Z fwd)
        [v[0], v[1], -v[2]]
    } else {
        v
    }
}

fn classify_kind_and_material_local(name: &str, source_type: &str) -> (&'static str, &'static str) {
    let hint = format!("{name} {source_type}").to_ascii_lowercase();
    if hint.contains("player")
        || hint.contains("character")
        || hint.contains("drone")
        || (hint.contains("actor") && hint.contains("pawn"))
    {
        ("drone", "teal_glass")
    } else if hint.contains("orb")
        || hint.contains("sphere")
        || hint.contains("ball")
        || hint.contains("coin")
    {
        ("orb", "gold_emit")
    } else if hint.contains("crystal") || hint.contains("gem") || hint.contains("prism") {
        ("crystal", "ice")
    } else if hint.contains("tower") || hint.contains("pillar") || hint.contains("column") {
        ("tower", "ceramic")
    } else if hint.contains("arch") || hint.contains("gate") || hint.contains("door") {
        ("arch", "ceramic")
    } else if hint.contains("spire") || hint.contains("cone") || hint.contains("beacon") {
        ("spire", "ember")
    } else if hint.contains("knot") || hint.contains("torus") || hint.contains("ring") {
        ("knot", "gold_emit")
    } else if hint.contains("light") || hint.contains("lamp") || hint.contains("sun") {
        ("orb", "gold_emit")
    } else {
        ("monolith", "metal_dark")
    }
}

fn normalize_entity_kind(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "crystal" => "crystal",
        "orb" => "orb",
        "tower" => "tower",
        "knot" => "knot",
        "spire" => "spire",
        "arch" => "arch",
        "drone" => "drone",
        _ => "monolith",
    }
}

fn normalize_material_preset(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gold_emit" => "gold_emit",
        "teal_glass" => "teal_glass",
        "ember" => "ember",
        "ice" => "ice",
        "ceramic" => "ceramic",
        _ => "metal_dark",
    }
}

fn map_pbr_to_aether_material(mat: &PortedMaterial) -> &'static str {
    let emit_sum = mat.emission[0] + mat.emission[1] + mat.emission[2];
    if emit_sum > 0.35 {
        if mat.emission[0] > mat.emission[1] * 1.4 {
            return "ember";
        }
        return "gold_emit";
    }
    if mat.roughness < 0.25 && mat.albedo[2] > mat.albedo[0] {
        return if mat.albedo[1] > 0.5 {
            "teal_glass"
        } else {
            "ice"
        };
    }
    if mat.metallic > 0.55 {
        if mat.albedo[0] > 0.65 && mat.albedo[1] > 0.45 && mat.albedo[2] < 0.35 {
            return "gold_emit";
        }
        return "metal_dark";
    }
    let luma = 0.299 * mat.albedo[0] + 0.587 * mat.albedo[1] + 0.114 * mat.albedo[2];
    if luma > 0.62 {
        "ceramic"
    } else if mat.albedo[0] > 0.55 && mat.albedo[2] < 0.25 {
        "ember"
    } else {
        "metal_dark"
    }
}

fn extract_class_name(text: &str, prefixes: &[&str]) -> Option<String> {
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') {
            continue;
        }
        for prefix in prefixes {
            if let Some(idx) = t.find(prefix) {
                let after = t[idx + prefix.len()..].trim_start();
                let ident: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !ident.is_empty() {
                    return Some(ident);
                }
            }
        }
    }
    None
}

fn extract_unreal_cpp_class_name(text: &str) -> Option<String> {
    // Handle `class MYGAME_API AHeroCharacter : public ACharacter`
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("//") {
            continue;
        }
        if let Some(idx) = t.find("class ") {
            let after = &t[idx + "class ".len()..];
            let tokens: Vec<&str> = after
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|s| !s.is_empty())
                .collect();
            for tok in tokens {
                if tok.ends_with("_API") {
                    continue;
                }
                if tok == "final" || tok == "public" || tok == "private" {
                    continue;
                }
                return Some(tok.to_string());
            }
        }
    }
    // Handle `.cpp` method definitions like `void AHeroCharacter::BeginPlay()`
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("//") {
            continue;
        }
        if let Some(colons) = t.find("::") {
            let before = &t[..colons];
            if let Some(tok) = before
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .rfind(|s| !s.is_empty())
            {
                if tok.starts_with('A') || tok.starts_with('U') || tok.starts_with('F') {
                    return Some(tok.to_string());
                }
            }
        }
    }
    None
}

fn json_value_to_logic_node(val: &Value, default_entity: u32) -> Option<LogicNodeKind> {
    let kind = val.get("kind")?.as_str()?;
    match kind {
        "OnTick" => Some(LogicNodeKind::OnTick),
        "OnBeginPlay" => Some(LogicNodeKind::OnBeginPlay),
        "OnInputAction" => Some(LogicNodeKind::OnInputAction(
            val.get("action")
                .and_then(Value::as_str)
                .unwrap_or("Fire")
                .to_string(),
        )),
        "OnOverlap" => Some(LogicNodeKind::OnOverlap(
            val.get("entity")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(default_entity),
        )),
        "Branch" => Some(LogicNodeKind::Branch),
        "Compare" => {
            let op = match val
                .get("op")
                .and_then(Value::as_str)
                .unwrap_or("gt")
                .to_ascii_lowercase()
                .as_str()
            {
                "eq" | "==" => CompareOp::Eq,
                "ne" | "!=" => CompareOp::Ne,
                "lt" | "<" => CompareOp::Lt,
                "le" | "<=" => CompareOp::Le,
                "ge" | ">=" => CompareOp::Ge,
                _ => CompareOp::Gt,
            };
            let rhs = val.get("rhs").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            Some(LogicNodeKind::Compare { op, rhs })
        }
        "MathOp" => {
            let op = match val
                .get("op")
                .and_then(Value::as_str)
                .unwrap_or("add")
                .to_ascii_lowercase()
                .as_str()
            {
                "sub" | "-" => MathOpKind::Sub,
                "mul" | "*" => MathOpKind::Mul,
                "div" | "/" => MathOpKind::Div,
                "min" => MathOpKind::Min,
                "max" => MathOpKind::Max,
                _ => MathOpKind::Add,
            };
            let rhs = val.get("rhs").and_then(Value::as_f64).unwrap_or(1.0) as f32;
            Some(LogicNodeKind::MathOp { op, rhs })
        }
        "SetTransform" => {
            let entity = val
                .get("entity")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(default_entity);
            let delta_pos = parse_json_vec3(val.get("delta_pos"), [0.0, 0.0, -0.1]);
            Some(LogicNodeKind::SetTransform { entity, delta_pos })
        }
        "ApplyImpulse" => {
            let entity = val
                .get("entity")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(default_entity);
            let impulse = parse_json_vec3(val.get("impulse"), [0.0, 4.0, 0.0]);
            Some(LogicNodeKind::ApplyImpulse { entity, impulse })
        }
        "SpawnPrefab" => {
            let prefab = val
                .get("prefab")
                .and_then(Value::as_str)
                .unwrap_or("orb")
                .to_string();
            let pos = parse_json_vec3(val.get("pos"), [0.0, 1.0, -2.0]);
            Some(LogicNodeKind::SpawnPrefab { prefab, pos })
        }
        "PlaySound" => Some(LogicNodeKind::PlaySound {
            preset: val
                .get("preset")
                .and_then(Value::as_str)
                .unwrap_or("blip")
                .to_string(),
        }),
        "SetWeather" => Some(LogicNodeKind::SetWeather {
            preset: val
                .get("preset")
                .and_then(Value::as_str)
                .unwrap_or("clear")
                .to_string(),
        }),
        "SetVar" => {
            let name = val
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("state")
                .to_string();
            let value = val.get("value").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            Some(LogicNodeKind::SetVar(name, value))
        }
        "GetVar" => Some(LogicNodeKind::GetVar(
            val.get("name")
                .and_then(Value::as_str)
                .unwrap_or("state")
                .to_string(),
        )),
        "EmitEvent" => Some(LogicNodeKind::EmitEvent(
            val.get("event")
                .and_then(Value::as_str)
                .unwrap_or("Aether.Event")
                .to_string(),
        )),
        _ => None,
    }
}

// ============================================================================
// Official 1-Click Companion Editor Export Scripts
// ============================================================================

/// Returns the canonical `AetherExportUnity.cs` Unity Editor C# menu tool
/// (`Aether Engine -> Export Project to Aether Studio`) synchronized directly from `tools/AetherExportUnity.cs`.
pub fn generate_unity_companion_script() -> &'static str {
    include_str!("../../../tools/AetherExportUnity.cs")
}

/// Returns the canonical `aether_export_unreal.py` Unreal Engine 5 Python Editor script
/// synchronized directly from `tools/aether_export_unreal.py`.
pub fn generate_unreal_companion_script() -> &'static str {
    include_str!("../../../tools/aether_export_unreal.py")
}

// ============================================================================
// Pure-Rust ZIP Codec (`STORED` + RFC 1951 `DEFLATED` Inflate + IEEE CRC-32)
// ============================================================================

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0usize;
        while j < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC32_TABLE: [u32; 256] = build_crc32_table();

/// Compute standard IEEE 802.3 CRC-32 checksum.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = ((crc ^ b as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

fn le_u16(b: &[u8], off: usize) -> Result<u16, String> {
    let slice = b
        .get(off..off + 2)
        .ok_or_else(|| "unexpected EOF reading ZIP u16".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn le_u32(b: &[u8], off: usize) -> Result<u32, String> {
    let slice = b
        .get(off..off + 4)
        .ok_or_else(|| "unexpected EOF reading ZIP u32".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Write a deterministic PKZIP archive using method `0` (`STORED`) with IEEE CRC-32.
pub fn write_zip_stored(entries: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    struct CdRecord {
        name: Vec<u8>,
        crc: u32,
        size: u32,
        local_offset: u32,
    }
    let mut cd = Vec::with_capacity(entries.len());

    for (raw_name, data) in entries {
        let Some(clean) = sanitize_relative_path(raw_name) else {
            continue;
        };
        let name_bytes = clean.as_bytes().to_vec();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let local_offset = out.len() as u32;

        // Local file header (30 bytes + name)
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&0u16.to_le_bytes()); // method 0 = STORED
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&name_bytes);
        out.extend_from_slice(data);

        cd.push(CdRecord {
            name: name_bytes,
            crc,
            size,
            local_offset,
        });
    }

    let cd_offset = out.len() as u32;
    for rec in &cd {
        out.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        out.extend_from_slice(&0u16.to_le_bytes()); // STORED
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&(rec.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(&rec.name);
    }
    let cd_size = (out.len() as u32) - cd_offset;
    let count = cd.len() as u16;

    // End of Central Directory (22 bytes)
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    out
}

/// Read all file entries from a ZIP archive supporting both method `0` (`STORED`) and method `8` (`DEFLATED`),
/// verifying IEEE CRC-32 checksums, uncompressed lengths, and path safety via `sanitize_relative_path`.
pub fn read_zip_entries(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if bytes.len() < 22 {
        return Err("ZIP archive too small".into());
    }
    let min_off = bytes.len().saturating_sub(65_535 + 22);
    let max_off = bytes.len() - 22;
    let mut eocd_off = None;
    for off in (min_off..=max_off).rev() {
        if bytes[off..off + 4] == [0x50, 0x4B, 0x05, 0x06] {
            let comment_len = le_u16(bytes, off + 20)? as usize;
            if off + 22 + comment_len == bytes.len() {
                eocd_off = Some(off);
                break;
            }
        }
    }
    let eocd_off = eocd_off.ok_or_else(|| "ZIP End of Central Directory not found".to_string())?;
    let total_entries = le_u16(bytes, eocd_off + 10)? as usize;
    let cd_size = le_u32(bytes, eocd_off + 12)? as usize;
    let cd_offset = le_u32(bytes, eocd_off + 16)? as usize;

    if cd_offset + cd_size > bytes.len() {
        return Err("ZIP central directory extends past EOF".into());
    }

    let mut out = BTreeMap::new();
    let mut cur = cd_offset;
    for _ in 0..total_entries {
        if cur + 46 > bytes.len() || bytes[cur..cur + 4] != [0x50, 0x4B, 0x01, 0x02] {
            return Err("invalid ZIP central directory entry signature".into());
        }
        let method = le_u16(bytes, cur + 10)?;
        let expected_crc = le_u32(bytes, cur + 16)?;
        let comp_size = le_u32(bytes, cur + 20)? as usize;
        let uncomp_size = le_u32(bytes, cur + 24)? as usize;
        let name_len = le_u16(bytes, cur + 28)? as usize;
        let extra_len = le_u16(bytes, cur + 30)? as usize;
        let comment_len = le_u16(bytes, cur + 32)? as usize;
        let local_off = le_u32(bytes, cur + 42)? as usize;

        let name_end = cur + 46 + name_len;
        let raw_name = std::str::from_utf8(
            bytes
                .get(cur + 46..name_end)
                .ok_or_else(|| "ZIP filename out of bounds".to_string())?,
        )
        .map_err(|e| format!("ZIP filename UTF-8 error: {e}"))?;
        cur = name_end + extra_len + comment_len;

        if raw_name.ends_with('/') || raw_name.ends_with('\\') {
            continue;
        }
        let clean_name = sanitize_relative_path(raw_name)
            .ok_or_else(|| format!("unsafe ZIP entry path '{raw_name}'"))?;

        if local_off + 30 > bytes.len() || bytes[local_off..local_off + 4] != [0x50, 0x4B, 0x03, 0x04] {
            return Err(format!("invalid local file header for '{clean_name}'"));
        }
        let l_name_len = le_u16(bytes, local_off + 26)? as usize;
        let l_extra_len = le_u16(bytes, local_off + 28)? as usize;
        let data_start = local_off + 30 + l_name_len + l_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| "ZIP entry size overflow".to_string())?;
        let comp_slice = bytes
            .get(data_start..data_end)
            .ok_or_else(|| format!("ZIP data out of bounds for '{clean_name}'"))?;

        if uncomp_size > MAX_ZIP_ENTRY_BYTES {
            return Err(format!(
                "ZIP entry '{clean_name}' uncompressed size {uncomp_size} exceeds limit {MAX_ZIP_ENTRY_BYTES}"
            ));
        }

        let decompressed = match method {
            0 => {
                if comp_slice.len() > MAX_ZIP_ENTRY_BYTES {
                    return Err(format!(
                        "ZIP stored entry '{clean_name}' size {} exceeds limit {MAX_ZIP_ENTRY_BYTES}",
                        comp_slice.len()
                    ));
                }
                comp_slice.to_vec()
            }
            8 => inflate_raw(comp_slice, uncomp_size, uncomp_size.min(MAX_ZIP_ENTRY_BYTES))?,
            other => {
                return Err(format!(
                    "unsupported ZIP compression method {other} for '{clean_name}'"
                ));
            }
        };

        if decompressed.len() != uncomp_size {
            return Err(format!(
                "ZIP uncompressed size mismatch for '{clean_name}': got {}, expected {uncomp_size}",
                decompressed.len()
            ));
        }
        let actual_crc = crc32_ieee(&decompressed);
        if actual_crc != expected_crc {
            return Err(format!(
                "ZIP CRC-32 mismatch for '{clean_name}': got {actual_crc:#010x}, expected {expected_crc:#010x}"
            ));
        }

        out.insert(clean_name, decompressed);
    }
    Ok(out)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_cnt: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn ensure_bits(&mut self, n: u8) -> Result<(), String> {
        while self.bit_cnt < n {
            if self.byte_pos >= self.data.len() {
                return Err("unexpected EOF in deflate stream".into());
            }
            self.bit_buf |= (self.data[self.byte_pos] as u32) << self.bit_cnt;
            self.byte_pos += 1;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u8) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure_bits(n)?;
        let mask = (1u32 << n) - 1;
        let val = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let discard = self.bit_cnt % 8;
        self.bit_buf >>= discard;
        self.bit_cnt -= discard;
    }

    fn read_aligned_bytes(&mut self, len: usize) -> Result<&'a [u8], String> {
        self.align_byte();
        let buffered_bytes = (self.bit_cnt / 8) as usize;
        if self.byte_pos < buffered_bytes {
            return Err("deflate alignment underflow".into());
        }
        self.byte_pos -= buffered_bytes;
        self.bit_buf = 0;
        self.bit_cnt = 0;
        let end = self
            .byte_pos
            .checked_add(len)
            .ok_or_else(|| "deflate block length overflow".to_string())?;
        let slice = self
            .data
            .get(self.byte_pos..end)
            .ok_or_else(|| "unexpected EOF reading deflate stored block".to_string())?;
        self.byte_pos = end;
        Ok(slice)
    }
}

struct HuffmanTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTree {
    fn from_lengths(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err(format!("invalid Huffman code length {len}"));
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..=15 {
            offsets[bits] = total;
            total = total
                .checked_add(counts[bits])
                .ok_or_else(|| "Huffman symbol count overflow".to_string())?;
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[len as usize] as usize;
                offsets[len as usize] += 1;
                symbols[idx] = sym as u16;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..=15 {
            code |= reader.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                let sym_idx = (index + (code - first)) as usize;
                return self
                    .symbols
                    .get(sym_idx)
                    .copied()
                    .ok_or_else(|| "invalid Huffman symbol index".to_string());
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("invalid Huffman code in deflate stream".into())
    }
}

fn fixed_deflate_trees() -> Result<(HuffmanTree, HuffmanTree), String> {
    let mut lit_lengths = [0u8; 288];
    lit_lengths[..144].fill(8);
    lit_lengths[144..256].fill(9);
    lit_lengths[256..280].fill(7);
    lit_lengths[280..288].fill(8);
    let dist_lengths = [5u8; 32];
    Ok((
        HuffmanTree::from_lengths(&lit_lengths)?,
        HuffmanTree::from_lengths(&dist_lengths)?,
    ))
}

fn dynamic_deflate_trees(reader: &mut BitReader<'_>) -> Result<(HuffmanTree, HuffmanTree), String> {
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 32 {
        return Err("invalid HLIT/HDIST in dynamic deflate header".into());
    }
    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[CL_ORDER[i]] = reader.read_bits(3)? as u8;
    }
    let cl_tree = HuffmanTree::from_lengths(&cl_lengths)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_tree.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths
                    .last()
                    .ok_or_else(|| "deflate RLE 16 with no previous length".to_string())?;
                let repeat = reader.read_bits(2)? as usize + 3;
                for _ in 0..repeat {
                    if lengths.len() >= total {
                        break;
                    }
                    lengths.push(prev);
                }
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                for _ in 0..repeat {
                    if lengths.len() >= total {
                        break;
                    }
                    lengths.push(0);
                }
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                for _ in 0..repeat {
                    if lengths.len() >= total {
                        break;
                    }
                    lengths.push(0);
                }
            }
            _ => return Err(format!("invalid deflate code-length symbol {sym}")),
        }
    }
    let lit_tree = HuffmanTree::from_lengths(&lengths[..hlit])?;
    let dist_tree = HuffmanTree::from_lengths(&lengths[hlit..hlit + hdist])?;
    Ok((lit_tree, dist_tree))
}

/// Pure-Rust RFC 1951 raw DEFLATE decompressor (`BTYPE` 00 stored, 01 fixed, 10 dynamic)
/// with strict `max_output` bounds enforcement inside every decompression branch.
fn inflate_raw(compressed: &[u8], expected_len: usize, max_output: usize) -> Result<Vec<u8>, String> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    let ceiling = max_output.min(MAX_ZIP_ENTRY_BYTES);
    let mut reader = BitReader::new(compressed);
    let mut out = Vec::with_capacity(expected_len.min(ceiling).min(16 * 1024 * 1024));

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                let hdr = reader.read_aligned_bytes(4)?;
                let len = u16::from_le_bytes([hdr[0], hdr[1]]);
                let nlen = u16::from_le_bytes([hdr[2], hdr[3]]);
                if (len ^ 0xFFFF) != nlen {
                    return Err("invalid deflate stored block LEN/NLEN".into());
                }
                if out.len().saturating_add(len as usize) > ceiling {
                    return Err(format!(
                        "deflate stored block exceeds max output size {ceiling}"
                    ));
                }
                let block = reader.read_aligned_bytes(len as usize)?;
                out.extend_from_slice(block);
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    fixed_deflate_trees()?
                } else {
                    dynamic_deflate_trees(&mut reader)?
                };
                loop {
                    let sym = lit_tree.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= ceiling {
                            return Err(format!(
                                "deflate literal exceeds max output size {ceiling}"
                            ));
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let len_idx = (sym - 257) as usize;
                        if len_idx >= LEN_BASE.len() {
                            return Err(format!("invalid deflate length symbol {sym}"));
                        }
                        let length =
                            LEN_BASE[len_idx] as usize + reader.read_bits(LEN_EXTRA[len_idx])? as usize;
                        let dist_sym = dist_tree.decode(&mut reader)? as usize;
                        if dist_sym >= DIST_BASE.len() {
                            return Err(format!("invalid deflate distance symbol {dist_sym}"));
                        }
                        let distance =
                            DIST_BASE[dist_sym] as usize + reader.read_bits(DIST_EXTRA[dist_sym])? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err(format!(
                                "invalid deflate back-reference distance {distance} (out={})",
                                out.len()
                            ));
                        }
                        if out.len().saturating_add(length) > ceiling {
                            return Err(format!(
                                "deflate back-reference exceeds max output size {ceiling}"
                            ));
                        }
                        for _ in 0..length {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err(format!("reserved deflate block type {btype}")),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

// ============================================================================
// `.aetherport` Bundle Codec (Dir + Zip)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AetherPortManifest {
    pub format: String,
    pub source_engine: String,
    pub coordinate_space: String,
    pub scale_to_meters: f32,
    #[serde(default)]
    pub project_name: String,
    pub scene: String,
    #[serde(default)]
    pub companion_json: Option<String>,
    #[serde(default)]
    pub assets: Vec<String>,
    #[serde(default)]
    pub scripts: Vec<String>,
    #[serde(default)]
    pub shaders: Vec<String>,
    #[serde(default)]
    pub reference: Vec<String>,
    #[serde(default)]
    pub skipped_drm_packages: Vec<String>,
    #[serde(default)]
    pub parity_report: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AetherPortBundle {
    pub manifest: AetherPortManifest,
    pub scene_aether: Option<String>,
    pub companion_json: Option<String>,
    pub entries: BTreeMap<String, Vec<u8>>,
}

pub fn is_aetherport_path(path: &Path) -> bool {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("aetherport"))
    {
        return true;
    }
    if path.is_dir() {
        let mpath = path.join("manifest.json");
        if let Ok(raw) = fs::read_to_string(mpath) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                return val
                    .get("format")
                    .and_then(Value::as_str)
                    .is_some_and(|f| f.starts_with("aetherport"));
            }
        }
    }
    false
}

pub fn read_aetherport_bundle(path: &Path) -> Result<AetherPortBundle, String> {
    if !path.exists() {
        return Err(format!(".aetherport path does not exist: {}", path.display()));
    }
    if path.is_file() {
        let lower = path.to_string_lossy().to_ascii_lowercase();
        if is_binary_package_path(&lower) {
            return Err(format!("refused DRM/binary game package: {}", path.display()));
        }
        let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let entries = read_zip_entries(&bytes)?;
        return parse_aetherport_entries(entries);
    }

    let mut raw_entries = Vec::new();
    let mut top_dirs = BTreeSet::new();
    let mut hit_limit = false;
    walk_project_dir(path, path, 0, &mut raw_entries, &mut top_dirs, &mut hit_limit)?;

    let mut entries = BTreeMap::new();
    for item in raw_entries {
        let full = path.join(&item.rel_path);
        if let Ok(bytes) = fs::read(full) {
            entries.insert(item.rel_path, bytes);
        }
    }
    parse_aetherport_entries(entries)
}

fn parse_aetherport_entries(entries: BTreeMap<String, Vec<u8>>) -> Result<AetherPortBundle, String> {
    let manifest_bytes = entries
        .get("manifest.json")
        .ok_or_else(|| ".aetherport bundle missing 'manifest.json'".to_string())?;
    let manifest: AetherPortManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("parse manifest.json: {e}"))?;
    if !manifest.format.starts_with("aetherport") {
        return Err(format!(
            "unsupported .aetherport manifest format '{}'",
            manifest.format
        ));
    }

    let scene_aether = entries
        .get(&manifest.scene)
        .or_else(|| entries.get("scene.aether"))
        .and_then(|b| String::from_utf8(b.clone()).ok());

    let companion_json = manifest
        .companion_json
        .as_deref()
        .and_then(|p| entries.get(p))
        .or_else(|| entries.get("aether_unity_export.json"))
        .or_else(|| entries.get("aether_unreal_export.json"))
        .and_then(|b| String::from_utf8(b.clone()).ok());

    Ok(AetherPortBundle {
        manifest,
        scene_aether,
        companion_json,
        entries,
    })
}

pub fn write_aetherport_bundle(
    dest: &Path,
    bundle: &AetherPortBundle,
    as_zip: bool,
) -> Result<(), String> {
    let mut entries = bundle.entries.clone();
    let manifest_json = serde_json::to_string_pretty(&bundle.manifest)
        .map_err(|e| format!("serialize manifest.json: {e}"))?;
    entries.insert("manifest.json".to_string(), manifest_json.into_bytes());
    if let Some(scene_txt) = &bundle.scene_aether {
        entries.insert(bundle.manifest.scene.clone(), scene_txt.as_bytes().to_vec());
    }
    if let Some(comp_txt) = &bundle.companion_json {
        let cname = bundle.companion_json_name();
        entries.insert(cname, comp_txt.as_bytes().to_vec());
    }

    if as_zip {
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let zip_bytes = write_zip_stored(&entries);
        fs::write(dest, zip_bytes).map_err(|e| format!("write {}: {e}", dest.display()))?;
        return Ok(());
    }

    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for (rel, data) in entries {
        let Some(clean) = sanitize_relative_path(&rel) else {
            continue;
        };
        let out_path = dest.join(clean);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(out_path, data).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl AetherPortBundle {
    fn companion_json_name(&self) -> String {
        if let Some(name) = &self.manifest.companion_json {
            return name.clone();
        }
        if self.manifest.source_engine == "unreal" {
            "aether_unreal_export.json".to_string()
        } else {
            "aether_unity_export.json".to_string()
        }
    }
}

pub fn report_to_aetherport_bundle(
    report: &ProjectMigrationReport,
    source_files: &HashMap<String, Vec<u8>>,
    parity: Option<&VisualParityReport>,
) -> AetherPortBundle {
    let mut entries = BTreeMap::new();
    let mut assets = Vec::new();
    let mut scripts = Vec::new();
    let mut shaders = Vec::new();
    let mut reference = Vec::new();

    for (raw_path, bytes) in source_files {
        let Some(clean) = sanitize_relative_path(raw_path) else {
            continue;
        };
        let lower = clean.to_ascii_lowercase();
        if is_binary_package_path(&lower) {
            continue;
        }
        if lower.ends_with(".shader")
            || lower.ends_with(".hlsl")
            || lower.ends_with(".cginc")
            || lower.ends_with(".usf")
            || lower.ends_with(".ush")
            || lower.ends_with(".wgsl")
        {
            shaders.push(clean.clone());
        } else if lower.ends_with(".cs")
            || lower.ends_with(".cpp")
            || lower.ends_with(".h")
            || lower.ends_with(".gd")
            || lower.starts_with("scripts/")
        {
            scripts.push(clean.clone());
        } else if lower.starts_with("reference/") {
            reference.push(clean.clone());
        } else if lower.ends_with(".glb")
            || lower.ends_with(".gltf")
            || lower.ends_with(".obj")
            || lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".hdr")
            || lower.ends_with(".wav")
        {
            assets.push(clean.clone());
        }
        entries.insert(clean, bytes.clone());
    }

    for (idx, bp) in report.blueprints.iter().enumerate() {
        let rel = format!("scripts/{}_{}.json", bp.class_name, idx);
        if let Ok(json_txt) = serde_json::to_string_pretty(&bp.to_json()) {
            entries.insert(rel.clone(), json_txt.into_bytes());
            if !scripts.contains(&rel) {
                scripts.push(rel);
            }
        }
    }

    let scene = build_unified_scene_from_migration_report(report, &[]);
    let scene_aether = scene.to_aether_text();
    let companion_json = serde_json::to_string_pretty(&report.to_json()).ok();
    let companion_name = if report.engine == "unreal" {
        "aether_unreal_export.json".to_string()
    } else {
        "aether_unity_export.json".to_string()
    };

    let parity_report_rel = parity.map(|p| {
        let pjson = serde_json::to_string_pretty(&p.to_json()).unwrap_or_default();
        entries.insert("parity/parity_report.json".to_string(), pjson.into_bytes());
        "parity/parity_report.json".to_string()
    });

    let (coordinate_space, scale_to_meters) = match report.engine.as_str() {
        "unreal" => ("unreal_cm".to_string(), 0.01),
        "unity" => ("unity_lh".to_string(), 1.0),
        _ => ("aether_rh".to_string(), 1.0),
    };

    let manifest = AetherPortManifest {
        format: "aetherport.v1".to_string(),
        source_engine: report.engine.clone(),
        coordinate_space,
        scale_to_meters,
        project_name: report.project_name.clone(),
        scene: "scene.aether".to_string(),
        companion_json: Some(companion_name),
        assets,
        scripts,
        shaders,
        reference,
        skipped_drm_packages: report.binary_packages_detected.clone(),
        parity_report: parity_report_rel,
    };

    AetherPortBundle {
        manifest,
        scene_aether: Some(scene_aether),
        companion_json,
        entries,
    }
}

// ============================================================================
// Deterministic AST/IR + BYOK AI-Assisted Transpiler (Scripts & Shaders)
// ============================================================================

#[derive(Clone, Debug)]
pub struct TranspiledScriptUnit {
    pub source_path: String,
    pub source_lang: String,
    pub class_name: String,
    pub aether_script: String,
    pub logic_graph_script: String,
    pub aether_nodes: Vec<Value>,
    pub validated_bytecode_len: usize,
    pub logic_graph_bytecode_len: usize,
    pub vm_dry_run_events: Vec<String>,
    pub ai_attempted: bool,
    pub ai_provider: Option<String>,
    pub ai_mode: String,
    pub ai_fallback_used: bool,
    pub diagnostics: Vec<String>,
}

impl TranspiledScriptUnit {
    pub fn to_json(&self) -> Value {
        json!({
            "source_path": self.source_path,
            "source_lang": self.source_lang,
            "class_name": self.class_name,
            "aether_script": self.aether_script,
            "logic_graph_script": self.logic_graph_script,
            "aether_nodes": self.aether_nodes,
            "validated_bytecode_len": self.validated_bytecode_len,
            "logic_graph_bytecode_len": self.logic_graph_bytecode_len,
            "vm_dry_run_events": self.vm_dry_run_events,
            "ai_attempted": self.ai_attempted,
            "ai_provider": self.ai_provider,
            "ai_mode": self.ai_mode,
            "ai_fallback_used": self.ai_fallback_used,
            "diagnostics": self.diagnostics,
        })
    }
}

#[derive(Clone, Debug)]
pub struct TranspiledMaterialUnit {
    pub source_path: String,
    pub material_name: String,
    pub source_lang: String,
    pub shading_model: String,
    pub material_graph: MaterialGraph,
    pub material_graph_def: MaterialGraphDef,
    pub validated_wgsl_bytes: usize,
    pub validated_hlsl_bytes: usize,
    pub validated_spirv_words: usize,
    pub validated_dxil_bytes: usize,
    pub ai_attempted: bool,
    pub ai_provider: Option<String>,
    pub ai_mode: String,
    pub ai_fallback_used: bool,
    pub diagnostics: Vec<String>,
}

impl TranspiledMaterialUnit {
    pub fn to_json(&self) -> Value {
        json!({
            "source_path": self.source_path,
            "material_name": self.material_name,
            "source_lang": self.source_lang,
            "shading_model": self.shading_model,
            "node_count": self.material_graph.nodes.len(),
            "edge_count": self.material_graph.edges.len(),
            "validated_wgsl_bytes": self.validated_wgsl_bytes,
            "validated_hlsl_bytes": self.validated_hlsl_bytes,
            "validated_spirv_words": self.validated_spirv_words,
            "validated_dxil_bytes": self.validated_dxil_bytes,
            "ai_attempted": self.ai_attempted,
            "ai_provider": self.ai_provider,
            "ai_mode": self.ai_mode,
            "ai_fallback_used": self.ai_fallback_used,
            "diagnostics": self.diagnostics,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProjectTranspilationSummary {
    pub scripts: Vec<TranspiledScriptUnit>,
    pub materials: Vec<TranspiledMaterialUnit>,
    pub ai_requests_attempted: usize,
    pub ai_responses_adopted: usize,
    pub ai_fallbacks: usize,
}

impl ProjectTranspilationSummary {
    pub fn to_json(&self) -> Value {
        json!({
            "script_count": self.scripts.len(),
            "material_count": self.materials.len(),
            "ai_requests_attempted": self.ai_requests_attempted,
            "ai_responses_adopted": self.ai_responses_adopted,
            "ai_fallbacks": self.ai_fallbacks,
            "scripts": self.scripts.iter().map(TranspiledScriptUnit::to_json).collect::<Vec<_>>(),
            "materials": self.materials.iter().map(TranspiledMaterialUnit::to_json).collect::<Vec<_>>(),
        })
    }
}

fn parse_single_blueprint_json(rel_path: &str, item: &Value) -> Option<PortedBlueprintSpec> {
    parse_single_blueprint_json_with_index(rel_path, item, 0)
}

fn parse_single_blueprint_json_with_index(
    rel_path: &str,
    item: &Value,
    idx: usize,
) -> Option<PortedBlueprintSpec> {
    if !item.is_object() {
        return None;
    }
    let class_name = item
        .get("class_name")
        .or_else(|| item.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("BP_Exported_{idx}"));
    let source_file = item
        .get("source_file")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| rel_path.to_string());

    let mut detected_patterns: Vec<String> = item
        .get("detected_patterns")
        .or_else(|| item.get("events"))
        .or_else(|| item.get("functions"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if let Some(parent) = item.get("parent_class").and_then(Value::as_str) {
        if !detected_patterns.iter().any(|p| p == parent) {
            detected_patterns.push(parent.to_string());
        }
    }
    if let Some(trig) = item.get("trigger").and_then(Value::as_str) {
        detected_patterns.push(trig.to_string());
    }
    if let Some(acts) = item.get("actions").and_then(Value::as_array) {
        for act in acts {
            if let Some(s) = act.as_str() {
                detected_patterns.push(s.to_string());
            }
        }
    }
    if let Some(nodes) = item.get("nodes").and_then(Value::as_array) {
        for n in nodes {
            if let Some(t) = n.get("title").or_else(|| n.get("kind")).and_then(Value::as_str) {
                detected_patterns.push(t.to_string());
            }
        }
    }

    let mut aether_nodes: Vec<Value> = item
        .get("aether_nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    if aether_nodes.is_empty() {
        let joined = detected_patterns.join(" ").to_ascii_lowercase();
        let has_on_start = joined.contains("beginplay") || joined.contains("on_start") || joined.contains("start");
        if has_on_start || joined.is_empty() {
            aether_nodes.push(json!({
                "kind": "OnBeginPlay",
                "label": format!("{class_name}.BeginPlay")
            }));
        }
        aether_nodes.push(json!({
            "kind": "OnTick",
            "label": format!("{class_name}.Tick")
        }));
        if joined.contains("damage") || joined.contains("health") {
            aether_nodes.push(json!({ "kind": "SetVar", "name": "health", "value": 100.0 }));
            aether_nodes.push(json!({ "kind": "GetVar", "name": "health" }));
            aether_nodes.push(json!({ "kind": "Compare", "op": "gt", "rhs": 0.0 }));
            aether_nodes.push(json!({ "kind": "Branch", "label": "CheckHealth" }));
        }
        if joined.contains("fire") || joined.contains("shoot") || joined.contains("weapon") {
            aether_nodes.push(json!({ "kind": "PlaySound", "preset": "thump" }));
        } else if joined.contains("sound") || joined.contains("audio") {
            aether_nodes.push(json!({ "kind": "PlaySound", "preset": "blip" }));
        }
        if joined.contains("move") || joined.contains("character") || joined.contains("patrol") {
            aether_nodes.push(json!({
                "kind": "SetTransform",
                "entity": 1,
                "delta_pos": [0.0, 0.0, -0.15]
            }));
        }
        if joined.contains("impulse") || joined.contains("jump") {
            aether_nodes.push(json!({
                "kind": "ApplyImpulse",
                "entity": 1,
                "impulse": [0.0, 4.5, 0.0]
            }));
        }
        if joined.contains("spawn") {
            aether_nodes.push(json!({
                "kind": "SpawnPrefab",
                "prefab": "orb",
                "pos": [0.0, 1.0, -2.5]
            }));
        }
        aether_nodes.push(json!({
            "kind": "EmitEvent",
            "event": format!("{class_name}.Synced")
        }));
    }

    let joined = detected_patterns.join(" ").to_ascii_lowercase();
    let physics_hint = item
        .get("physics_hint")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            if joined.contains("character") {
                Some("character_controller".to_string())
            } else if joined.contains("trace") || joined.contains("weapon") {
                Some("ballistic_raycast".to_string())
            } else {
                None
            }
        });

    let anim_preset_hint = item
        .get("anim_preset_hint")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            if joined.contains("weapon") || joined.contains("shoot") || joined.contains("fire") {
                Some("biped_shooter".to_string())
            } else if joined.contains("survival") || joined.contains("craft") {
                Some("open_world_survival".to_string())
            } else if joined.contains("character") || joined.contains("damage") {
                Some("action_rpg_hero".to_string())
            } else {
                None
            }
        });

    Some(PortedBlueprintSpec {
        source_file,
        class_name,
        detected_patterns,
        aether_nodes,
        physics_hint,
        anim_preset_hint,
    })
}

fn sanitize_ident(raw: &str, fallback: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out = format!("{fallback}_{out}");
    }
    out
}

fn extract_numeric_fields(source_text: &str) -> Vec<(String, f32)> {
    let mut vars = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in source_text.lines() {
        let line = raw.trim();
        if line.starts_with("//") || line.starts_with('#') || line.contains('(') {
            continue;
        }
        let Some((lhs, rhs_raw)) = line.split_once('=') else {
            continue;
        };
        let rhs = rhs_raw
            .trim()
            .trim_end_matches(';')
            .trim_end_matches('f')
            .trim_end_matches('F')
            .trim();
        let Ok(val) = rhs.parse::<f32>() else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        if let Some(ident) = lhs.split_whitespace().last() {
            let clean = sanitize_ident(ident, "var");
            if !matches!(
                clean.as_str(),
                "true" | "false" | "var" | "let" | "if" | "else" | "while" | "on" | "fn"
            ) && seen.insert(clean.clone())
            {
                vars.push((clean, val));
            }
        }
    }
    vars
}

fn extract_input_action_names(source_text: &str) -> Vec<String> {
    let mut actions = Vec::new();
    for pat in ["GetButtonDown(\"", "GetButton(\"", "GetKeyDown(\"", "BindAction(\""] {
        let mut rest = source_text;
        while let Some(idx) = rest.find(pat) {
            let after = &rest[idx + pat.len()..];
            if let Some(end) = after.find('"') {
                let name = after[..end].trim();
                if !name.is_empty() && !actions.iter().any(|a| a == name) {
                    actions.push(name.to_string());
                }
            }
            rest = after;
        }
    }
    actions
}

/// Deterministically transpile C#, Unreal C++, Unreal Blueprint JSON, or GDScript via a
/// structural AST (`ScriptModule`) & IR (`LogicGraph`), compiling and validating bytecode + VM dry-run.
pub fn transpile_script_deterministic(
    source_path: &str,
    source_lang: &str,
    source_text: &str,
) -> Result<TranspiledScriptUnit, String> {
    let lang = source_lang.trim().to_ascii_lowercase();
    let lower = source_text.to_ascii_lowercase();

    let class_name = if lang == "unreal_bp" || source_path.to_ascii_lowercase().ends_with(".json") {
        serde_json::from_str::<Value>(source_text)
            .ok()
            .and_then(|v| {
                v.get("class_name")
                    .or_else(|| v.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "BlueprintLogic".to_string())
    } else if lang == "unreal_cpp" {
        extract_unreal_cpp_class_name(source_text).unwrap_or_else(|| "UnrealActor".to_string())
    } else {
        extract_class_name(source_text, &["class ", "class_name "]).unwrap_or_else(|| {
            Path::new(source_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("GameplayScript")
                .to_string()
        })
    };

    let mut vars = extract_numeric_fields(source_text);
    if !vars.iter().any(|(k, _)| k == "health") && (lower.contains("health") || lower.contains("damage")) {
        vars.push(("health".to_string(), 100.0));
    }
    if !vars.iter().any(|(k, _)| k == "ammo") && (lower.contains("ammo") || lower.contains("weapon") || lower.contains("shoot")) {
        vars.push(("ammo".to_string(), 30.0));
    }
    if !vars.iter().any(|(k, _)| k == "speed") && (lower.contains("move") || lower.contains("character")) {
        vars.push(("speed".to_string(), 5.0));
    }
    if vars.is_empty() {
        vars.push(("active".to_string(), 1.0));
    }

    let has_move = lower.contains("charactercontroller")
        || lower.contains("charactermovement")
        || lower.contains("addmovementinput")
        || lower.contains("move_and_slide")
        || lower.contains("translate")
        || lower.contains("getaxis");
    let has_impulse = lower.contains("rigidbody")
        || lower.contains("addimpulse")
        || lower.contains("addforce");
    let has_weapon = lower.contains("raycast")
        || lower.contains("linetracesingle")
        || lower.contains("fire")
        || lower.contains("shoot")
        || lower.contains("weapon");
    let has_audio = lower.contains("playsound")
        || lower.contains("playoneshot")
        || lower.contains("audiosource");
    let has_spawn = lower.contains("instantiate") || lower.contains("spawnactor");
    let has_weather = lower.contains("weather") || lower.contains("rain") || lower.contains("storm");
    let has_loop = lower.contains("while ") || lower.contains("for (");
    let input_actions = extract_input_action_names(source_text);

    // 1) Build BeginPlay handler
    let mut begin_body = Vec::new();
    let primary_var = vars[0].0.clone();
    let primary_val = vars[0].1;
    begin_body.push(ScriptStmt::Assign(primary_var.clone(), ScriptExpr::Number(primary_val)));
    begin_body.push(ScriptStmt::Action(ScriptActionCall::EmitEvent(format!(
        "{class_name}.BeginPlay"
    ))));

    // 2) Build Tick handler (both full ScriptModule and acyclic LogicGraph-compatible variant)
    let mut tick_full_body = Vec::new();
    let mut tick_graph_body = Vec::new();

    if has_loop {
        tick_full_body.push(ScriptStmt::Let("step".to_string(), ScriptExpr::Number(0.0)));
        tick_full_body.push(ScriptStmt::While {
            cond: ScriptExpr::Binary {
                op: ScriptBinOp::Lt,
                lhs: Box::new(ScriptExpr::Var("step".to_string())),
                rhs: Box::new(ScriptExpr::Number(2.0)),
            },
            body: vec![ScriptStmt::Assign(
                "step".to_string(),
                ScriptExpr::Binary {
                    op: ScriptBinOp::Add,
                    lhs: Box::new(ScriptExpr::Var("step".to_string())),
                    rhs: Box::new(ScriptExpr::Number(1.0)),
                },
            )],
        });
    }

    let mut then_actions = Vec::new();
    if has_move {
        then_actions.push(ScriptStmt::Action(ScriptActionCall::SetTransform {
            entity: 1,
            delta_pos: [0.0, 0.0, -0.15],
        }));
    }
    if has_impulse {
        then_actions.push(ScriptStmt::Action(ScriptActionCall::ApplyImpulse {
            entity: 1,
            impulse: [0.0, 4.5, 0.0],
        }));
    }
    if has_spawn {
        then_actions.push(ScriptStmt::Action(ScriptActionCall::SpawnPrefab {
            prefab: "orb".to_string(),
            pos: [0.0, 1.0, -3.0],
        }));
    }
    if has_weather {
        then_actions.push(ScriptStmt::Action(ScriptActionCall::SetWeather {
            preset: "storm".to_string(),
        }));
    }
    if has_audio && !has_weapon {
        then_actions.push(ScriptStmt::Action(ScriptActionCall::PlaySound {
            preset: "blip".to_string(),
        }));
    }
    then_actions.push(ScriptStmt::Action(ScriptActionCall::EmitEvent(format!(
        "{class_name}.TickReady"
    ))));

    let gate_var = if vars.iter().any(|(k, _)| k == "health") {
        "health".to_string()
    } else {
        primary_var.clone()
    };

    // LogicGraph lowering requires `acc = <var>; cond = acc > 0; if cond { ... }`
    let acc_setup = ScriptStmt::SetAcc(ScriptExpr::Var(gate_var));
    let cond_setup = ScriptStmt::SetCond(ScriptExpr::Binary {
        op: ScriptBinOp::Gt,
        lhs: Box::new(ScriptExpr::Acc),
        rhs: Box::new(ScriptExpr::Number(0.0)),
    });
    let if_stmt = ScriptStmt::If {
        cond: ScriptExpr::Cond,
        then_body: then_actions,
        else_body: vec![ScriptStmt::Action(ScriptActionCall::EmitEvent(format!(
            "{class_name}.Idle"
        )))],
    };

    tick_full_body.push(acc_setup.clone());
    tick_full_body.push(cond_setup.clone());
    tick_full_body.push(if_stmt.clone());

    tick_graph_body.push(acc_setup);
    tick_graph_body.push(cond_setup);
    tick_graph_body.push(if_stmt);

    let mut handlers_full = vec![
        ScriptHandler {
            trigger: ScriptTrigger::BeginPlay,
            body: begin_body.clone(),
        },
        ScriptHandler {
            trigger: ScriptTrigger::Tick,
            body: tick_full_body,
        },
    ];
    let mut handlers_graph = vec![
        ScriptHandler {
            trigger: ScriptTrigger::BeginPlay,
            body: begin_body,
        },
        ScriptHandler {
            trigger: ScriptTrigger::Tick,
            body: tick_graph_body,
        },
    ];

    if has_weapon || !input_actions.is_empty() {
        let action_name = input_actions
            .first()
            .cloned()
            .unwrap_or_else(|| "Fire".to_string());
        let input_body = vec![
            ScriptStmt::Action(ScriptActionCall::PlaySound {
                preset: "thump".to_string(),
            }),
            ScriptStmt::Action(ScriptActionCall::EmitEvent(format!(
                "{class_name}.{action_name}"
            ))),
        ];
        handlers_full.push(ScriptHandler {
            trigger: ScriptTrigger::InputAction(action_name.clone()),
            body: input_body.clone(),
        });
        handlers_graph.push(ScriptHandler {
            trigger: ScriptTrigger::InputAction(action_name),
            body: input_body,
        });
    }

    let full_module = ScriptModule {
        vars: vars.clone(),
        handlers: handlers_full,
    };
    let graph_module = ScriptModule {
        vars,
        handlers: handlers_graph,
    };

    let aether_script = ast_to_source(&full_module);
    let logic_graph_script = ast_to_source(&graph_module);

    let bytecode = ScriptCompiler::compile_source(&aether_script)
        .map_err(|e| format!("compile transpiled script '{source_path}': {e}"))?;
    let graph = LogicGraph::from_script_source(&logic_graph_script)
        .map_err(|e| format!("lower LogicGraph '{source_path}': {e}"))?;
    let graph_bc = graph
        .compile_bytecode()
        .map_err(|e| format!("compile LogicGraph bytecode '{source_path}': {e}"))?;

    // Dry-run VM verification
    let mut vm = ScriptVm::new();
    let mut ctx = LogicContext::default();
    {
        let mut host = LogicContextHost::new(&mut ctx);
        vm.run_trigger(&bytecode, &LogicTrigger::BeginPlay, &mut host)
            .map_err(|e| format!("VM BeginPlay dry-run '{source_path}': {e:?}"))?;
        vm.run_trigger(&bytecode, &LogicTrigger::Tick, &mut host)
            .map_err(|e| format!("VM Tick dry-run '{source_path}': {e:?}"))?;
    }

    let aether_nodes = logic_graph_to_node_json(&graph, &class_name);

    Ok(TranspiledScriptUnit {
        source_path: source_path.to_string(),
        source_lang: lang,
        class_name,
        aether_script,
        logic_graph_script,
        aether_nodes,
        validated_bytecode_len: bytecode.code.len(),
        logic_graph_bytecode_len: graph_bc.code.len(),
        vm_dry_run_events: ctx.events,
        ai_attempted: false,
        ai_provider: None,
        ai_mode: "deterministic_ast_ir".to_string(),
        ai_fallback_used: false,
        diagnostics: vec![format!(
            "AST->AetherScript ({} opcodes) + LogicGraph ({} opcodes) validated via ScriptVm",
            bytecode.code.len(),
            graph_bc.code.len()
        )],
    })
}

fn logic_graph_to_node_json(graph: &LogicGraph, class_name: &str) -> Vec<Value> {
    graph
        .nodes
        .iter()
        .map(|n| match &n.kind {
            LogicNodeKind::OnBeginPlay => json!({ "kind": "OnBeginPlay", "label": format!("{class_name}.BeginPlay") }),
            LogicNodeKind::OnTick => json!({ "kind": "OnTick", "label": format!("{class_name}.Tick") }),
            LogicNodeKind::OnInputAction(a) => json!({ "kind": "OnInputAction", "action": a }),
            LogicNodeKind::OnOverlap(id) => json!({ "kind": "OnOverlap", "entity": id }),
            LogicNodeKind::Branch => json!({ "kind": "Branch", "label": "Branch" }),
            LogicNodeKind::Compare { op, rhs } => json!({
                "kind": "Compare",
                "op": match op {
                    CompareOp::Eq => "eq",
                    CompareOp::Ne => "ne",
                    CompareOp::Lt => "lt",
                    CompareOp::Le => "le",
                    CompareOp::Gt => "gt",
                    CompareOp::Ge => "ge",
                },
                "rhs": rhs
            }),
            LogicNodeKind::MathOp { op, rhs } => json!({
                "kind": "MathOp",
                "op": match op {
                    MathOpKind::Add => "add",
                    MathOpKind::Sub => "sub",
                    MathOpKind::Mul => "mul",
                    MathOpKind::Div => "div",
                    MathOpKind::Min => "min",
                    MathOpKind::Max => "max",
                },
                "rhs": rhs
            }),
            LogicNodeKind::SetTransform { entity, delta_pos } => {
                json!({ "kind": "SetTransform", "entity": entity, "delta_pos": delta_pos })
            }
            LogicNodeKind::ApplyImpulse { entity, impulse } => {
                json!({ "kind": "ApplyImpulse", "entity": entity, "impulse": impulse })
            }
            LogicNodeKind::SpawnPrefab { prefab, pos } => {
                json!({ "kind": "SpawnPrefab", "prefab": prefab, "pos": pos })
            }
            LogicNodeKind::PlaySound { preset } => json!({ "kind": "PlaySound", "preset": preset }),
            LogicNodeKind::SetWeather { preset } => json!({ "kind": "SetWeather", "preset": preset }),
            LogicNodeKind::SetVar(name, val) => json!({ "kind": "SetVar", "name": name, "value": val }),
            LogicNodeKind::GetVar(name) => json!({ "kind": "GetVar", "name": name }),
            LogicNodeKind::SetAcc(v) => json!({ "kind": "SetAcc", "value": v }),
            LogicNodeKind::EmitEvent(ev) => json!({ "kind": "EmitEvent", "event": ev }),
        })
        .collect()
}

fn extract_shader_float(text: &str, keys: &[&str], default: f32) -> f32 {
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        for key in keys {
            let key_lc = key.to_ascii_lowercase();
            if let Some(idx) = lower.find(&key_lc) {
                let tail = &line[idx + key_lc.len()..];
                if let Some((_, after)) = tail.split_once('=') {
                    let token: String = after
                        .trim()
                        .chars()
                        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
                        .collect();
                    if let Ok(v) = token.parse::<f32>() {
                        if v.is_finite() {
                            return v;
                        }
                    }
                }
            }
        }
    }
    default
}

fn extract_shader_color(text: &str, keys: &[&str], default: [f32; 3]) -> [f32; 3] {
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        for key in keys {
            let key_lc = key.to_ascii_lowercase();
            if let Some(idx) = lower.find(&key_lc) {
                let tail = &line[idx + key_lc.len()..];
                let after_eq = tail.split_once('=').map_or(tail, |(_, rhs)| rhs);
                if let (Some(lp), Some(rp)) = (after_eq.find('('), after_eq.find(')')) {
                    if rp > lp {
                        let nums: Vec<f32> = after_eq[lp + 1..rp]
                            .split(',')
                            .filter_map(|s| s.trim().parse::<f32>().ok())
                            .collect();
                        if nums.len() >= 3 {
                            return [nums[0], nums[1], nums[2]];
                        }
                    }
                }
            }
        }
    }
    default
}

/// Deterministically transpile Unity ShaderLab/HLSL or Unreal Material/Shader sources into a
/// validated `aether_render::MaterialGraph` (compiled to WGSL, HLSL, SPIR-V, and DXIL if `dxc.exe` exists)
/// plus a `MaterialGraphDef` for `UnifiedScene`.
pub fn transpile_shader_to_material_graph(
    source_path: &str,
    source_lang: &str,
    source_text: &str,
) -> Result<TranspiledMaterialUnit, String> {
    let lower = source_text.to_ascii_lowercase();
    let json_val = serde_json::from_str::<Value>(source_text).ok();

    let mut material_name = Path::new(source_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("PortedShader")
        .to_string();

    if let Some(idx) = source_text.find("Shader \"") {
        let after = &source_text[idx + "Shader \"".len()..];
        if let Some(end) = after.find('"') {
            let sname = after[..end].trim();
            if !sname.is_empty() {
                material_name = sname.rsplit('/').next().unwrap_or(sname).to_string();
            }
        }
    } else if let Some(v) = &json_val {
        if let Some(name) = v.get("name").and_then(Value::as_str) {
            material_name = name.to_string();
        }
    }

    // Detect shading model
    let (shading_model, core_shading_model, shading_label) = if lower.contains("subsurface_skin")
        || lower.contains("subsurfaceskin")
        || (lower.contains("subsurface") && lower.contains("skin"))
    {
        (
            MaterialShadingModel::SubsurfaceSkin,
            MaterialShaderModel::SubsurfaceSkin,
            "subsurface_skin",
        )
    } else if lower.contains("foliage") || lower.contains("subsurface_foliage") {
        (
            MaterialShadingModel::SubsurfaceFoliage,
            MaterialShaderModel::SubsurfaceFoliage,
            "subsurface_foliage",
        )
    } else if lower.contains("clearcoat") || lower.contains("clear_coat") {
        (
            MaterialShadingModel::Clearcoat,
            MaterialShaderModel::Clearcoat,
            "clearcoat",
        )
    } else if lower.contains("marschner") || lower.contains("hair") {
        (
            MaterialShadingModel::MarschnerHair,
            MaterialShaderModel::MarschnerHair,
            "marschner_hair",
        )
    } else if lower.contains("cloth") || lower.contains("sheen") {
        (
            MaterialShadingModel::ClothSheen,
            MaterialShaderModel::ClothSheen,
            "cloth_sheen",
        )
    } else if lower.contains("water") || lower.contains("caustic") {
        (
            MaterialShadingModel::Water,
            MaterialShaderModel::Water,
            "water",
        )
    } else {
        (
            MaterialShadingModel::StandardPbr,
            MaterialShaderModel::StandardPbr,
            "standard_pbr",
        )
    };

    let mut base_color = extract_shader_color(
        source_text,
        &["_BaseColor", "_Color", "BaseColor"],
        [0.78, 0.80, 0.84],
    );
    let mut metallic = extract_shader_float(source_text, &["_Metallic", "Metallic"], 0.1).clamp(0.0, 1.0);
    let mut roughness = if lower.contains("_smoothness") || lower.contains("_glossiness") {
        let s = extract_shader_float(source_text, &["_Smoothness", "_Glossiness"], 0.5);
        (1.0 - s).clamp(0.04, 1.0)
    } else {
        extract_shader_float(source_text, &["_Roughness", "Roughness"], 0.45).clamp(0.04, 1.0)
    };
    let mut emissive = extract_shader_color(
        source_text,
        &["_EmissionColor", "Emissive"],
        [0.0, 0.0, 0.0],
    );
    let mut alpha_cutoff = extract_shader_float(source_text, &["_Cutoff", "OpacityMaskClipValue"], 0.5).clamp(0.0, 1.0);
    let mut double_sided = if json_val.is_some() {
        false
    } else {
        lower.contains("cull off")
            || lower.contains("twosided")
            || lower.contains("double_sided = true")
            || lower.contains("double_sided: true")
            || lower.contains("double_sided=true")
            || lower.contains("double_sided:true")
    };

    if let Some(v) = &json_val {
        if v.get("albedo").is_some() || v.get("base_color").is_some() {
            base_color = parse_json_vec3(v.get("albedo").or_else(|| v.get("base_color")), base_color);
        }
        if let Some(m) = v.get("metallic").and_then(Value::as_f64) {
            metallic = (m as f32).clamp(0.0, 1.0);
        }
        if let Some(r) = v.get("roughness").and_then(Value::as_f64) {
            roughness = (r as f32).clamp(0.04, 1.0);
        }
        if v.get("emission").is_some() || v.get("emissive").is_some() {
            emissive = parse_json_vec3(v.get("emission").or_else(|| v.get("emissive")), emissive);
        }
        if let Some(ds) = v
            .get("double_sided")
            .or_else(|| v.get("two_sided"))
            .and_then(Value::as_bool)
        {
            double_sided = ds;
        }
        if let Some(ac) = v.get("alpha_cutoff").and_then(Value::as_f64) {
            alpha_cutoff = (ac as f32).clamp(0.0, 1.0);
        }
    }

    let has_tex = lower.contains("tex2d")
        || lower.contains("sample_texture2d")
        || lower.contains("texturesample")
        || lower.contains("_maintex")
        || lower.contains("_basemap");
    let has_normal_map = lower.contains("unpacknormal") || lower.contains("_bumpmap") || lower.contains("normalmap");
    let has_fresnel = lower.contains("fresnel");
    let has_pow = lower.contains("pow(") || lower.contains("power");

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut def_nodes = Vec::new();
    let mut def_edges = Vec::new();
    let mut nid = 1u32;

    let out_id = nid;
    nid += 1;
    nodes.push(MaterialNode {
        id: out_id,
        kind: MaterialNodeKind::MaterialOutput { shading_model },
    });
    def_nodes.push(MaterialNodeDef {
        id: out_id,
        kind: "MaterialOutput".to_string(),
        params: BTreeMap::new(),
    });

    if has_tex {
        let uv_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: uv_id,
            kind: MaterialNodeKind::InputUv,
        });
        let tex_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: tex_id,
            kind: MaterialNodeKind::Texture2DAsset { slot: 0, srgb: true },
        });
        let samp_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: samp_id,
            kind: MaterialNodeKind::TextureSample { srgb: true },
        });
        edges.push(MaterialEdge {
            from_node: tex_id,
            from_pin: "tex".into(),
            to_node: samp_id,
            to_pin: "tex".into(),
        });
        edges.push(MaterialEdge {
            from_node: uv_id,
            from_pin: "uv".into(),
            to_node: samp_id,
            to_pin: "uv".into(),
        });

        let tint_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: tint_id,
            kind: MaterialNodeKind::ConstVec3(base_color),
        });
        let mul_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: mul_id,
            kind: MaterialNodeKind::Mul,
        });
        edges.push(MaterialEdge {
            from_node: samp_id,
            from_pin: "rgb".into(),
            to_node: mul_id,
            to_pin: "a".into(),
        });
        edges.push(MaterialEdge {
            from_node: tint_id,
            from_pin: "value".into(),
            to_node: mul_id,
            to_pin: "b".into(),
        });
        edges.push(MaterialEdge {
            from_node: mul_id,
            from_pin: "result".into(),
            to_node: out_id,
            to_pin: "base_color".into(),
        });

        if has_normal_map {
            let ntex_id = nid;
            nid += 1;
            nodes.push(MaterialNode {
                id: ntex_id,
                kind: MaterialNodeKind::Texture2DAsset { slot: 1, srgb: false },
            });
            let nsamp_id = nid;
            nid += 1;
            nodes.push(MaterialNode {
                id: nsamp_id,
                kind: MaterialNodeKind::TextureSample { srgb: false },
            });
            let unpack_id = nid;
            nid += 1;
            nodes.push(MaterialNode {
                id: unpack_id,
                kind: MaterialNodeKind::UnpackNormal { scale: 1.0 },
            });
            edges.push(MaterialEdge {
                from_node: ntex_id,
                from_pin: "tex".into(),
                to_node: nsamp_id,
                to_pin: "tex".into(),
            });
            edges.push(MaterialEdge {
                from_node: uv_id,
                from_pin: "uv".into(),
                to_node: nsamp_id,
                to_pin: "uv".into(),
            });
            edges.push(MaterialEdge {
                from_node: nsamp_id,
                from_pin: "rgb".into(),
                to_node: unpack_id,
                to_pin: "encoded".into(),
            });
            edges.push(MaterialEdge {
                from_node: unpack_id,
                from_pin: "normal".into(),
                to_node: out_id,
                to_pin: "normal".into(),
            });
        }
    } else {
        let col_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: col_id,
            kind: MaterialNodeKind::ConstVec3(base_color),
        });
        edges.push(MaterialEdge {
            from_node: col_id,
            from_pin: "value".into(),
            to_node: out_id,
            to_pin: "base_color".into(),
        });
    }

    // Metallic parameter
    let met_id = nid;
    nid += 1;
    nodes.push(MaterialNode {
        id: met_id,
        kind: MaterialNodeKind::Parameter {
            name: "metallic".into(),
            default: MaterialParam::Float(metallic),
        },
    });
    edges.push(MaterialEdge {
        from_node: met_id,
        from_pin: "value".into(),
        to_node: out_id,
        to_pin: "metallic".into(),
    });

    // Roughness (with Pow node if shader uses pow())
    let rough_id = nid;
    nid += 1;
    nodes.push(MaterialNode {
        id: rough_id,
        kind: MaterialNodeKind::Parameter {
            name: "roughness".into(),
            default: MaterialParam::Float(roughness),
        },
    });
    if has_pow {
        let exp_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: exp_id,
            kind: MaterialNodeKind::ConstFloat(1.2),
        });
        let pow_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: pow_id,
            kind: MaterialNodeKind::Pow,
        });
        edges.push(MaterialEdge {
            from_node: rough_id,
            from_pin: "value".into(),
            to_node: pow_id,
            to_pin: "base".into(),
        });
        edges.push(MaterialEdge {
            from_node: exp_id,
            from_pin: "value".into(),
            to_node: pow_id,
            to_pin: "exp".into(),
        });
        edges.push(MaterialEdge {
            from_node: pow_id,
            from_pin: "value".into(),
            to_node: out_id,
            to_pin: "roughness".into(),
        });
    } else {
        edges.push(MaterialEdge {
            from_node: rough_id,
            from_pin: "value".into(),
            to_node: out_id,
            to_pin: "roughness".into(),
        });
    }

    if has_fresnel {
        let wn_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: wn_id,
            kind: MaterialNodeKind::InputWorldNormal,
        });
        let vd_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: vd_id,
            kind: MaterialNodeKind::InputViewDir,
        });
        let fr_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: fr_id,
            kind: MaterialNodeKind::Fresnel {
                power: 5.0,
                f0: 0.04,
            },
        });
        let em_a = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: em_a,
            kind: MaterialNodeKind::ConstVec3(emissive),
        });
        let em_b = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: em_b,
            kind: MaterialNodeKind::ConstVec3([
                (emissive[0] + 0.15).min(1.0),
                (emissive[1] + 0.25).min(1.0),
                (emissive[2] + 0.35).min(1.0),
            ]),
        });
        let lerp_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: lerp_id,
            kind: MaterialNodeKind::Lerp,
        });
        edges.push(MaterialEdge {
            from_node: wn_id,
            from_pin: "world_normal".into(),
            to_node: fr_id,
            to_pin: "normal".into(),
        });
        edges.push(MaterialEdge {
            from_node: vd_id,
            from_pin: "view_dir".into(),
            to_node: fr_id,
            to_pin: "view_dir".into(),
        });
        edges.push(MaterialEdge {
            from_node: em_a,
            from_pin: "value".into(),
            to_node: lerp_id,
            to_pin: "a".into(),
        });
        edges.push(MaterialEdge {
            from_node: em_b,
            from_pin: "value".into(),
            to_node: lerp_id,
            to_pin: "b".into(),
        });
        edges.push(MaterialEdge {
            from_node: fr_id,
            from_pin: "value".into(),
            to_node: lerp_id,
            to_pin: "t".into(),
        });
        edges.push(MaterialEdge {
            from_node: lerp_id,
            from_pin: "value".into(),
            to_node: out_id,
            to_pin: "emissive".into(),
        });
    } else if emissive[0] > 0.0 || emissive[1] > 0.0 || emissive[2] > 0.0 {
        let em_id = nid;
        nid += 1;
        nodes.push(MaterialNode {
            id: em_id,
            kind: MaterialNodeKind::ConstVec3(emissive),
        });
        edges.push(MaterialEdge {
            from_node: em_id,
            from_pin: "value".into(),
            to_node: out_id,
            to_pin: "emissive".into(),
        });
    }

    let _ = nid;

    // Also populate UnifiedScene-compatible `MaterialGraphDef` nodes/edges
    let mut def_base_params = BTreeMap::new();
    def_base_params.insert("r".into(), base_color[0]);
    def_base_params.insert("g".into(), base_color[1]);
    def_base_params.insert("b".into(), base_color[2]);
    def_nodes.push(MaterialNodeDef {
        id: 200,
        kind: "ConstVec3".to_string(),
        params: def_base_params,
    });
    def_edges.push(MaterialEdgeDef {
        from_node: 200,
        from_slot: "value".into(),
        to_node: out_id,
        to_slot: "base_color".into(),
    });

    let graph = MaterialGraph {
        name: material_name.clone(),
        shading_model,
        nodes,
        edges,
        double_sided,
        alpha_blend: false,
    };

    let mut targets = vec![
        MaterialCompileTarget::Wgsl,
        MaterialCompileTarget::Hlsl,
        MaterialCompileTarget::SpirV,
    ];
    if find_windows_dxc_exe().is_some() {
        targets.push(MaterialCompileTarget::Dxil);
    }

    let compiled = Renderer::compile_material_graph(&graph, &targets)
        .map_err(|e| format!("compile MaterialGraph '{source_path}': {e}"))?;

    let material_graph_def = MaterialGraphDef {
        id: MaterialId(1),
        name: material_name.clone(),
        preset: "custom".to_string(),
        shader_model: core_shading_model,
        base_color: [base_color[0], base_color[1], base_color[2], 1.0],
        metallic,
        roughness,
        emissive,
        alpha_cutoff,
        double_sided,
        graph_nodes: def_nodes,
        graph_edges: def_edges,
        ..Default::default()
    };

    let wgsl_len = compiled.wgsl.len();
    let hlsl_len = compiled.hlsl.as_ref().map_or(0, String::len);
    let spirv_len = compiled.spirv.as_ref().map_or(0, Vec::len);
    let dxil_len = compiled.dxil.as_ref().map_or(0, Vec::len);

    Ok(TranspiledMaterialUnit {
        source_path: source_path.to_string(),
        material_name,
        source_lang: source_lang.to_string(),
        shading_model: shading_label.to_string(),
        material_graph: graph,
        material_graph_def,
        validated_wgsl_bytes: wgsl_len,
        validated_hlsl_bytes: hlsl_len,
        validated_spirv_words: spirv_len,
        validated_dxil_bytes: dxil_len,
        ai_attempted: false,
        ai_provider: None,
        ai_mode: "deterministic_mat_graph".to_string(),
        ai_fallback_used: false,
        diagnostics: vec![format!(
            "MaterialGraph validated via Naga (WGSL={wgsl_len}B, HLSL={hlsl_len}B, SPIR-V={spirv_len} words)"
        )],
    })
}

const TRANSPILER_SYSTEM_PROMPT: &str = "\
You are AetherEngine's deterministic-validated code and shader transpiler.\n\
Return JSON matching {\"reply\": \"...\", \"tool_calls\": [{\"tool\": \"aether_transpile\", \"args\": {\"aether_script\": \"...\", \"material_graph\": {...}}}], \"done\": true}.\n\
AetherScript uses `var x = 1;`, `on begin_play { ... }`, `on tick { ... }`, `on input(\"Fire\") { ... }`, `set_transform(1, 0, 0, -0.15);`, `apply_impulse(1, 0, 4.5, 0);`, `play_sound(\"thump\");`, `emit_event(\"Ready\");`.\n\
MaterialGraph uses `shading_model`, `base_color`, `metallic`, `roughness`, `emissive`.";

pub fn active_coding_provider(hub: &crate::ai_hub::AiHub, preferred: Option<&str>) -> Option<String> {
    if !hub.allow_network() {
        return None;
    }
    if let Some(p) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        let lc = p.to_ascii_lowercase();
        if matches!(
            lc.as_str(),
            "openai_codex" | "anthropic_claude" | "google_gemini" | "local_ollama"
        ) {
            return Some(lc);
        }
    }
    let list = hub.list_accounts_json();
    if let Some(arr) = list.get("coding_agents").and_then(Value::as_array) {
        for cand in ["openai_codex", "anthropic_claude", "google_gemini", "local_ollama"] {
            if arr.iter().any(|entry| {
                entry.get("id").and_then(Value::as_str) == Some(cand)
                    && entry.get("signed_in").and_then(Value::as_bool) == Some(true)
            }) {
                return Some(cand.to_string());
            }
        }
    }
    None
}

fn extract_ai_candidate_payload(ai_resp: &Value) -> (Option<String>, Option<Value>) {
    let mut script_cand: Option<String> = None;
    let mut mat_cand: Option<Value> = None;

    if let Some(tcs) = ai_resp.get("tool_calls").and_then(Value::as_array) {
        for tc in tcs {
            if let Some(args) = tc.get("args") {
                if script_cand.is_none() {
                    script_cand = args
                        .get("aether_script")
                        .or_else(|| args.get("script"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                if mat_cand.is_none() {
                    if let Some(mg) = args.get("material_graph") {
                        if mg.is_object() {
                            mat_cand = Some(mg.clone());
                        }
                    }
                }
            }
        }
    }

    if script_cand.is_none() || mat_cand.is_none() {
        if let Some(reply) = ai_resp.get("reply").and_then(Value::as_str) {
            if let Ok(parsed) = serde_json::from_str::<Value>(reply) {
                if script_cand.is_none() {
                    script_cand = parsed
                        .get("aether_script")
                        .or_else(|| parsed.get("script"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                if mat_cand.is_none() {
                    if let Some(mg) = parsed.get("material_graph") {
                        if mg.is_object() {
                            mat_cand = Some(mg.clone());
                        }
                    }
                }
            }
        }
    }

    (script_cand, mat_cand)
}

fn strip_while_stmts(stmts: &[ScriptStmt]) -> Vec<ScriptStmt> {
    let mut out = Vec::with_capacity(stmts.len());
    for st in stmts {
        match st {
            ScriptStmt::While { .. } => {}
            ScriptStmt::If {
                cond,
                then_body,
                else_body,
            } => out.push(ScriptStmt::If {
                cond: cond.clone(),
                then_body: strip_while_stmts(then_body),
                else_body: strip_while_stmts(else_body),
            }),
            other => out.push(other.clone()),
        }
    }
    out
}

fn lower_module_to_acyclic_logic_graph(module: &ScriptModule, canonical: &str) -> Option<(LogicGraph, String)> {
    if let Ok(lg) = LogicGraph::from_script_source(canonical) {
        return Some((lg, canonical.to_string()));
    }
    let acyclic = ScriptModule {
        vars: module.vars.clone(),
        handlers: module
            .handlers
            .iter()
            .map(|h| ScriptHandler {
                trigger: h.trigger.clone(),
                body: strip_while_stmts(&h.body),
            })
            .collect(),
    };
    let lg = ast_to_logic_graph(&acyclic).ok()?;
    let script = ast_to_source(&acyclic);
    Some((lg, script))
}

/// Transpile a shader/material source using BYOK AI when configured, validating through
/// `Renderer::compile_material_graph` and falling back cleanly to deterministic transpilation.
pub fn transpile_shader_with_ai_or_fallback(
    hub: Option<&crate::ai_hub::AiHub>,
    provider: Option<&str>,
    source_path: &str,
    source_lang: &str,
    source_text: &str,
) -> Result<TranspiledMaterialUnit, String> {
    let mut unit = transpile_shader_to_material_graph(source_path, source_lang, source_text)?;

    if let Some(h) = hub {
        if let Some(prov) = active_coding_provider(h, provider) {
            unit.ai_attempted = true;
            unit.ai_provider = Some(prov.clone());
            let prompt = format!(
                "Transpile shader '{source_path}' ({source_lang}) into Aether MaterialGraph JSON:\n{source_text}"
            );
            let resp = h.plan_agent_turn_with_history(
                &prov,
                None,
                Some(TRANSPILER_SYSTEM_PROMPT),
                &[crate::ai_hub::ChatMessage::user(&prompt)],
                &json!({ "task": "shader_transpile", "source_path": source_path }),
            );
            let mode = resp.get("mode").and_then(Value::as_str).unwrap_or("deterministic");
            unit.ai_mode = mode.to_string();
            let (_, mat_cand) = extract_ai_candidate_payload(&resp);
            let mut adopted = false;
            if mode == "live_llm" {
                if let Some(mc) = mat_cand {
                    if let Ok(cand_str) = serde_json::to_string(&mc) {
                        if let Ok(ai_unit) =
                            transpile_shader_to_material_graph(source_path, source_lang, &cand_str)
                        {
                            unit.material_name = ai_unit.material_name;
                            unit.shading_model = ai_unit.shading_model;
                            unit.material_graph = ai_unit.material_graph;
                            unit.material_graph_def = ai_unit.material_graph_def;
                            unit.validated_wgsl_bytes = ai_unit.validated_wgsl_bytes;
                            unit.validated_hlsl_bytes = ai_unit.validated_hlsl_bytes;
                            unit.validated_spirv_words = ai_unit.validated_spirv_words;
                            unit.validated_dxil_bytes = ai_unit.validated_dxil_bytes;
                            unit.ai_fallback_used = false;
                            unit.diagnostics.push(format!(
                                "AI candidate from '{prov}' validated via Naga"
                            ));
                            adopted = true;
                        }
                    }
                }
            }
            if !adopted {
                unit.ai_fallback_used = true;
                unit.diagnostics.push(format!(
                    "AI response from '{prov}' did not yield compiler-validated MaterialGraph; used deterministic AST/IR transpiler"
                ));
            }
        }
    }
    Ok(unit)
}

/// Transpile a script/Blueprint source using BYOK AI when configured, validating through
/// `ScriptCompiler`, `ScriptVm`, and `LogicGraph`, and falling back cleanly on error/rejection.
pub fn transpile_script_with_ai_or_fallback(
    hub: Option<&crate::ai_hub::AiHub>,
    provider: Option<&str>,
    source_path: &str,
    source_lang: &str,
    source_text: &str,
) -> Result<TranspiledScriptUnit, String> {
    let mut unit = transpile_script_deterministic(source_path, source_lang, source_text)?;

    if let Some(h) = hub {
        if let Some(prov) = active_coding_provider(h, provider) {
            unit.ai_attempted = true;
            unit.ai_provider = Some(prov.clone());
            let prompt = format!(
                "Transpile {source_lang} file '{source_path}' into validated AetherScript:\n{source_text}"
            );
            let resp = h.plan_agent_turn_with_history(
                &prov,
                None,
                Some(TRANSPILER_SYSTEM_PROMPT),
                &[crate::ai_hub::ChatMessage::user(&prompt)],
                &json!({ "task": "script_transpile", "source_path": source_path }),
            );
            let mode = resp.get("mode").and_then(Value::as_str).unwrap_or("deterministic");
            unit.ai_mode = mode.to_string();
            let (script_cand, _) = extract_ai_candidate_payload(&resp);
            let mut adopted = false;
            if mode == "live_llm" {
                if let Some(cand) = script_cand {
                    if let Ok(module) = parse_script_source(&cand) {
                        if let Ok(bc) = ScriptCompiler::compile(&module) {
                            let canonical = ast_to_source(&module);
                            let mut vm = ScriptVm::new();
                            vm.seed_default_vars(&bc);
                            let mut ctx = LogicContext::default();
                            let dry_run_ok = {
                                let mut host = LogicContextHost::new(&mut ctx);
                                vm.run_trigger(&bc, &LogicTrigger::BeginPlay, &mut host).is_ok()
                                    && vm.run_trigger(&bc, &LogicTrigger::Tick, &mut host).is_ok()
                            };
                            if dry_run_ok {
                                unit.aether_script = canonical.clone();
                                unit.validated_bytecode_len = bc.code.len();
                                unit.vm_dry_run_events = ctx.events;
                                if let Some((lg, lg_script)) =
                                    lower_module_to_acyclic_logic_graph(&module, &canonical)
                                {
                                    if let Ok(lg_bc) = lg.compile_bytecode() {
                                        unit.logic_graph_script = lg_script;
                                        unit.logic_graph_bytecode_len = lg_bc.code.len();
                                        unit.aether_nodes =
                                            logic_graph_to_node_json(&lg, &unit.class_name);
                                    }
                                }
                                unit.ai_fallback_used = false;
                                unit.diagnostics.push(format!(
                                    "AI candidate from '{prov}' compiled ({} opcodes) & VM-validated",
                                    bc.code.len()
                                ));
                                adopted = true;
                            }
                        }
                    }
                }
            }
            if !adopted {
                unit.ai_fallback_used = true;
                unit.diagnostics.push(format!(
                    "AI response from '{prov}' did not yield compiler-validated AetherScript; used deterministic AST/IR transpiler"
                ));
            }
        }
    }

    Ok(unit)
}

/// Transpile a script or shader using BYOK AI (`AiHub::plan_agent_turn_with_history`) when an active
/// coding provider is configured and network is allowed, validating any AI candidate through
/// `ScriptCompiler` / `Renderer::compile_material_graph` and falling back cleanly to the
/// deterministic AST/IR transpiler on error, offline mode, or compiler rejection.
pub fn transpile_with_ai_or_fallback(
    hub: Option<&crate::ai_hub::AiHub>,
    provider: Option<&str>,
    source_path: &str,
    source_text: &str,
    target_kind: &str,
) -> Value {
    let lower_path = source_path.to_ascii_lowercase();
    let is_shader = matches!(target_kind, "shader" | "material" | "shaderlab" | "hlsl" | "unreal_mat")
        || lower_path.ends_with(".shader")
        || lower_path.ends_with(".hlsl")
        || lower_path.ends_with(".cginc")
        || lower_path.ends_with(".usf")
        || lower_path.ends_with(".ush")
        || lower_path.ends_with(".wgsl");

    if is_shader {
        let lang = if lower_path.ends_with(".shader") {
            "shaderlab"
        } else if lower_path.ends_with(".usf") || lower_path.ends_with(".ush") {
            "unreal_mat"
        } else {
            "hlsl"
        };
        return match transpile_shader_with_ai_or_fallback(hub, provider, source_path, lang, source_text) {
            Ok(unit) => unit.to_json(),
            Err(e) => json!({ "ok": false, "error": e }),
        };
    }

    let lang = if lower_path.ends_with(".cpp") || lower_path.ends_with(".h") || lower_path.ends_with(".hpp") {
        "unreal_cpp"
    } else if lower_path.ends_with(".json") {
        "unreal_bp"
    } else if lower_path.ends_with(".gd") {
        "gdscript"
    } else {
        "csharp"
    };

    match transpile_script_with_ai_or_fallback(hub, provider, source_path, lang, source_text) {
        Ok(unit) => unit.to_json(),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn is_material_json_text(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .is_some_and(|v| v.get("expressions").is_some() || v.get("shading_model").is_some())
}

/// Transpile all scripts, blueprints, and shaders discovered in a project/bundle, invoking BYOK AI
/// when configured and validating every unit via `ScriptCompiler`/`LogicGraph`/`MaterialGraph`.
pub fn transpile_project_sources(
    hub: Option<&crate::ai_hub::AiHub>,
    provider: Option<&str>,
    report: &ProjectMigrationReport,
    source_texts: &[(String, String)],
) -> ProjectTranspilationSummary {
    let mut summary = ProjectTranspilationSummary::default();
    let mut ai_budget_remaining = 4usize;

    for (path, text) in source_texts {
        let lower = path.to_ascii_lowercase();
        let is_script_dir_json =
            lower.ends_with(".json") && (lower.starts_with("scripts/") || lower.contains("/scripts/"));
        let is_shader_src = lower.ends_with(".shader")
            || lower.ends_with(".hlsl")
            || lower.ends_with(".cginc")
            || lower.ends_with(".usf")
            || lower.ends_with(".ush")
            || lower.ends_with(".wgsl")
            || (is_script_dir_json && is_material_json_text(text));

        if is_shader_src {
            let lang = if lower.ends_with(".shader") {
                "shaderlab"
            } else if lower.ends_with(".usf") || lower.ends_with(".ush") || is_script_dir_json {
                "unreal_mat"
            } else {
                "hlsl"
            };
            let active_hub = if ai_budget_remaining > 0 { hub } else { None };
            if let Ok(unit) =
                transpile_shader_with_ai_or_fallback(active_hub, provider, path, lang, text)
            {
                if unit.ai_attempted {
                    summary.ai_requests_attempted += 1;
                    ai_budget_remaining = ai_budget_remaining.saturating_sub(1);
                    if unit.ai_fallback_used {
                        summary.ai_fallbacks += 1;
                    } else {
                        summary.ai_responses_adopted += 1;
                    }
                }
                summary.materials.push(unit);
            }
        } else if lower.ends_with(".cs")
            || lower.ends_with(".cpp")
            || lower.ends_with(".h")
            || lower.ends_with(".hpp")
            || lower.ends_with(".gd")
            || is_script_dir_json
        {
            let lang = if lower.ends_with(".cs") {
                "csharp"
            } else if lower.ends_with(".gd") {
                "gdscript"
            } else if lower.ends_with(".json") {
                "unreal_bp"
            } else {
                "unreal_cpp"
            };
            let active_hub = if ai_budget_remaining > 0 { hub } else { None };
            if let Ok(unit) =
                transpile_script_with_ai_or_fallback(active_hub, provider, path, lang, text)
            {
                if unit.ai_attempted {
                    summary.ai_requests_attempted += 1;
                    ai_budget_remaining = ai_budget_remaining.saturating_sub(1);
                    if unit.ai_fallback_used {
                        summary.ai_fallbacks += 1;
                    } else {
                        summary.ai_responses_adopted += 1;
                    }
                }
                summary.scripts.push(unit);
            }
        }
    }

    // Also synthesize transpiled units for any blueprints parsed from companion JSON if none were from files
    if summary.scripts.is_empty() {
        for (idx, bp) in report.blueprints.iter().enumerate() {
            let synthetic_json = serde_json::to_string(&bp.to_json()).unwrap_or_default();
            let active_hub = if ai_budget_remaining > 0 && idx == 0 {
                hub
            } else {
                None
            };
            if let Ok(unit) = transpile_script_with_ai_or_fallback(
                active_hub,
                provider,
                &bp.source_file,
                "unreal_bp",
                &synthetic_json,
            ) {
                if unit.ai_attempted {
                    summary.ai_requests_attempted += 1;
                    ai_budget_remaining = ai_budget_remaining.saturating_sub(1);
                    if unit.ai_fallback_used {
                        summary.ai_fallbacks += 1;
                    } else {
                        summary.ai_responses_adopted += 1;
                    }
                }
                summary.scripts.push(unit);
            }
        }
    }

    summary
}

/// Apply transpiled `MaterialGraphDef`s and `LogicGraph`/script outputs directly into the live
/// `UnifiedScene` and `LogicGraph` blueprint when `apply_to_scene == true`.
pub fn apply_transpiled_outputs_to_unified_scene(
    scene: &mut UnifiedScene,
    report: &ProjectMigrationReport,
    transpiled_materials: &[TranspiledMaterialUnit],
    transpiled_scripts: &[TranspiledScriptUnit],
    blueprint: &mut LogicGraph,
) -> Value {
    let mut materials_applied = 0usize;
    let mut applied_mat_ids: Vec<(String, MaterialId)> = Vec::new();

    for tm in transpiled_materials {
        let existing_id = scene
            .materials
            .values()
            .find(|m| m.name.eq_ignore_ascii_case(&tm.material_name))
            .map(|m| m.id);
        let mid = if let Some(id) = existing_id {
            let mut def = tm.material_graph_def.clone();
            def.id = id;
            scene.materials.insert(id, def);
            id
        } else {
            let id = scene.alloc_material(tm.material_name.clone());
            let mut def = tm.material_graph_def.clone();
            def.id = id;
            scene.materials.insert(id, def);
            id
        };
        applied_mat_ids.push((tm.material_name.to_ascii_lowercase(), mid));
        materials_applied += 1;
    }

    if let Some((_, first_mid)) = applied_mat_ids.first() {
        let mut any_bound = false;
        let entity_ids: Vec<EntityId> = scene.entities.keys().copied().collect();
        for eid in &entity_ids {
            if let Some(ent) = scene.entities.get_mut(eid) {
                if ent.mesh.is_none() {
                    continue;
                }
                let ent_lc = ent.name.to_ascii_lowercase();
                if let Some((_, matched_id)) = applied_mat_ids.iter().find(|(n, _)| *n == ent_lc) {
                    ent.material = Some(*matched_id);
                    any_bound = true;
                }
            }
        }
        if !any_bound {
            for eid in &entity_ids {
                if let Some(ent) = scene.entities.get_mut(eid) {
                    if ent.mesh.is_none() {
                        continue;
                    }
                    let is_default_fallback = ent.material.is_none_or(|mid| {
                        scene
                            .materials
                            .get(&mid)
                            .is_some_and(|m| m.preset == "metal_dark" && m.graph_nodes.is_empty())
                    });
                    if is_default_fallback {
                        ent.material = Some(*first_mid);
                        break;
                    }
                }
            }
        }
    }

    let mut scripts_applied = 0usize;
    let mut blueprint_nodes_applied = 0usize;
    if !transpiled_scripts.is_empty() {
        *blueprint = LogicGraph::new();

        let mut next_node_id = 1u32;
        let mut covered_classes: BTreeSet<String> = BTreeSet::new();
        let first_entity_u32 = scene
            .entities
            .values()
            .find(|e| e.mesh.is_some())
            .and_then(|e| u32::try_from(e.id.0).ok())
            .unwrap_or(1);

        if transpiled_scripts.len() == 1 {
            let ts = &transpiled_scripts[0];
            if let Ok(lg) = LogicGraph::from_script_source(&ts.logic_graph_script) {
                covered_classes.insert(ts.class_name.to_ascii_lowercase());
                scripts_applied = 1;
                blueprint_nodes_applied = lg.nodes.len();
                next_node_id = lg.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                *blueprint = lg;
            }
        }

        if scripts_applied == 0 {
            for ts in transpiled_scripts {
                covered_classes.insert(ts.class_name.to_ascii_lowercase());
                scripts_applied += 1;

                if let Ok(lg) = LogicGraph::from_script_source(&ts.logic_graph_script) {
                    let mut id_map: HashMap<u32, u32> = HashMap::new();
                    for node in lg.nodes {
                        let nid = next_node_id;
                        next_node_id += 1;
                        id_map.insert(node.id, nid);
                        blueprint.add_node(nid, node.kind);
                        blueprint_nodes_applied += 1;
                    }
                    for edge in lg.edges {
                        if let (Some(&from), Some(&to)) =
                            (id_map.get(&edge.from), id_map.get(&edge.to))
                        {
                            blueprint.add_edge(from, to, edge.branch_match);
                        }
                    }
                } else {
                    let mut prev_id: Option<u32> = None;
                    let mut prev_was_branch = false;
                    for node_val in &ts.aether_nodes {
                        let Some(kind) = json_value_to_logic_node(node_val, first_entity_u32)
                        else {
                            continue;
                        };
                        let is_trigger = matches!(
                            kind,
                            LogicNodeKind::OnTick
                                | LogicNodeKind::OnBeginPlay
                                | LogicNodeKind::OnInputAction(_)
                                | LogicNodeKind::OnOverlap(_)
                        );
                        let is_branch = matches!(kind, LogicNodeKind::Branch);
                        let id = next_node_id;
                        next_node_id += 1;
                        blueprint.add_node(id, kind);
                        blueprint_nodes_applied += 1;
                        if !is_trigger {
                            if let Some(pid) = prev_id {
                                blueprint.add_edge(
                                    pid,
                                    id,
                                    if prev_was_branch { Some(true) } else { None },
                                );
                            }
                        }
                        prev_id = Some(id);
                        prev_was_branch = is_branch;
                    }
                }
            }
        }

        // Preserve any additional blueprints from `report.blueprints` not covered by `transpiled_scripts`.
        for bp in &report.blueprints {
            if covered_classes.contains(&bp.class_name.to_ascii_lowercase()) {
                continue;
            }
            let mut prev_id: Option<u32> = None;
            let mut prev_was_branch = false;
            for node_val in &bp.aether_nodes {
                let Some(kind) = json_value_to_logic_node(node_val, first_entity_u32) else {
                    continue;
                };
                let is_trigger = matches!(
                    kind,
                    LogicNodeKind::OnTick
                        | LogicNodeKind::OnBeginPlay
                        | LogicNodeKind::OnInputAction(_)
                        | LogicNodeKind::OnOverlap(_)
                );
                let is_branch = matches!(kind, LogicNodeKind::Branch);
                let id = next_node_id;
                next_node_id += 1;
                blueprint.add_node(id, kind);
                blueprint_nodes_applied += 1;
                if !is_trigger {
                    if let Some(pid) = prev_id {
                        blueprint.add_edge(pid, id, if prev_was_branch { Some(true) } else { None });
                    }
                }
                prev_id = Some(id);
                prev_was_branch = is_branch;
            }
        }

        // Attach/update `UnifiedEntity.script` from transpiled scripts.
        let script_vars = |src: &str| -> BTreeMap<String, f32> {
            parse_script_source(src)
                .map(|m| m.vars.into_iter().collect())
                .unwrap_or_default()
        };
        let mut attached_entities = 0usize;
        for ts in transpiled_scripts {
            let vars = script_vars(&ts.aether_script);
            for ent in scene.entities.values_mut() {
                if ent.mesh.is_none() {
                    continue;
                }
                let matches_existing = ent.script.as_ref().is_some_and(|sc| {
                    sc.script_id.eq_ignore_ascii_case(&ts.class_name)
                        || sc
                            .source_path
                            .as_deref()
                            .is_some_and(|p| p == ts.source_path)
                });
                let matches_name = ent.name.eq_ignore_ascii_case(&ts.class_name);
                if matches_existing || matches_name {
                    ent.script = Some(ScriptComponentRef {
                        script_id: ts.class_name.clone(),
                        source_path: Some(ts.source_path.clone()),
                        asset_id: None,
                        enabled: true,
                        vars: vars.clone(),
                    });
                    attached_entities += 1;
                }
            }
        }
        if attached_entities == 0 {
            if let Some(first_ts) = transpiled_scripts.first() {
                let vars = script_vars(&first_ts.aether_script);
                if let Some(ent) = scene
                    .entities
                    .values_mut()
                    .find(|e| e.mesh.is_some() && e.script.is_none())
                {
                    ent.script = Some(ScriptComponentRef {
                        script_id: first_ts.class_name.clone(),
                        source_path: Some(first_ts.source_path.clone()),
                        asset_id: None,
                        enabled: true,
                        vars,
                    });
                }
            }
        }
    }

    json!({
        "transpiled_materials_applied": materials_applied,
        "transpiled_scripts_applied": scripts_applied,
        "transpiled_blueprint_nodes_applied": blueprint_nodes_applied,
    })
}

// ============================================================================
// Automated Side-by-Side Visual Parity Report
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageParityMetrics {
    pub mse: f64,
    pub rmse: f64,
    pub mae: f64,
    pub psnr_db: f64,
    pub ssim: f64,
    pub luma_correlation: f64,
    pub mean_luma_ref: f64,
    pub mean_luma_aether: f64,
    pub mean_luma_delta: f64,
    pub edge_delta: f64,
    pub color_histogram_delta: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VisualParityReport {
    pub status: String,
    pub reference_mode: String,
    pub engine: String,
    pub project_name: String,
    pub coordinate_conversion: String,
    pub width: u32,
    pub height: u32,
    pub psnr_db: f64,
    pub ssim: f64,
    pub luma_correlation: f64,
    pub mean_luma_ref: f64,
    pub mean_luma_aether: f64,
    pub mean_luma_delta: f64,
    pub mse: f64,
    pub rmse: f64,
    pub mae: f64,
    pub edge_delta: f64,
    pub color_histogram_delta: f64,
    pub entity_coverage: f64,
    pub material_coverage: f64,
    pub gpu_frame_ms: f64,
    pub cpu_frame_ms: f64,
    pub vram_bytes: u64,
    pub capture_quality_pass: bool,
    pub aether_beauty_png: String,
    pub reference_png: String,
    pub side_by_side_png: String,
    pub parity_report_json: String,
    pub parity_report_html: String,
}

impl VisualParityReport {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }
}

pub fn encode_png_rgba8(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|e| format!("PNG write_header: {e}"))?
            .write_image_data(rgba)
            .map_err(|e| format!("PNG write_image_data: {e}"))?;
    }
    Ok(out)
}

pub fn decode_png_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG read_info: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG next_frame: {e}"))?;
    let src = &buf[..info.buffer_size()];
    let w = info.width;
    let h = info.height;
    let pixel_count = (w as usize) * (h as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for c in src.as_chunks::<3>().0 {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in src {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for c in src.as_chunks::<2>().0 {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        other => return Err(format!("unsupported PNG color type {other:?}")),
    };
    Ok((w, h, rgba))
}

pub fn resample_rgba8_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() < (sw as usize) * (sh as usize) * 4 {
        return vec![0u8; (dw as usize) * (dh as usize) * 4];
    }
    if sw == dw && sh == dh {
        return src[..(dw as usize) * (dh as usize) * 4].to_vec();
    }
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 4];
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let out_idx = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                let p00 = src[i00 + c] as f32;
                let p10 = src[i10 + c] as f32;
                let p01 = src[i01 + c] as f32;
                let p11 = src[i11 + c] as f32;
                let top = p00 * (1.0 - fx) + p10 * fx;
                let bot = p01 * (1.0 - fx) + p11 * fx;
                dst[out_idx + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

#[inline]
fn rgb_luma(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * (r as f64) + 0.7152 * (g as f64) + 0.0722 * (b as f64)
}

pub fn compute_image_parity_metrics(
    ref_rgba: &[u8],
    aether_rgba: &[u8],
    width: u32,
    height: u32,
) -> ImageParityMetrics {
    let w = width as usize;
    let h = height as usize;
    let n = w * h;
    if n == 0 || ref_rgba.len() < n * 4 || aether_rgba.len() < n * 4 {
        return ImageParityMetrics {
            mse: 0.0,
            rmse: 0.0,
            mae: 0.0,
            psnr_db: 0.0,
            ssim: 0.0,
            luma_correlation: 0.0,
            mean_luma_ref: 0.0,
            mean_luma_aether: 0.0,
            mean_luma_delta: 0.0,
            edge_delta: 0.0,
            color_histogram_delta: 0.0,
        };
    }

    let mut sum_sq = 0.0f64;
    let mut sum_abs = 0.0f64;
    let mut luma_r = Vec::with_capacity(n);
    let mut luma_a = Vec::with_capacity(n);
    let mut mean_r = 0.0f64;
    let mut mean_a = 0.0f64;
    let mut hist_r = [0.0f64; 512];
    let mut hist_a = [0.0f64; 512];

    for i in 0..n {
        let base = i * 4;
        for c in 0..3 {
            let dr = ref_rgba[base + c] as f64 - aether_rgba[base + c] as f64;
            sum_sq += dr * dr;
            sum_abs += dr.abs();
        }
        let yr = rgb_luma(ref_rgba[base], ref_rgba[base + 1], ref_rgba[base + 2]);
        let ya = rgb_luma(aether_rgba[base], aether_rgba[base + 1], aether_rgba[base + 2]);
        luma_r.push(yr);
        luma_a.push(ya);
        mean_r += yr;
        mean_a += ya;

        let bin_r = (((ref_rgba[base] >> 5) as usize) << 6)
            | (((ref_rgba[base + 1] >> 5) as usize) << 3)
            | ((ref_rgba[base + 2] >> 5) as usize);
        let bin_a = (((aether_rgba[base] >> 5) as usize) << 6)
            | (((aether_rgba[base + 1] >> 5) as usize) << 3)
            | ((aether_rgba[base + 2] >> 5) as usize);
        hist_r[bin_r] += 1.0;
        hist_a[bin_a] += 1.0;
    }

    let nf = n as f64;
    mean_r /= nf;
    mean_a /= nf;
    let mse = sum_sq / (nf * 3.0);
    let rmse = mse.sqrt();
    let mae = sum_abs / (nf * 3.0);
    let psnr_db = if mse <= 1e-12 {
        99.0
    } else {
        (10.0 * (255.0_f64 * 255.0 / mse).log10()).min(99.0)
    };

    // Pearson luma correlation
    let mut cov_all = 0.0f64;
    let mut var_r_all = 0.0f64;
    let mut var_a_all = 0.0f64;
    for i in 0..n {
        let dr = luma_r[i] - mean_r;
        let da = luma_a[i] - mean_a;
        cov_all += dr * da;
        var_r_all += dr * dr;
        var_a_all += da * da;
    }
    let luma_correlation = if var_r_all < 1e-9 && var_a_all < 1e-9 {
        if (mean_r - mean_a).abs() < 1e-6 { 1.0 } else { 0.0 }
    } else if var_r_all < 1e-9 || var_a_all < 1e-9 {
        0.0
    } else {
        (cov_all / (var_r_all * var_a_all).sqrt()).clamp(-1.0, 1.0)
    };

    // Windowed 8x8 luminance SSIM
    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    let mut ssim_sum = 0.0f64;
    let mut ssim_blocks = 0usize;
    let step_y = 8usize;
    let step_x = 8usize;
    for by in (0..h).step_by(step_y) {
        let y_end = (by + step_y).min(h);
        for bx in (0..w).step_by(step_x) {
            let x_end = (bx + step_x).min(w);
            let mut m_r = 0.0;
            let mut m_a = 0.0;
            let mut cnt = 0usize;
            for y in by..y_end {
                let row = y * w;
                for x in bx..x_end {
                    m_r += luma_r[row + x];
                    m_a += luma_a[row + x];
                    cnt += 1;
                }
            }
            if cnt == 0 {
                continue;
            }
            let cf = cnt as f64;
            m_r /= cf;
            m_a /= cf;
            let mut vr = 0.0;
            let mut va = 0.0;
            let mut cov = 0.0;
            for y in by..y_end {
                let row = y * w;
                for x in bx..x_end {
                    let dr = luma_r[row + x] - m_r;
                    let da = luma_a[row + x] - m_a;
                    vr += dr * dr;
                    va += da * da;
                    cov += dr * da;
                }
            }
            vr /= cf;
            va /= cf;
            cov /= cf;
            let num = (2.0 * m_r * m_a + C1) * (2.0 * cov + C2);
            let den = (m_r * m_r + m_a * m_a + C1) * (vr + va + C2);
            let block_ssim = if den > 1e-12 { (num / den).clamp(0.0, 1.0) } else { 1.0 };
            ssim_sum += block_ssim;
            ssim_blocks += 1;
        }
    }
    let ssim = if ssim_blocks > 0 {
        (ssim_sum / ssim_blocks as f64).clamp(0.0, 1.0)
    } else {
        1.0
    };

    // Edge gradient delta
    let mut edge_sum = 0.0f64;
    let mut edge_cnt = 0usize;
    if w > 1 && h > 1 {
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                let idx = y * w + x;
                let gr = (luma_r[idx + 1] - luma_r[idx]).abs() + (luma_r[idx + w] - luma_r[idx]).abs();
                let ga = (luma_a[idx + 1] - luma_a[idx]).abs() + (luma_a[idx + w] - luma_a[idx]).abs();
                edge_sum += (gr - ga).abs() / 510.0;
                edge_cnt += 1;
            }
        }
    }
    let edge_delta = if edge_cnt > 0 {
        edge_sum / edge_cnt as f64
    } else {
        0.0
    };

    // 512-bin RGB histogram L1 distance
    let mut hist_l1 = 0.0f64;
    for i in 0..512 {
        hist_l1 += ((hist_r[i] / nf) - (hist_a[i] / nf)).abs();
    }
    let color_histogram_delta = (0.5 * hist_l1).clamp(0.0, 1.0);

    ImageParityMetrics {
        mse,
        rmse,
        mae,
        psnr_db,
        ssim,
        luma_correlation,
        mean_luma_ref: mean_r,
        mean_luma_aether: mean_a,
        mean_luma_delta: (mean_r - mean_a).abs() / 255.0,
        edge_delta,
        color_histogram_delta,
    }
}

/// Build a canonical `UnifiedScene` from a `ProjectMigrationReport` and transpiled materials.
pub fn build_unified_scene_from_migration_report(
    report: &ProjectMigrationReport,
    transpiled_materials: &[TranspiledMaterialUnit],
) -> UnifiedScene {
    let mut scene = UnifiedScene::new(if report.project_name.is_empty() {
        "PortedScene"
    } else {
        &report.project_name
    });
    let mut mat_ids: HashMap<String, MaterialId> = HashMap::new();

    for tm in transpiled_materials {
        let mut def = tm.material_graph_def.clone();
        let mid = scene.alloc_material(def.name.clone());
        def.id = mid;
        let name_lc = def.name.to_ascii_lowercase();
        scene.materials.insert(mid, def);
        mat_ids.insert(name_lc, mid);
    }

    for pm in &report.materials {
        let name_lc = pm.name.to_ascii_lowercase();
        if mat_ids.contains_key(&name_lc) {
            continue;
        }
        let mid = scene.alloc_material(pm.name.clone());
        let mut tex_map = BTreeMap::new();
        for (k, v) in &pm.textures {
            tex_map.insert(k.clone(), v.clone());
        }
        let def = MaterialGraphDef {
            id: mid,
            name: pm.name.clone(),
            preset: map_pbr_to_aether_material(pm).to_string(),
            shader_model: MaterialShaderModel::StandardPbr,
            base_color: [pm.albedo[0], pm.albedo[1], pm.albedo[2], 1.0],
            metallic: pm.metallic,
            roughness: pm.roughness,
            emissive: pm.emission,
            alpha_cutoff: pm.alpha_cutoff,
            double_sided: pm.double_sided,
            textures: tex_map,
            ..Default::default()
        };
        scene.materials.insert(mid, def);
        mat_ids.insert(name_lc, mid);
    }

    for (idx, ent) in report.entities.iter().enumerate() {
        let eid = EntityId((idx + 1) as u64);
        let mut ue = UnifiedEntity::new(eid, ent.name.clone());
        ue.transform = UnifiedTransform {
            translation: ent.position,
            rotation: Quat::from_rotation_y(ent.yaw).to_array(),
            scale: [ent.scale, ent.scale, ent.scale],
        };
        ue.mesh = Some(MeshRef {
            asset_path: ent
                .mesh_hint
                .clone()
                .unwrap_or_else(|| format!("primitive:{}", ent.kind)),
            ..Default::default()
        });
        if let Some(&mid) = mat_ids.get(&ent.name.to_ascii_lowercase()) {
            ue.material = Some(mid);
        } else {
            let mid = scene.alloc_material(ent.material.to_string());
            if let Some(m) = scene.materials.get_mut(&mid) {
                m.preset = ent.material.to_string();
            }
            ue.material = Some(mid);
        }
        if let Some(sc) = ent.scripts.first() {
            ue.script = Some(ScriptComponentRef {
                script_id: sc.clone(),
                source_path: None,
                asset_id: None,
                enabled: true,
                vars: BTreeMap::new(),
            });
        }
        scene.insert_entity(ue);
    }

    for (idx, l) in report.lights.iter().enumerate() {
        let eid = EntityId((report.entities.len() + idx + 1) as u64);
        let mut ue = UnifiedEntity::new(eid, l.name.clone());
        ue.transform = UnifiedTransform {
            translation: l.position,
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        };
        ue.light = Some(LightDef {
            kind: match l.kind {
                "directional" => LightKind::Directional,
                "spot" => LightKind::Spot,
                _ => LightKind::Point,
            },
            color: l.color,
            intensity: l.intensity,
            radius: l.radius,
            cast_shadows: l.cast_shadows,
            ..Default::default()
        });
        scene.insert_entity(ue);
    }

    if let Some(cam) = report.camera {
        let eid = EntityId((report.entities.len() + report.lights.len() + 1) as u64);
        let mut ue = UnifiedEntity::new(eid, "MainCamera");
        let fwd = (Vec3::from_array(cam.target) - Vec3::from_array(cam.eye))
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z);
        ue.transform = UnifiedTransform {
            translation: cam.eye,
            rotation: Quat::from_rotation_arc(Vec3::NEG_Z, fwd).to_array(),
            scale: [1.0, 1.0, 1.0],
        };
        ue.camera = Some(CameraDef {
            fov_deg: cam.fovy_deg,
            znear: cam.znear,
            zfar: cam.zfar,
            is_primary: true,
            ..Default::default()
        });
        scene.active_camera = Some(eid);
        scene.insert_entity(ue);
    }

    scene.propagate_transforms();
    scene
}

/// Sync a `UnifiedScene` + `ProjectMigrationReport` into `Renderer` via `UnifiedBridge`.
pub fn sync_ported_scene_to_renderer(
    renderer: &mut Renderer,
    scene: &UnifiedScene,
    report: &ProjectMigrationReport,
) -> Result<(), String> {
    let mut bridge = UnifiedBridge::new(BTreeMap::new());
    bridge.scene = scene.clone();
    let point_lights: Vec<PointLight> = report
        .lights
        .iter()
        .filter(|l| l.kind != "directional")
        .map(|l| PointLight::point(l.position, l.color, l.intensity, l.radius, l.cast_shadows))
        .collect();
    bridge
        .sync_to_renderer(
            renderer,
            Some(report.suggested_camera()),
            Light::default(),
            &point_lights,
            &[],
            &aether_core::WeatherSystem::default(),
        )
        .map(|_| ())
        .map_err(|e| format!("sync_ported_scene_to_renderer: {e}"))
}

fn find_reference_png_in_source_root(source_root: &str) -> Option<std::path::PathBuf> {
    let root = Path::new(source_root);
    if !root.is_dir() {
        return None;
    }
    for rel in [
        "reference/reference.png",
        "parity/reference.png",
        "reference.png",
    ] {
        let p = root.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Render the ported scene via `Renderer::try_capture_diagnostic(DiagnosticMode::Beauty, cam)`,
/// compare against an external reference PNG (or deterministic self-baseline if absent),
/// encode `side_by_side.png` (`[Reference | Aether Beauty | 4x Amplified Diff]`), and write
/// `parity_report.json`, `report.json`, `parity_report.html`, and `report.html`.
pub fn generate_visual_parity_report(
    renderer: &mut Renderer,
    scene: &UnifiedScene,
    ported_report: &ProjectMigrationReport,
    out_dir: &Path,
    reference_png: Option<&Path>,
    camera_override: Option<RenderCameraDef>,
) -> Result<VisualParityReport, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("create parity dir {}: {e}", out_dir.display()))?;

    let cam = camera_override.unwrap_or_else(|| RenderCameraDef::from(ported_report.suggested_camera()));
    let beauty = renderer
        .try_capture_diagnostic(DiagnosticMode::Beauty, cam)
        .map_err(|e| format!("capture_diagnostic(Beauty): {e}"))?;
    let w = beauty.width.max(1);
    let h = beauty.height.max(1);
    let aether_rgba = if beauty.pixels.len() >= (w as usize) * (h as usize) * 4 {
        beauty.pixels[..(w as usize) * (h as usize) * 4].to_vec()
    } else {
        vec![0u8; (w as usize) * (h as usize) * 4]
    };

    let quality = measure_capture_quality(&aether_rgba, w, h);

    // Optional reference PNG resolution
    let discovered_ref = reference_png
        .map(Path::to_path_buf)
        .filter(|p| p.is_file())
        .or_else(|| find_reference_png_in_source_root(&ported_report.source_root));

    let (ref_rgba, reference_mode) = if let Some(ref_path) = discovered_ref {
        let bytes = fs::read(&ref_path).map_err(|e| format!("read reference PNG {}: {e}", ref_path.display()))?;
        let (rw, rh, raw) = decode_png_rgba8(&bytes)?;
        let resized = resample_rgba8_bilinear(&raw, rw, rh, w, h);
        (resized, "external_reference".to_string())
    } else {
        (aether_rgba.clone(), "self_baseline".to_string())
    };

    let metrics = compute_image_parity_metrics(&ref_rgba, &aether_rgba, w, h);

    // Build 3-panel side_by_side.png: [Reference | Aether Beauty | 4x Amplified Abs Diff]
    let panel_w = w as usize;
    let total_w = panel_w * 3;
    let mut sbs = vec![0u8; total_w * (h as usize) * 4];
    for y in 0..h as usize {
        for x in 0..panel_w {
            let src_i = (y * panel_w + x) * 4;
            let dst_ref = (y * total_w + x) * 4;
            let dst_aeth = (y * total_w + panel_w + x) * 4;
            let dst_diff = (y * total_w + panel_w * 2 + x) * 4;

            sbs[dst_ref..dst_ref + 4].copy_from_slice(&ref_rgba[src_i..src_i + 4]);
            sbs[dst_aeth..dst_aeth + 4].copy_from_slice(&aether_rgba[src_i..src_i + 4]);
            for c in 0..3 {
                let d = (ref_rgba[src_i + c] as i32 - aether_rgba[src_i + c] as i32).abs() * 4;
                sbs[dst_diff + c] = d.min(255) as u8;
            }
            sbs[dst_diff + 3] = 255;
        }
    }

    let beauty_bytes = encode_png_rgba8(&aether_rgba, w, h)?;
    let ref_bytes = encode_png_rgba8(&ref_rgba, w, h)?;
    let sbs_bytes = encode_png_rgba8(&sbs, w * 3, h)?;

    let beauty_path = out_dir.join("aether_beauty.png");
    let ref_out_path = out_dir.join("reference.png");
    let sbs_path = out_dir.join("side_by_side.png");
    fs::write(&beauty_path, &beauty_bytes).map_err(|e| e.to_string())?;
    fs::write(&ref_out_path, &ref_bytes).map_err(|e| e.to_string())?;
    fs::write(&sbs_path, &sbs_bytes).map_err(|e| e.to_string())?;

    let expected_entities = ported_report.entities.len();
    let entity_coverage = if expected_entities == 0 {
        1.0
    } else {
        (scene.entities.len().min(expected_entities) as f64) / (expected_entities as f64)
    };
    let expected_mats = ported_report.materials.len();
    let material_coverage = if expected_mats == 0 {
        1.0
    } else {
        (scene.materials.len().min(expected_mats) as f64) / (expected_mats as f64)
    };

    let status = if metrics.ssim >= 0.85 && metrics.psnr_db >= 20.0 {
        "pass"
    } else if metrics.ssim >= 0.65 {
        "warn"
    } else {
        "fail"
    }
    .to_string();

    let json_path = out_dir.join("parity_report.json");
    let alt_json_path = out_dir.join("report.json");
    let html_path = out_dir.join("parity_report.html");
    let alt_html_path = out_dir.join("report.html");

    let coord_note = match ported_report.engine.as_str() {
        "unity" => "Unity LH Y-up meters -> Aether RH Y-up meters",
        "unreal" => "Unreal LH Z-up cm -> Aether RH Y-up meters",
        "godot" => "Godot RH Y-up meters -> Aether RH Y-up meters",
        _ => "Aether RH Y-up meters",
    }
    .to_string();

    let report = VisualParityReport {
        status,
        reference_mode,
        engine: ported_report.engine.clone(),
        project_name: ported_report.project_name.clone(),
        coordinate_conversion: coord_note,
        width: w,
        height: h,
        psnr_db: metrics.psnr_db,
        ssim: metrics.ssim,
        luma_correlation: metrics.luma_correlation,
        mean_luma_ref: metrics.mean_luma_ref,
        mean_luma_aether: metrics.mean_luma_aether,
        mean_luma_delta: metrics.mean_luma_delta,
        mse: metrics.mse,
        rmse: metrics.rmse,
        mae: metrics.mae,
        edge_delta: metrics.edge_delta,
        color_histogram_delta: metrics.color_histogram_delta,
        entity_coverage,
        material_coverage,
        gpu_frame_ms: beauty.gpu_frame_ms,
        cpu_frame_ms: beauty.cpu_frame_ms,
        vram_bytes: beauty.vram_bytes,
        capture_quality_pass: quality.gates_pass,
        aether_beauty_png: beauty_path.display().to_string(),
        reference_png: ref_out_path.display().to_string(),
        side_by_side_png: sbs_path.display().to_string(),
        parity_report_json: json_path.display().to_string(),
        parity_report_html: html_path.display().to_string(),
    };

    let json_txt = serde_json::to_string_pretty(&report.to_json())
        .map_err(|e| format!("serialize parity_report.json: {e}"))?;
    fs::write(&json_path, &json_txt).map_err(|e| e.to_string())?;
    fs::write(&alt_json_path, &json_txt).map_err(|e| e.to_string())?;

    let sbs_b64 = base64_encode(&sbs_bytes);
    let html_txt = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>AetherEngine Visual Parity Report — {proj}</title>
<style>
  body {{ font-family: system-ui, -apple-system, sans-serif; background: #0f1218; color: #e6ebf2; margin: 24px; }}
  h1, h2 {{ margin: 0 0 12px 0; }}
  .badge {{ display: inline-block; padding: 4px 10px; border-radius: 6px; font-weight: 700; text-transform: uppercase; background: #1e3a2f; color: #56f09f; }}
  .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; margin: 16px 0; }}
  .card {{ background: #181d27; border: 1px solid #2a3242; border-radius: 8px; padding: 12px; }}
  .label {{ font-size: 12px; color: #94a3b8; }}
  .val {{ font-size: 20px; font-weight: 600; margin-top: 4px; }}
  img {{ max-width: 100%; border: 1px solid #2a3242; border-radius: 8px; }}
</style>
</head>
<body>
  <h1>AetherEngine Visual Parity Report <span class="badge">{status}</span></h1>
  <p>Project: <strong>{proj}</strong> ({engine}) &middot; Mode: <code>{ref_mode}</code> &middot; {coord}</p>
  <div class="grid">
    <div class="card"><div class="label">SSIM</div><div class="val">{ssim:.4}</div></div>
    <div class="card"><div class="label">PSNR (dB)</div><div class="val">{psnr:.2}</div></div>
    <div class="card"><div class="label">Luma Corr</div><div class="val">{corr:.4}</div></div>
    <div class="card"><div class="label">Entity Coverage</div><div class="val">{ecov:.1}%</div></div>
    <div class="card"><div class="label">Material Coverage</div><div class="val">{mcov:.1}%</div></div>
    <div class="card"><div class="label">GPU / CPU ms</div><div class="val">{gpu:.2} / {cpu:.2}</div></div>
  </div>
  <h2>Side-by-Side Comparison (Reference | Aether Beauty | 4x Amplified Diff)</h2>
  <img alt="Side-by-side visual parity" src="data:image/png;base64,{sbs_b64}" />
</body>
</html>
"#,
        proj = report.project_name,
        status = report.status,
        engine = report.engine,
        ref_mode = report.reference_mode,
        coord = report.coordinate_conversion,
        ssim = report.ssim,
        psnr = report.psnr_db,
        corr = report.luma_correlation,
        ecov = report.entity_coverage * 100.0,
        mcov = report.material_coverage * 100.0,
        gpu = report.gpu_frame_ms,
        cpu = report.cpu_frame_ms,
    );
    fs::write(&html_path, &html_txt).map_err(|e| e.to_string())?;
    fs::write(&alt_html_path, &html_txt).map_err(|e| e.to_string())?;

    Ok(report)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_project_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "aether_project_porter_{label}_{}_{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp project dir");
        dir
    }

    fn write_rel(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&p, content).expect("write test fixture file");
    }

    #[test]
    fn ports_full_unity_project_directory_with_meta_guids_pbr_anim_and_shooter_cs() {
        let root = make_temp_project_dir("unity_full");

        // ProjectSettings & ignored Library folder
        write_rel(&root, "ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.12f1\n");
        write_rel(&root, "Library/Ignored.unity", "%YAML 1.1\n--- !u!1 &999\nGameObject:\n  m_Name: IgnoredObj\n");

        // .meta GUID index for script, mesh, texture, and material
        write_rel(&root, "Assets/Scripts/PlayerShooter.cs.meta", "fileFormatVersion: 2\nguid: 1111aaaa2222bbbb\n");
        write_rel(&root, "Assets/Models/RifleDrone.glb.meta", "fileFormatVersion: 2\nguid: 3333cccc4444dddd\n");
        write_rel(&root, "Assets/Textures/Armor_Albedo.png.meta", "fileFormatVersion: 2\nguid: 5555eeee6666ffff\n");
        write_rel(&root, "Assets/Materials/Armor_URP.mat.meta", "fileFormatVersion: 2\nguid: 7777aaaa8888bbbb\n");

        // Discoverable assets
        write_rel(&root, "Assets/Models/RifleDrone.glb", "glTF-placeholder");
        write_rel(&root, "Assets/Textures/Armor_Albedo.png", "png-placeholder");
        write_rel(&root, "Assets/Lighting/Studio.hdr", "hdr-placeholder");

        // Unity .unity scene referencing GUIDs
        write_rel(
            &root,
            "Assets/Scenes/MainArena.unity",
            r#"%YAML 1.1
--- !u!1 &100
GameObject:
  m_Name: PlayerHero
--- !u!4 &200
Transform:
  m_GameObject: {fileID: 100}
  m_LocalPosition: {x: 2.0, y: 1.0, z: 5.0}
  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}
  m_LocalScale: {x: 1, y: 1, z: 1}
  m_Father: {fileID: 0}
--- !u!33 &210
MeshFilter:
  m_GameObject: {fileID: 100}
  m_Mesh: {fileID: 10202, guid: 3333cccc4444dddd, type: 3}
--- !u!114 &220
MonoBehaviour:
  m_GameObject: {fileID: 100}
  m_Script: {fileID: 11500000, guid: 1111aaaa2222bbbb, type: 3}
--- !u!1 &300
GameObject:
  m_Name: ArenaTorch
--- !u!4 &310
Transform:
  m_GameObject: {fileID: 300}
  m_LocalPosition: {x: 0.0, y: 4.0, z: 2.0}
  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}
  m_LocalScale: {x: 1, y: 1, z: 1}
  m_Father: {fileID: 0}
--- !u!108 &320
Light:
  m_GameObject: {fileID: 300}
  m_Type: 2
  m_Color: {r: 1, g: 0.85, b: 0.6, a: 1}
  m_Intensity: 2.0
  m_Range: 14.0
"#,
        );

        // Unity URP .mat PBR Material
        write_rel(
            &root,
            "Assets/Materials/Armor_URP.mat",
            r#"%YAML 1.1
--- !u!21 &2100000
Material:
  m_Name: Armor_URP
  m_SavedProperties:
    m_TexEnvs:
    - _BaseMap:
        m_Texture: {fileID: 2800000, guid: 5555eeee6666ffff, type: 3}
    m_Floats:
    - _Metallic: 0.85
    - _Smoothness: 0.75
    - _Cutoff: 0.4
    - _Cull: 0
    m_Colors:
    - _BaseColor: {r: 0.2, g: 0.6, b: 0.9, a: 1}
    - _EmissionColor: {r: 0.1, g: 0.4, b: 0.5, a: 1}
"#,
        );

        // Unity .anim YAML AnimationClip
        write_rel(
            &root,
            "Assets/Animations/HeroRun.anim",
            r#"%YAML 1.1
--- !u!74 &7400000
AnimationClip:
  m_Name: HeroRun
  m_PositionCurves:
  - curve:
      serializedVersion: 2
      m_Curve:
      - serializedVersion: 3
        time: 0
        value: {x: 0, y: 0.9, z: 0}
      - serializedVersion: 3
        time: 0.5
        value: {x: 0, y: 1.05, z: 1.2}
    path: Hips/Spine
  m_EulerCurves:
  - curve:
      serializedVersion: 2
      m_Curve:
      - serializedVersion: 3
        time: 0.25
        value: {x: 5, y: 15, z: 0}
    path: Hips/Spine/Chest
  m_AnimationClipSettings:
    m_StopTime: 0.8
"#,
        );

        // Unity C# Shooter Script
        write_rel(
            &root,
            "Assets/Scripts/PlayerShooter.cs",
            r#"using UnityEngine;
public class PlayerShooter : MonoBehaviour {
    public CharacterController controller;
    public AudioSource audioSource;
    public float health = 100f;
    void Start() {}
    void Update() {
        float h = Input.GetAxis("Horizontal");
        if (Input.GetButtonDown("Fire1")) {
            Physics.Raycast(transform.position, transform.forward, out var hit);
            audioSource.PlayOneShot(null);
        }
    }
}
"#,
        );

        let report = port_project_directory(&root, None).expect("port Unity project");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(report.engine, "unity");
        assert!(report.ready_to_run);
        assert_eq!(report.scenes_parsed, vec!["Assets/Scenes/MainArena.unity"]);
        assert_eq!(report.entities.len(), 1);
        assert_eq!(report.entities[0].name, "PlayerHero");
        // Unity LH z=+5 -> Aether RH z=-5
        assert!((report.entities[0].position[2] + 5.0).abs() < 1e-4);
        assert_eq!(
            report.entities[0].mesh_hint.as_deref(),
            Some("Assets/Models/RifleDrone.glb")
        );
        assert!(report.entities[0]
            .scripts
            .contains(&"Assets/Scripts/PlayerShooter.cs".to_string()));
        assert_eq!(report.lights.len(), 1);

        // Material verification (smoothness 0.75 -> roughness 0.25, _Cull 0 -> double_sided)
        assert_eq!(report.materials.len(), 1);
        let mat = &report.materials[0];
        assert_eq!(mat.name, "Armor_URP");
        assert_eq!(mat.guid.as_deref(), Some("7777aaaa8888bbbb"));
        assert!((mat.metallic - 0.85).abs() < 1e-4);
        assert!((mat.roughness - 0.25).abs() < 1e-4);
        assert!(mat.double_sided);
        assert_eq!(
            mat.textures.get("_BaseMap").map(String::as_str),
            Some("Assets/Textures/Armor_Albedo.png")
        );

        // Animation verification
        assert_eq!(report.animations.len(), 1);
        assert_eq!(report.animations[0].name, "HeroRun");
        assert!((report.animations[0].duration_s - 0.8).abs() < 1e-4);
        assert_eq!(report.animations[0].keyframes.len(), 3);
        assert_eq!(report.animations[0].keyframes[0].bone_path, "Hips/Spine");
        assert_eq!(report.animations[0].keyframes[2].property, "euler");

        // Blueprint synthesis verification
        assert_eq!(report.blueprints.len(), 1);
        let bp = &report.blueprints[0];
        assert_eq!(bp.class_name, "PlayerShooter");
        assert_eq!(bp.physics_hint.as_deref(), Some("character_controller"));
        assert_eq!(bp.anim_preset_hint.as_deref(), Some("biped_shooter"));
        assert!(!bp.aether_nodes.is_empty());

        // Discovered assets & JSON output
        assert_eq!(report.discovered_meshes, vec!["Assets/Models/RifleDrone.glb"]);
        assert_eq!(report.discovered_hdrs, vec!["Assets/Lighting/Studio.hdr"]);
        assert_eq!(report.discovered_textures, vec!["Assets/Textures/Armor_Albedo.png"]);
        let json_val = report.to_json();
        assert_eq!(json_val["engine"], "unity");
        assert_eq!(json_val["recommended_anim_preset"], "biped_shooter");
    }

    #[test]
    fn ports_full_unreal_project_directory_with_t3d_cpp_json_and_graceful_uasset() {
        let root = make_temp_project_dir("unreal_full");

        write_rel(
            &root,
            "NeonCitadel.uproject",
            r#"{
  "FileVersion": 3,
  "EngineAssociation": "5.4",
  "Modules": [{ "Name": "NeonCitadel", "Type": "Runtime" }],
  "Plugins": [{ "Name": "Niagara", "Enabled": true }, { "Name": "EnhancedInput", "Enabled": true }]
}"#,
        );
        write_rel(
            &root,
            "Config/DefaultEngine.ini",
            r#"[/Script/Engine.RendererSettings]
r.RayTracing=True
r.DynamicGlobalIlluminationMethod=1
r.DefaultFeature.AutoExposure=True
"#,
        );
        write_rel(
            &root,
            "Levels/CitadelMain.t3d",
            r#"Begin Actor Class=/Script/Engine.StaticMeshActor Name=CitadelTower_1
ActorLabel="CitadelTower"
StaticMesh=StaticMesh'/Game/Meshes/SM_Tower.SM_Tower'
Begin Object Name="StaticMeshComponent0"
RelativeLocation=(X=400.0,Y=200.0,Z=150.0)
RelativeRotation=(Pitch=0.0,Yaw=90.0,Roll=0.0)
RelativeScale3D=(X=1.5,Y=1.5,Z=1.5)
End Object
End Actor
Begin Actor Class=/Script/Engine.PointLight Name=TorchLight_1
ActorLabel="CitadelTorch"
RelativeLocation=(X=100.0,Y=-300.0,Z=250.0)
Intensity=4000.0
AttenuationRadius=1200.0
LightColor=(B=100,G=200,R=255,A=255)
End Actor
Begin Actor Class=/Script/Engine.PostProcessVolume Name=PPV_Main
End Actor
"#,
        );
        write_rel(
            &root,
            "Source/NeonCitadel/HeroCharacter.cpp",
            r#"#include "HeroCharacter.h"
void AHeroCharacter::BeginPlay() { Super::BeginPlay(); }
void AHeroCharacter::Tick(float DeltaTime) {
    GetCharacterMovement()->MaxWalkSpeed = 600.f;
    FHitResult Hit;
    GetWorld()->LineTraceSingleByChannel(Hit, Start, End, ECC_Visibility);
    UGameplayStatics::PlaySoundAtLocation(this, FireSfx, Start);
    UGameplayStatics::ApplyDamage(Hit.GetActor(), 25.f, nullptr, this, nullptr);
}
"#,
        );
        write_rel(
            &root,
            "Exports/BP_CompanionExport.json",
            r#"{
  "engine": "unreal",
  "blueprints": [
    {
      "class_name": "BP_Turret",
      "parent_class": "AActor",
      "events": ["BeginPlay", "Tick", "FireWeapon", "ApplyDamage"]
    }
  ],
  "materials": [
    {
      "name": "M_CitadelGold",
      "albedo": [0.9, 0.72, 0.25],
      "metallic": 0.92,
      "roughness": 0.2
    }
  ]
}"#,
        );
        // Binary .uasset must NOT abort migration!
        write_rel(&root, "Content/Maps/Citadel.umap", "binary-umap-placeholder");
        write_rel(&root, "Content/Meshes/SM_Tower.uasset", "binary-uasset-placeholder");
        write_rel(&root, "Exports/meshes/SM_Tower.glb", "glb-placeholder");

        let report = port_project_directory(&root, None).expect("port Unreal project");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(report.engine, "unreal");
        assert_eq!(report.project_name, "NeonCitadel");
        assert!(report.ready_to_run);
        assert_eq!(report.entities.len(), 1);
        // Unreal cm (X=400, Y=200, Z=150) -> Aether m (x=Y*0.01=2.0, y=Z*0.01=1.5, z=-X*0.01=-4.0)
        assert!((report.entities[0].position[0] - 2.0).abs() < 1e-4);
        assert!((report.entities[0].position[1] - 1.5).abs() < 1e-4);
        assert!((report.entities[0].position[2] + 4.0).abs() < 1e-4);
        assert_eq!(report.lights.len(), 1);
        assert!((report.lights[0].radius - 12.0).abs() < 1e-4);

        // C++ + JSON Blueprint exports
        assert_eq!(report.blueprints.len(), 2);
        assert!(report
            .blueprints
            .iter()
            .any(|b| b.class_name == "AHeroCharacter"
                && b.anim_preset_hint.as_deref() == Some("biped_shooter")));
        assert!(report.blueprints.iter().any(|b| b.class_name == "BP_Turret"));
        assert_eq!(report.materials.len(), 1);

        // Binary packages gracefully detected with helpful warning
        assert_eq!(report.binary_packages_detected.len(), 2);
        assert!(report
            .warnings
            .iter()
            .any(|w| w.contains("aether_export_unreal.py")));
        assert!(report
            .auto_upgrades
            .iter()
            .any(|u| u.contains("Lumen GI")));
    }

    #[test]
    fn ports_uploaded_bundle_and_applies_to_session_state() {
        let mut files = HashMap::new();
        files.insert(
            "aether_export.json".to_string(),
            r#"{
  "engine": "unreal",
  "coordinate_space": "unreal_cm",
  "project_name": "SkyDrop",
  "actors": [
    {
      "name": "HeroDrone",
      "source_type": "ACharacter",
      "location": [0.0, 200.0, 100.0],
      "scale": [1.0, 1.0, 1.0],
      "scripts": ["spin"]
    },
    {
      "name": "GoldOrb",
      "source_type": "StaticMeshActor",
      "location": [300.0, -100.0, 200.0],
      "scale": 1.2
    }
  ],
  "lights": [
    {
      "name": "KeyLight",
      "kind": "point",
      "location": [0.0, 0.0, 400.0],
      "intensity": 5000.0,
      "attenuation_radius": 1000.0
    }
  ],
  "materials": [
    {
      "name": "GoldOrb",
      "albedo": [0.95, 0.78, 0.25],
      "metallic": 0.9,
      "roughness": 0.2,
      "emission": [0.6, 0.45, 0.1]
    }
  ],
  "animations": [
    {
      "name": "IdleHover",
      "duration_s": 1.5,
      "keyframes": [
        { "time": 0.0, "bone_path": "Root", "property": "position", "value": [0.0, 1.0, 0.0] },
        { "time": 1.5, "bone_path": "Root", "property": "position", "value": [0.0, 1.4, 0.0] }
      ]
    }
  ],
  "blueprints": [
    {
      "class_name": "BP_HeroShooter",
      "detected_patterns": ["ACharacter", "Weapon", "Fire"],
      "anim_preset_hint": "biped_shooter",
      "aether_nodes": [
        { "kind": "OnBeginPlay" },
        { "kind": "SetVar", "name": "ammo", "value": 30.0 },
        { "kind": "OnTick" },
        { "kind": "GetVar", "name": "ammo" },
        { "kind": "Compare", "op": "gt", "rhs": 0.0 },
        { "kind": "Branch" },
        { "kind": "PlaySound", "preset": "thump" },
        { "kind": "EmitEvent", "event": "Hero.Ready" }
      ]
    }
  ]
}"#
            .to_string(),
        );

        let report = port_uploaded_bundle(&files, None).expect("port uploaded bundle");
        assert_eq!(report.engine, "unreal");
        assert_eq!(report.project_name, "SkyDrop");
        assert_eq!(report.entities.len(), 2);
        assert_eq!(report.lights.len(), 1);
        assert_eq!(report.materials.len(), 1);
        assert_eq!(report.animations.len(), 1);
        assert_eq!(report.blueprints.len(), 1);
        assert!(report.ready_to_run);

        let mut runtime = ToolRuntime::new();
        let mut graph = LogicGraph::new();
        let summary = apply_report_to_session_state(&report, &mut runtime, &mut graph);

        assert_eq!(summary["ok"], true);
        assert_eq!(summary["entities_spawned"], 2);
        assert_eq!(summary["lights_ported"], 1);
        assert_eq!(summary["materials_ported"], 1);
        assert_eq!(summary["animations_ported"], 1);
        assert_eq!(summary["blueprint_nodes_added"], 8);
        assert_eq!(summary["recommended_anim_preset"], "biped_shooter");
        assert_eq!(runtime.world.size(), 2);
        assert_eq!(graph.nodes.len(), 8);
        assert!(!graph.edges.is_empty());
    }

    #[test]
    fn companion_script_generators_return_valid_unity_and_unreal_exporters() {
        let unity_cs = generate_unity_companion_script();
        assert!(unity_cs.contains("[MenuItem(\"Aether Engine/Export Project to Aether Studio\")]"));
        assert!(unity_cs.contains("class AetherExportUnity"));
        assert!(unity_cs.contains("AnimationUtility.GetCurveBindings"));
        assert!(unity_cs.contains("WriteMeshToObj"));

        let unreal_py = generate_unreal_companion_script();
        assert!(unreal_py.contains("import unreal"));
        assert!(unreal_py.contains("unreal.GLTFExporter"));
        assert!(unreal_py.contains("EditorActorSubsystem"));
        assert!(unreal_py.contains("aether_unreal_export.json"));
    }
}
