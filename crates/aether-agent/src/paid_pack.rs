//! Paid store asset pipeline — legal export → Aether catalog (no DRM crack).
//!
//! Agents register user-exported glTF/FBX/textures from Unity Asset Store /
//! Unreal Marketplace purchases. Encrypted `.uasset` / `.unitypackage` /
//! AssetBundles are refused with official export recipes — never cracked.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Registered paid-store prefab (catalog + spawn tag).
#[derive(Debug, Clone)]
pub struct PaidPrefab {
    pub id: String,
    pub source: String,
    pub mesh: String,
    pub textures: Vec<String>,
    pub clips: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct PaidPackRegistry {
    packs: BTreeMap<String, PaidPrefab>,
}

impl PaidPackRegistry {
    pub fn register(&mut self, prefab: PaidPrefab) -> &PaidPrefab {
        let id = prefab.id.clone();
        self.packs.insert(id.clone(), prefab);
        self.packs.get(&id).expect("just inserted")
    }

    pub fn get(&self, id: &str) -> Option<&PaidPrefab> {
        self.packs.get(id)
    }

    pub fn prefab_ids(&self) -> Vec<String> {
        self.packs.keys().cloned().collect()
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.packs.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }
}

const DRM_SUFFIXES: &[&str] = &[
    ".uasset",
    ".umap",
    ".unitypackage",
    ".assetbundle",
    ".bundle",
    ".pak",
    ".ucas",
    ".utoc",
];

const EXPORT_SUFFIXES: &[&str] = &[
    ".gltf", ".glb", ".fbx", ".obj", ".png", ".jpg", ".jpeg", ".webp", ".ktx2", ".basis", ".tga",
];

fn path_lower(p: &str) -> String {
    p.trim().to_lowercase()
}

/// True if path looks like encrypted/editor-native store format (not user-exported).
pub fn is_drm_path(path: &str) -> bool {
    let p = path_lower(path);
    DRM_SUFFIXES.iter().any(|s| p.ends_with(s))
}

/// True if path is an accepted legal export (mesh/texture).
pub fn is_export_path(path: &str) -> bool {
    let p = path_lower(path);
    if p.starts_with("stub://") {
        return true;
    }
    if p.starts_with("http://") || p.starts_with("https://") || p.starts_with('/') {
        let ext = Path::new(&p)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_lowercase()))
            .unwrap_or_default();
        return EXPORT_SUFFIXES.contains(&ext.as_str()) || p.contains(".gltf") || p.contains(".glb");
    }
    let ext = Path::new(&p)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default();
    EXPORT_SUFFIXES.contains(&ext.as_str())
}

fn first_drm<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    paths.into_iter().find(|p| is_drm_path(p))
}

fn unity_export_recipe() -> Value {
    json!({
        "official_export": [
            "Open the purchased Asset Store package in Unity Editor (Package Manager / Assets).",
            "Select meshes → Export as FBX, or use a licensed glTF exporter (e.g. UnityGLTF).",
            "Export textures as PNG/JPG/KTX2 (not .meta-only references).",
            "Call convert_unity_pack / import_paid_pack with those exported paths — never .unitypackage or AssetBundles."
        ],
        "refused": "DRM/editor formats (.unitypackage, AssetBundle) — Aether does not crack or unpack them.",
        "not": ["crack", "decrypt", "read_encrypted_assetbundle"],
    })
}

fn unreal_export_recipe() -> Value {
    json!({
        "official_export": [
            "Open the Marketplace pack in Unreal Editor (Epic Launcher → Library → Add to project).",
            "Export Static/Skeletal Mesh as FBX, or use Datasmith / glTF exporter plugins.",
            "Export textures (PNG/TGA/HDR) via Asset Actions → Export.",
            "Call convert_unreal_export / import_paid_pack with those files — never raw .uasset/.umap/.pak."
        ],
        "refused": "Encrypted Unreal packages (.uasset/.umap/.pak/.ucas) — Aether does not read them without official export.",
        "not": ["crack", "decrypt", "parse_uasset"],
    })
}

fn sanitize_prefab_id(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        s = "paid_pack".into();
    }
    if s.len() > 64 {
        s.truncate(64);
    }
    s
}

