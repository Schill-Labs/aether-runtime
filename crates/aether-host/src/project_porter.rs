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
use aether_agent::ToolRuntime;
use aether_core::{CompareOp, LogicGraph, LogicNodeKind, MathOpKind};
use aether_render::Camera;
use glam::{Quat, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path};

const MAX_WALK_DEPTH: usize = 10;
const MAX_WALK_FILES: usize = 4096;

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

/// Recursively scan a Unity, Unreal, Godot, or Bevy project directory and produce
/// a complete `ProjectMigrationReport`.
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
        let text = if is_text_parseable(&rel) {
            fs::read_to_string(root).ok()
        } else {
            None
        };
        entries.push(ProjectEntry {
            rel_path: rel,
            text,
        });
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
        .unwrap_or("ImportedProject")
        .to_string();

    analyze_project_entries(
        &entries,
        &top_dirs,
        root.display().to_string(),
        default_name,
        engine_hint,
        warnings,
    )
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
    // Pass 2: Parse Project Metadata (`.uproject`, `DefaultEngine.ini`, `project.godot`)
    // ------------------------------------------------------------------------
    for entry in entries {
        let lower = entry.rel_path.to_ascii_lowercase();
        let Some(text) = entry.text.as_deref() else {
            continue;
        };

        if lower.ends_with(".uproject") {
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

    // ------------------------------------------------------------------------
    // Pass 3: Deep Engine Pipelines (Scenes, Materials, Animations, Scripts, JSON)
    // ------------------------------------------------------------------------
    for entry in entries {
        let lower = entry.rel_path.to_ascii_lowercase();
        let Some(text) = entry.text.as_deref() else {
            continue;
        };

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

    let mut has_unity = top_dirs.contains("projectsettings") || top_dirs.contains("assets");
    let mut has_unreal = false;
    let mut has_godot = false;
    let mut has_bevy = false;

    for e in entries {
        let lower = e.rel_path.to_ascii_lowercase();
        if lower.starts_with("assets/")
            || lower.starts_with("projectsettings/")
            || lower.ends_with(".unity")
            || lower.ends_with(".prefab")
            || lower.ends_with(".mat")
            || lower.ends_with(".anim")
            || lower.ends_with(".meta")
            || lower.ends_with(".cs")
            || lower.ends_with(".unitypackage")
        {
            has_unity = true;
        }
        if lower.ends_with(".uproject")
            || lower.ends_with(".t3d")
            || lower.ends_with(".uasset")
            || lower.ends_with(".umap")
            || lower.ends_with("defaultengine.ini")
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
                                "_Cull" => {
                                    if val <= 0.5 {
                                        double_sided = true;
                                    }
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
                    .and_then(|s| {
                        if let Some(f) = s.as_f64() {
                            Some(f as f32)
                        } else {
                            let v = parse_json_vec3(Some(s), [1.0, 1.0, 1.0]);
                            Some((v[0].abs() + v[1].abs() + v[2].abs()) / 3.0)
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

            let mut aether_nodes: Vec<Value> = item
                .get("aether_nodes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            if aether_nodes.is_empty() {
                aether_nodes.push(json!({
                    "kind": "OnBeginPlay",
                    "label": format!("{class_name}.BeginPlay")
                }));
                aether_nodes.push(json!({
                    "kind": "OnTick",
                    "label": format!("{class_name}.Tick")
                }));
                let joined = detected_patterns.join(" ").to_ascii_lowercase();
                if joined.contains("damage") || joined.contains("health") {
                    aether_nodes.push(json!({ "kind": "SetVar", "name": "health", "value": 100.0 }));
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

            blueprints.push(PortedBlueprintSpec {
                source_file,
                class_name,
                detected_patterns,
                aether_nodes,
                physics_hint,
                anim_preset_hint,
            });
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

/// Returns a complete, production-ready `AetherExportUnity.cs` Unity Editor C# menu tool
/// (`Aether Engine -> Export Project to Aether Studio`).
pub fn generate_unity_companion_script() -> &'static str {
    r##"// Place this file in Assets/Editor/AetherExportUnity.cs inside your Unity project.
// Then click: Aether Engine -> Export Project to Aether Studio
// Legally exports the active Unity scene, PBR materials, prefab hierarchies, AnimationClips,
// and OBJ/glTF geometry into a drop-ready folder for Aether Studio.

#if UNITY_EDITOR
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Text;
using UnityEditor;
using UnityEngine;
using UnityEngine.SceneManagement;

public static class AetherExportUnity
{
    [MenuItem("Aether Engine/Export Project to Aether Studio")]
    public static void ExportActiveProjectToAether()
    {
        string outDir = EditorUtility.SaveFolderPanel(
            "Select Aether Studio Export Folder",
            Path.GetDirectoryName(Application.dataPath),
            Application.productName + "_AetherExport"
        );
        if (string.IsNullOrEmpty(outDir))
        {
            return;
        }

        string meshDir = Path.Combine(outDir, "meshes");
        Directory.CreateDirectory(meshDir);

        Scene activeScene = SceneManager.GetActiveScene();
        var rootObjects = activeScene.GetRootGameObjects();

        var actorEntries = new List<string>();
        var lightEntries = new List<string>();
        var materialSet = new Dictionary<int, Material>();
        var exportedMeshes = new Dictionary<int, string>();
        string cameraJson = "null";

        foreach (var root in rootObjects)
        {
            TraverseGameObject(
                root,
                meshDir,
                actorEntries,
                lightEntries,
                materialSet,
                exportedMeshes,
                ref cameraJson
            );
        }

        var matEntries = new List<string>();
        foreach (var kv in materialSet)
        {
            matEntries.Add(SerializeMaterial(kv.Value));
        }

        var animEntries = ExportProjectAnimationClips();

        var sb = new StringBuilder();
        sb.AppendLine("{");
        sb.AppendLine("  \"engine\": \"unity\",");
        sb.AppendLine("  \"coordinate_space\": \"unity_lh\",");
        sb.AppendLine("  \"project_name\": \"" + EscapeJson(Application.productName) + "\",");
        sb.AppendLine("  \"scene_name\": \"" + EscapeJson(activeScene.name) + "\",");
        sb.AppendLine("  \"camera\": " + cameraJson + ",");
        sb.AppendLine("  \"actors\": [\n" + string.Join(",\n", actorEntries) + "\n  ],");
        sb.AppendLine("  \"lights\": [\n" + string.Join(",\n", lightEntries) + "\n  ],");
        sb.AppendLine("  \"materials\": [\n" + string.Join(",\n", matEntries) + "\n  ],");
        sb.AppendLine("  \"animations\": [\n" + string.Join(",\n", animEntries) + "\n  ]");
        sb.AppendLine("}");

        string exportFile = Path.Combine(outDir, "aether_unity_export.json");
        File.WriteAllText(exportFile, sb.ToString(), Encoding.UTF8);

        Debug.Log("[Aether Studio] Export complete: " + exportFile +
                  " (" + actorEntries.Count + " actors, " + lightEntries.Count + " lights, " +
                  matEntries.Count + " materials, " + exportedMeshes.Count + " meshes, " +
                  animEntries.Count + " animations)");
        EditorUtility.RevealInFinder(exportFile);
    }

    private static void TraverseGameObject(
        GameObject go,
        string meshDir,
        List<string> actorEntries,
        List<string> lightEntries,
        Dictionary<int, Material> materialSet,
        Dictionary<int, string> exportedMeshes,
        ref string cameraJson)
    {
        if (!go.activeInHierarchy)
        {
            return;
        }

        Transform tr = go.transform;
        Vector3 pos = tr.position;
        Vector3 scale = tr.lossyScale;
        float yawRad = -tr.eulerAngles.y * Mathf.Deg2Rad;

        var cam = go.GetComponent<Camera>();
        if (cam != null && cameraJson == "null")
        {
            Vector3 tgt = pos + tr.forward * 6.0f;
            cameraJson = string.Format(
                CultureInfo.InvariantCulture,
                "{{\"eye\":[{0:F4},{1:F4},{2:F4}],\"target\":[{3:F4},{4:F4},{5:F4}],\"fovy_deg\":{6:F2}}}",
                pos.x, pos.y, pos.z, tgt.x, tgt.y, tgt.z, cam.fieldOfView
            );
        }

        var light = go.GetComponent<Light>();
        if (light != null)
        {
            string kind = light.type == LightType.Directional ? "directional"
                : (light.type == LightType.Spot ? "spot" : "point");
            lightEntries.Add(string.Format(
                CultureInfo.InvariantCulture,
                "    {{\"name\":\"{0}\",\"kind\":\"{1}\",\"position\":[{2:F4},{3:F4},{4:F4}],\"color\":[{5:F4},{6:F4},{7:F4}],\"intensity\":{8:F3},\"radius\":{9:F3},\"cast_shadows\":{10}}}",
                EscapeJson(go.name), kind, pos.x, pos.y, pos.z,
                light.color.r, light.color.g, light.color.b,
                light.intensity * 6.0f, Mathf.Max(light.range, 1.0f),
                light.shadows != LightShadows.None ? "true" : "false"
            ));
        }

        string meshRel = "";
        var mf = go.GetComponent<MeshFilter>();
        if (mf != null && mf.sharedMesh != null)
        {
            Mesh mesh = mf.sharedMesh;
            int id = mesh.GetInstanceID();
            if (!exportedMeshes.TryGetValue(id, out meshRel))
            {
                string safeName = SanitizeFileName(mesh.name) + "_" + Math.Abs(id) + ".obj";
                string objPath = Path.Combine(meshDir, safeName);
                WriteMeshToObj(mesh, objPath);
                meshRel = "meshes/" + safeName;
                exportedMeshes[id] = meshRel;
            }
        }

        var renderer = go.GetComponent<Renderer>();
        if (renderer != null && renderer.sharedMaterials != null)
        {
            foreach (var mat in renderer.sharedMaterials)
            {
                if (mat != null)
                {
                    materialSet[mat.GetInstanceID()] = mat;
                }
            }
        }

        var scriptNames = new List<string>();
        foreach (var mb in go.GetComponents<MonoBehaviour>())
        {
            if (mb != null)
            {
                scriptNames.Add("\"" + EscapeJson(mb.GetType().Name) + "\"");
            }
        }

        if (cam == null && light == null)
        {
            actorEntries.Add(string.Format(
                CultureInfo.InvariantCulture,
                "    {{\"name\":\"{0}\",\"source_type\":\"Unity.GameObject\",\"position\":[{1:F4},{2:F4},{3:F4}],\"yaw\":{4:F4},\"scale\":[{5:F4},{6:F4},{7:F4}],\"mesh_hint\":{8},\"scripts\":[{9}]}}",
                EscapeJson(go.name), pos.x, pos.y, pos.z, yawRad,
                scale.x, scale.y, scale.z,
                string.IsNullOrEmpty(meshRel) ? "null" : "\"" + EscapeJson(meshRel) + "\"",
                string.Join(",", scriptNames)
            ));
        }

        for (int i = 0; i < tr.childCount; i++)
        {
            TraverseGameObject(
                tr.GetChild(i).gameObject,
                meshDir,
                actorEntries,
                lightEntries,
                materialSet,
                exportedMeshes,
                ref cameraJson
            );
        }
    }

    private static string SerializeMaterial(Material mat)
    {
        Color albedo = mat.HasProperty("_BaseColor") ? mat.GetColor("_BaseColor")
            : (mat.HasProperty("_Color") ? mat.GetColor("_Color") : Color.white);
        float metallic = mat.HasProperty("_Metallic") ? mat.GetFloat("_Metallic") : 0.0f;
        float smoothness = mat.HasProperty("_Smoothness") ? mat.GetFloat("_Smoothness")
            : (mat.HasProperty("_Glossiness") ? mat.GetFloat("_Glossiness") : 0.5f);
        float roughness = Mathf.Clamp(1.0f - smoothness, 0.04f, 1.0f);
        Color emission = mat.HasProperty("_EmissionColor") ? mat.GetColor("_EmissionColor") : Color.black;
        float cutoff = mat.HasProperty("_Cutoff") ? mat.GetFloat("_Cutoff") : 0.5f;
        bool doubleSided = mat.HasProperty("_Cull") && mat.GetFloat("_Cull") <= 0.5f;

        var texPairs = new List<string>();
        foreach (string slot in new[] { "_BaseMap", "_MainTex", "_BumpMap", "_MetallicGlossMap", "_EmissionMap" })
        {
            if (mat.HasProperty(slot))
            {
                Texture tex = mat.GetTexture(slot);
                if (tex != null)
                {
                    string assetPath = AssetDatabase.GetAssetPath(tex);
                    if (!string.IsNullOrEmpty(assetPath))
                    {
                        texPairs.Add("\"" + slot + "\":\"" + EscapeJson(assetPath) + "\"");
                    }
                }
            }
        }

        string shaderName = mat.shader != null ? mat.shader.name : "Standard";
        return string.Format(
            CultureInfo.InvariantCulture,
            "    {{\"name\":\"{0}\",\"shader\":\"{1}\",\"albedo\":[{2:F4},{3:F4},{4:F4}],\"metallic\":{5:F4},\"roughness\":{6:F4},\"emission\":[{7:F4},{8:F4},{9:F4}],\"alpha_cutoff\":{10:F4},\"double_sided\":{11},\"textures\":{{{12}}}}}",
            EscapeJson(mat.name), EscapeJson(shaderName),
            albedo.r, albedo.g, albedo.b, metallic, roughness,
            emission.r, emission.g, emission.b, cutoff,
            doubleSided ? "true" : "false", string.Join(",", texPairs)
        );
    }

    private static List<string> ExportProjectAnimationClips()
    {
        var results = new List<string>();
        string[] guids = AssetDatabase.FindAssets("t:AnimationClip");
        foreach (string guid in guids)
        {
            string path = AssetDatabase.GUIDToAssetPath(guid);
            var clip = AssetDatabase.LoadAssetAtPath<AnimationClip>(path);
            if (clip == null) continue;

            var bindings = AnimationUtility.GetCurveBindings(clip);
            var kfs = new List<string>();
            foreach (var b in bindings)
            {
                if (!b.propertyName.StartsWith("m_LocalPosition") &&
                    !b.propertyName.StartsWith("localEulerAnglesRaw"))
                {
                    continue;
                }
                var curve = AnimationUtility.GetEditorCurve(clip, b);
                if (curve == null) continue;
                foreach (var key in curve.keys)
                {
                    kfs.Add(string.Format(
                        CultureInfo.InvariantCulture,
                        "{{\"time\":{0:F4},\"bone_path\":\"{1}\",\"property\":\"{2}\",\"value\":[{3:F4},0,0]}}",
                        key.time, EscapeJson(string.IsNullOrEmpty(b.path) ? "Root" : b.path),
                        EscapeJson(b.propertyName), key.value
                    ));
                }
            }
            results.Add(string.Format(
                CultureInfo.InvariantCulture,
                "    {{\"name\":\"{0}\",\"duration_s\":{1:F4},\"keyframes\":[{2}]}}",
                EscapeJson(clip.name), clip.length, string.Join(",", kfs)
            ));
        }
        return results;
    }

    private static void WriteMeshToObj(Mesh mesh, string path)
    {
        var sb = new StringBuilder();
        sb.AppendLine("# Exported legally by AetherExportUnity.cs");
        sb.AppendLine("o " + SanitizeFileName(mesh.name));
        foreach (Vector3 v in mesh.vertices)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "v {0:F5} {1:F5} {2:F5}\n", v.x, v.y, -v.z);
        }
        foreach (Vector3 n in mesh.normals)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "vn {0:F5} {1:F5} {2:F5}\n", n.x, n.y, -n.z);
        }
        foreach (Vector2 uv in mesh.uv)
        {
            sb.AppendFormat(CultureInfo.InvariantCulture, "vt {0:F5} {1:F5}\n", uv.x, uv.y);
        }
        for (int sub = 0; sub < mesh.subMeshCount; sub++)
        {
            int[] tris = mesh.GetTriangles(sub);
            for (int i = 0; i + 2 < tris.Length; i += 3)
            {
                // Reverse winding for LH -> RH Z negation.
                int a = tris[i] + 1;
                int b = tris[i + 2] + 1;
                int c = tris[i + 1] + 1;
                sb.AppendFormat(CultureInfo.InvariantCulture, "f {0}/{0}/{0} {1}/{1}/{1} {2}/{2}/{2}\n", a, b, c);
            }
        }
        File.WriteAllText(path, sb.ToString(), Encoding.UTF8);
    }

    private static string SanitizeFileName(string name)
    {
        foreach (char c in Path.GetInvalidFileNameChars())
        {
            name = name.Replace(c, '_');
        }
        return string.IsNullOrEmpty(name) ? "Mesh" : name.Replace(' ', '_');
    }

    private static string EscapeJson(string s)
    {
        return string.IsNullOrEmpty(s) ? "" : s.Replace("\\", "\\\\").Replace("\"", "\\\"");
    }
}
#endif
"##
}

/// Returns a complete, production-ready `aether_export_unreal.py` Unreal Engine 5 Python Editor
/// script that exports the active level actors, lights, cameras, materials, Blueprint summaries,
/// and glTF meshes via `unreal.GLTFExporter` into a drop-ready folder for Aether Studio.
pub fn generate_unreal_companion_script() -> &'static str {
    r##"# Run inside Unreal Engine 5 Editor: Tools -> Execute Python Script -> aether_export_unreal.py
# Legally exports the active level actors, exact transforms, lights, cameras, materials,
# Blueprint summaries, and glTF (.glb) meshes into a drop-ready folder for Aether Studio.

import json
import os
import unreal


def _get_level_actors():
    try:
        subsys = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
        if subsys is not None:
            return subsys.get_all_level_actors()
    except Exception:
        pass
    return unreal.EditorLevelLibrary.get_all_level_actors()


def _export_static_mesh_glb(static_mesh, mesh_dir, exported_map):
    if static_mesh is None:
        return None
    asset_path = static_mesh.get_path_name()
    if asset_path in exported_map:
        return exported_map[asset_path]

    safe_name = static_mesh.get_name().replace(" ", "_") + ".glb"
    out_path = os.path.join(mesh_dir, safe_name)
    rel_path = "meshes/" + safe_name

    try:
        options = unreal.GLTFExportOptions()
        options.export_uniform_scale = 0.01  # Unreal cm -> Aether meters
        options.export_preview_mesh = True
        selected_actors = set()
        unreal.GLTFExporter.export_to_gltf(static_mesh, out_path, options, selected_actors)
        exported_map[asset_path] = rel_path
        return rel_path
    except Exception as exc:
        unreal.log_warning(f"[Aether Studio] GLTF export skipped for {asset_path}: {exc}")
        return None


def _extract_material(mat_iface, material_cache):
    if mat_iface is None:
        return
    key = mat_iface.get_path_name()
    if key in material_cache:
        return

    albedo = [0.8, 0.8, 0.8]
    metallic = 0.0
    roughness = 0.5
    emission = [0.0, 0.0, 0.0]

    try:
        if isinstance(mat_iface, unreal.MaterialInstance):
            for vp in mat_iface.vector_parameter_values:
                pname = str(vp.parameter_info.name).lower()
                val = vp.parameter_value
                if "basecolor" in pname or "albedo" in pname or "color" in pname:
                    albedo = [float(val.r), float(val.g), float(val.b)]
                elif "emiss" in pname:
                    emission = [float(val.r), float(val.g), float(val.b)]
            for sp in mat_iface.scalar_parameter_values:
                pname = str(sp.parameter_info.name).lower()
                val = float(sp.parameter_value)
                if "metal" in pname:
                    metallic = max(0.0, min(1.0, val))
                elif "rough" in pname:
                    roughness = max(0.04, min(1.0, val))
    except Exception:
        pass

    material_cache[key] = {
        "name": mat_iface.get_name(),
        "shader": "Unreal/PBR",
        "albedo": albedo,
        "metallic": metallic,
        "roughness": roughness,
        "emission": emission,
        "alpha_cutoff": 0.5,
        "double_sided": False,
        "textures": {},
    }


def export_active_level_to_aether(output_dir=None):
    project_dir = unreal.Paths.project_dir()
    project_name = os.path.basename(os.path.normpath(project_dir)) or "UnrealProject"
    if output_dir is None:
        output_dir = os.path.join(project_dir, "AetherExport")
    mesh_dir = os.path.join(output_dir, "meshes")
    os.makedirs(mesh_dir, exist_ok=True)

    actors_out = []
    lights_out = []
    blueprints_out = []
    material_cache = {}
    exported_meshes = {}
    camera_out = None

    for actor in _get_level_actors():
        if actor is None:
            continue
        cls = actor.get_class()
        cls_name = cls.get_name() if cls else "Actor"
        label = actor.get_actor_label()
        loc = actor.get_actor_location()
        rot = actor.get_actor_rotation()
        scale = actor.get_actor_scale3d()

        lower_cls = cls_name.lower()
        if "worldsettings" in lower_cls or "brush" in lower_cls or "navmesh" in lower_cls:
            continue

        # Capture primary camera or PlayerStart
        if ("camera" in lower_cls or "playerstart" in lower_cls) and camera_out is None:
            camera_out = {
                "location": [float(loc.x), float(loc.y), float(loc.z)],
                "yaw": float(-rot.yaw * 0.017453292519943295),
                "fovy_deg": 55.0,
            }
            if "camera" in lower_cls:
                continue

        # Capture local and directional lights
        light_comp = actor.get_component_by_class(unreal.LightComponent)
        if light_comp is not None:
            lkind = "point"
            if isinstance(light_comp, unreal.DirectionalLightComponent):
                lkind = "directional"
            elif isinstance(light_comp, unreal.SpotLightComponent):
                lkind = "spot"
            lcol = light_comp.get_editor_property("light_color")
            intensity = float(light_comp.get_editor_property("intensity"))
            radius = 1200.0
            if hasattr(light_comp, "get_editor_property"):
                try:
                    radius = float(light_comp.get_editor_property("attenuation_radius"))
                except Exception:
                    pass
            lights_out.append({
                "name": label,
                "kind": lkind,
                "location": [float(loc.x), float(loc.y), float(loc.z)],
                "color": [float(lcol.r) / 255.0, float(lcol.g) / 255.0, float(lcol.b) / 255.0],
                "intensity": intensity,
                "attenuation_radius": radius,
                "cast_shadows": bool(light_comp.get_editor_property("cast_shadows")),
            })
            continue

        # Capture StaticMesh + Materials
        mesh_rel = None
        sm_comp = actor.get_component_by_class(unreal.StaticMeshComponent)
        if sm_comp is not None:
            sm = sm_comp.static_mesh
            mesh_rel = _export_static_mesh_glb(sm, mesh_dir, exported_meshes)
            for slot_idx in range(sm_comp.get_num_materials()):
                _extract_material(sm_comp.get_material(slot_idx), material_cache)

        # Capture Blueprint Actor class summary
        if cls_name.endswith("_C") or "BP_" in cls_name:
            comp_names = [c.get_class().get_name() for c in actor.get_components_by_class(unreal.ActorComponent)]
            blueprints_out.append({
                "class_name": cls_name.rstrip("_C"),
                "source_file": cls.get_path_name(),
                "parent_class": cls.get_super_class().get_name() if cls.get_super_class() else "AActor",
                "detected_patterns": sorted(set(comp_names)),
            })

        actors_out.append({
            "name": label,
            "source_type": cls_name,
            "location": [float(loc.x), float(loc.y), float(loc.z)],
            "rotation_deg": {"pitch": float(rot.pitch), "yaw": float(rot.yaw), "roll": float(rot.roll)},
            "scale": [float(scale.x), float(scale.y), float(scale.z)],
            "mesh_hint": mesh_rel,
            "scripts": [cls_name] if cls_name.endswith("_C") else [],
        })

    payload = {
        "engine": "unreal",
        "coordinate_space": "unreal_cm",
        "project_name": project_name,
        "camera": camera_out,
        "actors": actors_out,
        "lights": lights_out,
        "materials": list(material_cache.values()),
        "blueprints": blueprints_out,
    }

    out_json = os.path.join(output_dir, "aether_unreal_export.json")
    with open(out_json, "w", encoding="utf-8") as fh:
        json.dump(payload, fh, indent=2)

    unreal.log(
        f"[Aether Studio] Unreal export complete: {out_json} "
        f"({len(actors_out)} actors, {len(lights_out)} lights, "
        f"{len(material_cache)} materials, {len(exported_meshes)} glTF meshes, "
        f"{len(blueprints_out)} Blueprints)"
    )
    return out_json


if __name__ == "__main__":
    export_active_level_to_aether()
"##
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