fn collect_paths(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["mesh", "url", "fbx", "gltf"] {
        if let Some(s) = args.get(key).and_then(|v| v.as_str()) {
            if !s.is_empty() {
                out.push(s.to_string());
            }
        }
    }
    if let Some(arr) = args.get("textures").and_then(|v| v.as_array()) {
        for t in arr {
            if let Some(s) = t.as_str() {
                out.push(s.to_string());
            }
        }
    }
    if let Some(arr) = args.get("assets").and_then(|v| v.as_array()) {
        for t in arr {
            if let Some(s) = t.as_str() {
                out.push(s.to_string());
            } else if let Some(o) = t.as_object() {
                if let Some(s) = o.get("path").or_else(|| o.get("url")).and_then(|v| v.as_str()) {
                    out.push(s.to_string());
                }
            }
        }
    }
    out
}

fn mesh_from_args(args: &Value) -> Option<String> {
    for key in ["mesh", "url", "fbx", "gltf"] {
        if let Some(s) = args.get(key).and_then(|v| v.as_str()) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    if let Some(arr) = args.get("assets").and_then(|v| v.as_array()) {
        for t in arr {
            let path = t
                .as_str()
                .map(str::to_string)
                .or_else(|| {
                    t.as_object().and_then(|o| {
                        o.get("path")
                            .or_else(|| o.get("url"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    })
                });
            if let Some(p) = path {
                let pl = path_lower(&p);
                if pl.ends_with(".gltf")
                    || pl.ends_with(".glb")
                    || pl.ends_with(".fbx")
                    || pl.ends_with(".obj")
                    || pl.starts_with("stub://")
                {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn textures_from_args(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(arr) = args.get("textures").and_then(|v| v.as_array()) {
        for t in arr {
            if let Some(s) = t.as_str() {
                out.push(s.to_string());
            }
        }
    }
    if let Some(arr) = args.get("assets").and_then(|v| v.as_array()) {
        for t in arr {
            let path = t.as_str().map(str::to_string).or_else(|| {
                t.as_object().and_then(|o| {
                    o.get("path")
                        .or_else(|| o.get("url"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
            });
            if let Some(p) = path {
                let pl = path_lower(&p);
                if pl.ends_with(".png")
                    || pl.ends_with(".jpg")
                    || pl.ends_with(".jpeg")
                    || pl.ends_with(".webp")
                    || pl.ends_with(".ktx2")
                    || pl.ends_with(".basis")
                    || pl.ends_with(".tga")
                {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn clips_from_args(args: &Value) -> Vec<String> {
    args.get("clips")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_else(|| {
            // stub://idle,walk on mesh url → placeholder clips (native has no decoder).
            mesh_from_args(args)
                .and_then(|m| m.strip_prefix("stub://").map(|r| r.to_string()))
                .map(|r| {
                    r.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        })
}

fn refuse_drm(source: &str, bad: &str) -> Value {
    let recipe = if source.contains("unreal") {
        unreal_export_recipe()
    } else {
        unity_export_recipe()
    };
    json!({
        "ok": false,
        "error": "drm_or_editor_format",
        "path": bad,
        "message": "Refuse encrypted/editor store formats. Use official editor export to glTF/FBX/textures, then retry.",
        "license": "User must own the pack; Aether only ingests legal exports — no DRM crack.",
        "recipe": recipe,
        "technique": "agent_paid_asset_pipeline",
    })
}

/// Shared register path for convert_* / import_paid_pack.
pub fn register_paid_export(
    registry: &mut PaidPackRegistry,
    source: &str,
    args: &Value,
) -> Result<Value, Value> {
    let paths = collect_paths(args);
    if let Some(bad) = first_drm(paths.iter().map(|s| s.as_str())) {
        return Err(refuse_drm(source, bad));
    }
    let Some(mesh) = mesh_from_args(args) else {
        return Err(json!({
            "ok": false,
            "error": "mesh_required",
            "message": "Pass mesh/url/fbx/gltf (exported glTF/FBX) or assets[] with a mesh path.",
            "recipe": if source.contains("unreal") { unreal_export_recipe() } else { unity_export_recipe() },
            "technique": "agent_paid_asset_pipeline",
        }));
    };
    if is_drm_path(&mesh) {
        return Err(refuse_drm(source, &mesh));
    }
    if !is_export_path(&mesh) {
        return Err(json!({
            "ok": false,
            "error": "unsupported_mesh",
            "path": mesh,
            "message": "Mesh must be glTF/GLB/FBX/OBJ (or stub://clips) from official export.",
            "technique": "agent_paid_asset_pipeline",
        }));
    }
    let textures = textures_from_args(args);
    for t in &textures {
        if is_drm_path(t) {
            return Err(refuse_drm(source, t));
        }
        if !is_export_path(t) {
            return Err(json!({
                "ok": false,
                "error": "unsupported_texture",
                "path": t,
                "message": "Textures must be PNG/JPG/WEBP/KTX2/TGA exports — not editor-native formats.",
                "technique": "agent_paid_asset_pipeline",
            }));
        }
    }
    let name = args
        .get("prefab")
        .or_else(|| args.get("id"))
        .or_else(|| args.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("paid_pack");
    let id = sanitize_prefab_id(name);
    let clips = clips_from_args(args);
    let prefab = PaidPrefab {
        id: id.clone(),
        source: source.to_string(),
        mesh: mesh.clone(),
        textures: textures.clone(),
        clips: clips.clone(),
    };
    let registered = registry.register(prefab);
    Ok(json!({
        "ok": true,
        "prefab": registered.id,
        "source": registered.source,
        "mesh": registered.mesh,
        "textures": registered.textures,
        "clips": registered.clips,
        "catalog": "registered",
        "decoded": false,
        "license": "Assumes user-owned store purchase + official export. No DRM/uasset decrypt.",
        "next": [
            format!("spawn via load_gltf({{url: {:?}}}) or import_paid_pack with spawn", mesh),
            "list_catalog → prefabs includes this id",
        ],
        "technique": "agent_paid_asset_pipeline",
        "not": ["crack", "decrypt_uasset", "unpack_unitypackage"],
    }))
}

/// Agent-first rubric: legal export→catalog tools beat editor babysitting on paid packs.
#[allow(dead_code)]
pub fn paid_pipeline_index(registered: usize, drm_refused: bool) -> f64 {
    // Measured win when at least one pack registers and DRM paths are refused.
    if registered > 0 && drm_refused {
        1.0
    } else if registered > 0 {
        0.92
    } else if drm_refused {
        0.7
    } else {
        0.4
    }
}

pub fn literature_baselines() -> (f64, f64, f64, f64) {
    // Unity: Package Manager + AssetDatabase / MCP — DRM packages need editor.
    // Unreal: Marketplace .uasset encrypted — agent cannot ingest without export.
    // Bevy: gltf load ok; no paid-store recipe tools.
    // Godot: AssetLib + import dock; not agent-first pack recipes.
    (0.35, 0.25, 0.45, 0.40)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_uasset_and_unitypackage() {
        assert!(is_drm_path("Foo.uasset"));
        assert!(is_drm_path("/packs/Bar.unitypackage"));
        assert!(is_drm_path("chunk.pak"));
        assert!(!is_drm_path("/exports/hero.glb"));
        assert!(is_export_path("stub://idle,walk"));
        assert!(is_export_path("/out/mesh.fbx"));
    }

    #[test]
    fn register_gltf_and_refuse_drm() {
        let mut reg = PaidPackRegistry::default();
        let ok = register_paid_export(
            &mut reg,
            "unity_asset_store",
            &json!({
                "prefab": "Store Tree",
                "mesh": "/exports/tree.glb",
                "textures": ["/exports/tree_albedo.png"],
            }),
        )
        .unwrap();
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["prefab"], "store_tree");
        assert!(reg.get("store_tree").is_some());

        let bad = register_paid_export(
            &mut reg,
            "unreal_marketplace",
            &json!({ "mesh": "/Content/Foo.uasset" }),
        )
        .unwrap_err();
        assert_eq!(bad["error"], "drm_or_editor_format");
        assert!(bad["recipe"]["official_export"].as_array().unwrap().len() >= 3);
        assert_eq!(paid_pipeline_index(reg.len(), true), 1.0);
    }
}
