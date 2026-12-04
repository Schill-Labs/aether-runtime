//! Real cross-engine game porting for legal structure exports:
//! Godot (`.tscn`), Unity (`.unity` YAML), Unreal (`.t3d` level text), and Bevy (`.scn.ron`).
//! Enforces strict coordinate-system conversions into Aether RH Y-up meters and refuses DRM files.

use crate::asset_import::check_drm_path;
use aether_agent::ToolRuntime;
use aether_render::{Camera, PointLight};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortEngine {
    Godot,
    Unity,
    Unreal,
    Bevy,
}

impl PortEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Godot => "godot",
            Self::Unity => "unity",
            Self::Unreal => "unreal",
            Self::Bevy => "bevy",
        }
    }

    pub fn coordinate_note(self) -> &'static str {
        match self {
            Self::Godot => "Godot RH Y-up meters -> Aether RH Y-up meters (1:1)",
            Self::Unity => "Unity LH Y-up meters (+Z forward) -> Aether RH Y-up meters (-Z forward; Z negated, yaw negated)",
            Self::Unreal => "Unreal LH Z-up centimeters (+X fwd, +Y right, +Z up) -> Aether RH Y-up meters (x=Y*0.01, y=Z*0.01, z=-X*0.01)",
            Self::Bevy => "Bevy RH Y-up meters -> Aether RH Y-up meters (1:1)",
        }
    }

    pub fn detect(path: Option<&Path>, source: &str, hint: Option<&str>) -> Result<Self, String> {
        if let Some(h) = hint {
            match h.trim().to_ascii_lowercase().as_str() {
                "godot" | "tscn" => return Ok(Self::Godot),
                "unity" | "unity3d" => return Ok(Self::Unity),
                "unreal" | "ue" | "ue4" | "ue5" | "t3d" => return Ok(Self::Unreal),
                "bevy" | "ron" => return Ok(Self::Bevy),
                "" | "auto" => {}
                other => return Err(format!("unsupported port engine hint '{other}' (expected godot|unity|unreal|bevy)")),
            }
        }
        if let Some(p) = path {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            match ext.as_str() {
                "tscn" => return Ok(Self::Godot),
                "unity" => return Ok(Self::Unity),
                "t3d" => return Ok(Self::Unreal),
                "ron" => return Ok(Self::Bevy),
                "aether" => {
                    if source.contains("unreal") {
                        return Ok(Self::Unreal);
                    }
                    if source.contains("unity") {
                        return Ok(Self::Unity);
                    }
                    return Ok(Self::Bevy);
                }
                _ => {}
            }
        }
        if source.trim_start().starts_with("aether_scene ")
            || source.trim_start().starts_with("scene ")
        {
            if source.contains("unreal") {
                return Ok(Self::Unreal);
            }
            if source.contains("unity") {
                return Ok(Self::Unity);
            }
            return Ok(Self::Bevy);
        }
        if source.contains("[gd_scene") || source.contains("[node name=") {
            return Ok(Self::Godot);
        }
        if source.contains("%YAML") || source.contains("--- !u!") || source.contains("m_LocalPosition:") {
            return Ok(Self::Unity);
        }
        if source.contains("Begin Actor") || source.contains("RelativeLocation=(") {
            return Ok(Self::Unreal);
        }
        if source.contains("entities:") || source.contains("Transform(") {
            return Ok(Self::Bevy);
        }
        Err("could not detect source engine format; specify engine (godot|unity|unreal|bevy) or use .tscn/.unity/.t3d/.scn.ron".into())
    }
}

#[derive(Clone, Debug)]
pub struct PortedEntity {
    pub name: String,
    pub source_type: String,
    pub kind: &'static str,
    pub material: &'static str,
    pub position: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
    pub scripts: Vec<String>,
    pub mesh_hint: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PortedLight {
    pub name: String,
    pub kind: &'static str,
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
    pub cast_shadows: bool,
}

#[derive(Clone, Debug)]
pub struct PortedScene {
    pub engine: PortEngine,
    pub source_name: String,
    pub entities: Vec<PortedEntity>,
    pub lights: Vec<PortedLight>,
    pub camera: Option<Camera>,
    pub ecs_hints: Vec<String>,
    pub warnings: Vec<String>,
}

impl PortedScene {
    pub fn from_path_or_source(
        path: Option<&Path>,
        source_inline: Option<&str>,
        engine_hint: Option<&str>,
    ) -> Result<Self, String> {
        if let Some(p) = path {
            check_drm_path(p)?;
        }
        let text = match (path, source_inline) {
            (_, Some(s)) if !s.trim().is_empty() => s.to_string(),
            (Some(p), _) => fs::read_to_string(p).map_err(|e| format!("read {}: {e}", p.display()))?,
            (None, _) => return Err("native_port_game requires either 'path' or 'source'".into()),
        };
        let engine = PortEngine::detect(path, &text, engine_hint)?;
        let source_name = path
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| format!("inline.{}", engine.as_str()));
        let trimmed = text.trim_start();
        let is_aether = path
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("aether"))
            || trimmed.starts_with("aether_scene ")
            || trimmed.starts_with("scene ");
        if is_aether {
            return ported_scene_from_aether(&source_name, &text, engine);
        }
        match engine {
            PortEngine::Godot => parse_godot_tscn(&source_name, &text),
            PortEngine::Unity => parse_unity_yaml(&source_name, &text),
            PortEngine::Unreal => parse_unreal_t3d(&source_name, &text),
            PortEngine::Bevy => parse_bevy_ron(&source_name, &text),
        }
    }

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
            min = min.min(p - Vec3::splat(e.scale));
            max = max.max(p + Vec3::splat(e.scale));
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

    /// Convert ported local lights (point/spot) into GPU-ready `aether_render::PointLight`s.
    pub fn gpu_point_lights(&self) -> Vec<PointLight> {
        self.lights
            .iter()
            .filter(|l| l.kind != "directional")
            .map(|l| {
                PointLight::point(l.position, l.color, l.intensity, l.radius, l.cast_shadows)
            })
            .collect()
    }

    /// Spawn every ported entity into a fresh `ToolRuntime` with mapped kinds, materials, and script stubs.
    pub fn ingest_into_runtime(&self, runtime: &mut ToolRuntime) -> Result<Value, String> {
        *runtime = ToolRuntime::new();
        let mut spawned = Vec::with_capacity(self.entities.len());
        let mut scripts_attached = 0usize;

        for ent in &self.entities {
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
            )?;
            let id = created["id"]
                .as_i64()
                .ok_or_else(|| "spawn did not return entity id".to_string())?;
            let _ = runtime.call(
                "set_material",
                json!({ "id": id, "material": ent.material }),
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
            spawned.push(json!({
                "id": id,
                "name": ent.name,
                "source_type": ent.source_type,
                "kind": ent.kind,
                "material": ent.material,
                "position": ent.position,
                "yaw": ent.yaw,
                "scale": ent.scale,
            }));
        }

        let cam = self.suggested_camera();
        let eye = Vec3::from_array(cam.eye);
        let dir = (Vec3::from_array(cam.target) - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
        runtime.world.camera.x = eye.x;
        runtime.world.camera.y = eye.y;
        runtime.world.camera.z = eye.z;
        runtime.world.camera.yaw = (-dir.x).atan2(-dir.z);
        runtime.world.camera.pitch = dir.y.clamp(-0.99, 0.99).asin();

        let hash = runtime.call("world_hash", json!({}))?;
        let lights_json: Vec<Value> = self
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
        Ok(json!({
            "ok": true,
            "engine": self.engine.as_str(),
            "source_name": self.source_name,
            "coordinate_conversion": self.engine.coordinate_note(),
            "entities_ported": spawned.len(),
            "lights_ported": lights_json.len(),
            "scripts_attached": scripts_attached,
            "ecs_hints": self.ecs_hints,
            "warnings": self.warnings,
            "world_hash": hash["hash"],
            "entities": spawned,
            "lights": lights_json,
        }))
    }
}

/// Convert a `.aether` scene document (`aether_scene v1` or simplified `scene "..." { ... }`)
/// into a `PortedScene`.
pub fn ported_scene_from_aether(
    source_name: &str,
    text: &str,
    engine: PortEngine,
) -> Result<PortedScene, String> {
    let scene = aether_core::world_doc::UnifiedScene::from_aether_text(text)
        .map_err(|e| format!("parse .aether scene '{source_name}': {e}"))?;

    let mut entities = Vec::new();
    let mut lights = Vec::new();
    let mut camera = None;

    for ent in scene.entities.values() {
        let pos = ent.transform.translation;
        let q = Quat::from_xyzw(
            ent.transform.rotation[0],
            ent.transform.rotation[1],
            ent.transform.rotation[2],
            ent.transform.rotation[3],
        );
        let (yaw, _, _) = q.to_euler(EulerRot::YXZ);
        let scale = ((ent.transform.scale[0].abs()
            + ent.transform.scale[1].abs()
            + ent.transform.scale[2].abs())
            / 3.0)
            .clamp(0.1, 8.0);

        if let Some(cam) = &ent.camera {
            if camera.is_none() || cam.is_primary {
                let fwd = (q * Vec3::NEG_Z).normalize_or_zero();
                let target = (Vec3::from_array(pos) + fwd * 6.0).to_array();
                camera = Some(Camera {
                    eye: pos,
                    target,
                    up: [0.0, 1.0, 0.0],
                    fovy_deg: cam.fov_deg,
                    znear: cam.znear,
                    zfar: cam.zfar,
                });
            }
            if ent.mesh.is_none() && ent.light.is_none() {
                continue;
            }
        }

        if let Some(l) = &ent.light {
            let lkind = match l.kind {
                aether_core::world_doc::LightKind::Directional => "directional",
                aether_core::world_doc::LightKind::Spot => "spot",
                _ => "point",
            };
            lights.push(PortedLight {
                name: ent.name.clone(),
                kind: lkind,
                position: pos,
                color: l.color,
                intensity: l.intensity,
                radius: l.radius,
                cast_shadows: l.cast_shadows,
            });
            if ent.mesh.is_none() {
                continue;
            }
        }

        let mesh_hint = ent.mesh.as_ref().map(|m| m.asset_path.clone());
        let (kind, default_mat) =
            classify_kind_and_material(&ent.name, mesh_hint.as_deref().unwrap_or("AetherEntity"));
        let mat_preset = ent
            .material
            .and_then(|mid| scene.materials.get(&mid))
            .map(|m| {
                let p = m.preset.to_ascii_lowercase();
                if p.contains("gold") || p.contains("emit") {
                    "gold_emit"
                } else if p.contains("glass") || p.contains("teal") {
                    "teal_glass"
                } else if p.contains("ice") || p.contains("crystal") {
                    "ice"
                } else if p.contains("ember") || p.contains("lava") {
                    "ember"
                } else if p.contains("ceramic") || p.contains("marble") {
                    "ceramic"
                } else {
                    "metal_dark"
                }
            })
            .unwrap_or(default_mat);

        let mut scripts = Vec::new();
        if let Some(sc) = &ent.script {
            scripts.push(sc.script_id.clone());
        }

        entities.push(PortedEntity {
            name: ent.name.clone(),
            source_type: "AetherEntity".to_string(),
            kind,
            material: mat_preset,
            position: pos,
            yaw,
            scale,
            scripts,
            mesh_hint,
        });
    }

    Ok(PortedScene {
        engine,
        source_name: source_name.to_string(),
        entities,
        lights,
        camera,
        ecs_hints: vec![format!("UnifiedScene('{}')", scene.name)],
        warnings: Vec::new(),
    })
}

fn classify_kind_and_material(name: &str, source_type: &str) -> (&'static str, &'static str) {
    let hint = format!("{name} {source_type}").to_ascii_lowercase();
    if hint.contains("player") || hint.contains("character") || hint.contains("drone") || hint.contains("actor") && hint.contains("pawn") {
        ("drone", "teal_glass")
    } else if hint.contains("orb") || hint.contains("sphere") || hint.contains("ball") || hint.contains("coin") {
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

// ---------------------------------------------------------------------------
// 1. Godot .tscn Parser (RH Y-up meters -> Aether 1:1)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RawGodotNode {
    name: String,
    node_type: String,
    parent: Option<String>,
    local: Mat4,
    explicit_pos: Option<Vec3>,
    explicit_rot_rad: Option<Vec3>,
    explicit_scale: Option<Vec3>,
    scripts: Vec<String>,
    mesh_hint: Option<String>,
    light_color: Option<[f32; 3]>,
    light_energy: Option<f32>,
    light_range: Option<f32>,
    shadow_enabled: bool,
}

fn parse_godot_tscn(source_name: &str, text: &str) -> Result<PortedScene, String> {
    let mut ext_paths: HashMap<String, String> = HashMap::new();
    let mut nodes: Vec<RawGodotNode> = Vec::new();
    let mut current: Option<RawGodotNode> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if let Some(node) = current.take() {
                nodes.push(node);
            }
            let inner = &line[1..line.len() - 1];
            if inner.starts_with("ext_resource ") {
                if let (Some(id), Some(path)) = (extract_quoted_attr(inner, "id="), extract_quoted_attr(inner, "path=")) {
                    ext_paths.insert(id, path);
                }
            } else if inner.starts_with("node ") {
                let name = extract_quoted_attr(inner, "name=").unwrap_or_else(|| format!("Node{}", nodes.len()));
                let node_type = extract_quoted_attr(inner, "type=").unwrap_or_else(|| "Node3D".into());
                let parent = extract_quoted_attr(inner, "parent=");
                current = Some(RawGodotNode {
                    name,
                    node_type,
                    parent,
                    local: Mat4::IDENTITY,
                    ..Default::default()
                });
            }
            continue;
        }

        if let Some(node) = current.as_mut() {
            if let Some((key, val)) = line.split_once('=') {
                let key = key.trim();
                let val = val.trim();
                match key {
                    "transform" => {
                        if let Some(nums) = extract_paren_floats(val, "Transform3D(") {
                            if nums.len() >= 12 {
                                node.local = Mat4::from_cols_array(&[
                                    nums[0], nums[1], nums[2], 0.0,
                                    nums[3], nums[4], nums[5], 0.0,
                                    nums[6], nums[7], nums[8], 0.0,
                                    nums[9], nums[10], nums[11], 1.0,
                                ]);
                            }
                        }
                    }
                    "position" => {
                        if let Some(nums) = extract_paren_floats(val, "Vector3(") {
                            if nums.len() >= 3 {
                                node.explicit_pos = Some(Vec3::new(nums[0], nums[1], nums[2]));
                            }
                        }
                    }
                    "rotation_degrees" => {
                        if let Some(nums) = extract_paren_floats(val, "Vector3(") {
                            if nums.len() >= 3 {
                                node.explicit_rot_rad = Some(Vec3::new(
                                    nums[0].to_radians(),
                                    nums[1].to_radians(),
                                    nums[2].to_radians(),
                                ));
                            }
                        }
                    }
                    "rotation" => {
                        if let Some(nums) = extract_paren_floats(val, "Vector3(") {
                            if nums.len() >= 3 {
                                node.explicit_rot_rad = Some(Vec3::new(nums[0], nums[1], nums[2]));
                            }
                        }
                    }
                    "scale" => {
                        if let Some(nums) = extract_paren_floats(val, "Vector3(") {
                            if nums.len() >= 3 {
                                node.explicit_scale = Some(Vec3::new(nums[0], nums[1], nums[2]));
                            }
                        }
                    }
                    "script" => {
                        let resolved = if let Some(id) = extract_between(val, "ExtResource(\"", "\")")
                            .or_else(|| extract_between(val, "ExtResource(", ")"))
                        {
                            ext_paths.get(id.trim()).cloned().unwrap_or_else(|| val.to_string())
                        } else {
                            val.to_string()
                        };
                        node.scripts.push(resolved);
                    }
                    "mesh" => {
                        let resolved = extract_between(val, "ExtResource(\"", "\")")
                            .or_else(|| extract_between(val, "ExtResource(", ")"))
                            .and_then(|id| ext_paths.get(id.trim()).cloned());
                        node.mesh_hint = resolved;
                    }
                    "light_color" => {
                        if let Some(nums) = extract_paren_floats(val, "Color(") {
                            if nums.len() >= 3 {
                                node.light_color = Some([nums[0], nums[1], nums[2]]);
                            }
                        }
                    }
                    "light_energy" => {
                        if let Ok(e) = val.parse::<f32>() {
                            node.light_energy = Some(e);
                        }
                    }
                    "omni_range" | "spot_range" => {
                        if let Ok(r) = val.parse::<f32>() {
                            node.light_range = Some(r);
                        }
                    }
                    "shadow_enabled" => {
                        node.shadow_enabled = val.eq_ignore_ascii_case("true");
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(node) = current.take() {
        nodes.push(node);
    }

    // Build path -> world transform map matching Godot parent="." / "Parent/Child" rules.
    let mut path_to_world: HashMap<String, Mat4> = HashMap::new();
    let mut entities = Vec::new();
    let mut lights = Vec::new();
    let mut camera = None;

    for (idx, n) in nodes.iter().enumerate() {
        let mut local = n.local;
        if n.explicit_pos.is_some() || n.explicit_rot_rad.is_some() || n.explicit_scale.is_some() {
            let t = n.explicit_pos.unwrap_or(Vec3::ZERO);
            let r = n.explicit_rot_rad.unwrap_or(Vec3::ZERO);
            let s = n.explicit_scale.unwrap_or(Vec3::ONE);
            let q = Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z);
            local = Mat4::from_scale_rotation_translation(s, q, t);
        }

        let parent_world = match n.parent.as_deref() {
            None => Mat4::IDENTITY,
            Some(".") => path_to_world.get(".").copied().unwrap_or(Mat4::IDENTITY),
            Some(p) => path_to_world.get(p).copied().unwrap_or(Mat4::IDENTITY),
        };
        let world = parent_world * local;
        let node_key = match n.parent.as_deref() {
            None => ".".to_string(),
            Some(".") => n.name.clone(),
            Some(p) => format!("{p}/{}", n.name),
        };
        path_to_world.insert(node_key, world);

        // Skip pure root container node unless it has mesh/geometry hints.
        if idx == 0 && (n.node_type == "Node3D" || n.node_type == "Spatial" || n.node_type == "Node") && n.scripts.is_empty() {
            continue;
        }
        let (scale_v, rot_q, pos_v) = world.to_scale_rotation_translation();
        let forward = rot_q * Vec3::NEG_Z;
        let yaw = (-forward.x).atan2(-forward.z);
        if n.node_type.contains("Camera") && camera.is_none() {
            camera = Some(Camera {
                eye: pos_v.to_array(),
                target: (pos_v + forward * 6.0).to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 400.0,
            });
            continue;
        }
        if matches!(
            n.node_type.as_str(),
            "OmniLight3D" | "SpotLight3D" | "DirectionalLight3D"
        ) {
            let kind = match n.node_type.as_str() {
                "DirectionalLight3D" => "directional",
                "SpotLight3D" => "spot",
                _ => "point",
            };
            lights.push(PortedLight {
                name: n.name.clone(),
                kind,
                position: pos_v.to_array(),
                color: n.light_color.unwrap_or([1.0, 0.95, 0.88]),
                intensity: (n.light_energy.unwrap_or(1.0) * 6.0).max(0.1),
                radius: n.light_range.unwrap_or(12.0).max(1.0),
                cast_shadows: n.shadow_enabled,
            });
            continue;
        }
        let (kind, material) = classify_kind_and_material(&n.name, &n.node_type);
        let avg_scale = ((scale_v.x.abs() + scale_v.y.abs() + scale_v.z.abs()) / 3.0).clamp(0.1, 8.0);
        entities.push(PortedEntity {
            name: n.name.clone(),
            source_type: n.node_type.clone(),
            kind,
            material,
            position: pos_v.to_array(),
            yaw,
            scale: avg_scale,
            scripts: n.scripts.clone(),
            mesh_hint: n.mesh_hint.clone(),
        });
    }

    Ok(PortedScene {
        engine: PortEngine::Godot,
        source_name: source_name.to_string(),
        entities,
        lights,
        camera,
        ecs_hints: ext_paths.into_values().collect(),
        warnings: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// 2. Unity .unity YAML Parser (LH Y-up +Z fwd -> Aether RH Y-up -Z fwd)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct UnityTransform {
    game_object_id: String,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    father_id: String,
}

fn parse_unity_yaml(source_name: &str, text: &str) -> Result<PortedScene, String> {
    let mut game_objects: HashMap<String, String> = HashMap::new();
    let mut transforms: HashMap<String, UnityTransform> = HashMap::new();
    let mut camera_gos: HashMap<String, bool> = HashMap::new();
    let mut light_gos: HashMap<String, (&'static str, [f32; 3], f32, f32, bool)> = HashMap::new();
    let mut go_scripts: HashMap<String, Vec<String>> = HashMap::new();

    for section in text.split("--- !u!") {
        let section = section.trim();
        if section.is_empty() || section.starts_with('%') {
            continue;
        }
        let mut lines = section.lines();
        let header = lines.next().unwrap_or("");
        let mut header_parts = header.split_whitespace();
        let class_id = header_parts.next().unwrap_or("");
        let file_id = header_parts
            .find_map(|tok| tok.strip_prefix('&'))
            .unwrap_or("")
            .to_string();
        let body: Vec<&str> = lines.collect();

        match class_id {
            "1" => {
                // GameObject
                let name = body
                    .iter()
                    .find_map(|l| l.trim().strip_prefix("m_Name:"))
                    .map(|s| s.trim().trim_matches('"').to_string())
                    .unwrap_or_else(|| format!("GameObject_{file_id}"));
                game_objects.insert(file_id, name);
            }
            "4" => {
                // Transform
                let mut tr = UnityTransform {
                    rot: Quat::IDENTITY,
                    scale: Vec3::ONE,
                    ..Default::default()
                };
                for line in body {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("m_GameObject:") {
                        if let Some(fid) = extract_unity_file_id(rest) {
                            tr.game_object_id = fid;
                        }
                    } else if let Some(rest) = t.strip_prefix("m_Father:") {
                        if let Some(fid) = extract_unity_file_id(rest) {
                            tr.father_id = fid;
                        }
                    } else if let Some(rest) = t.strip_prefix("m_LocalPosition:") {
                        tr.pos = parse_unity_vec3(rest).unwrap_or(Vec3::ZERO);
                    } else if let Some(rest) = t.strip_prefix("m_LocalScale:") {
                        tr.scale = parse_unity_vec3(rest).unwrap_or(Vec3::ONE);
                    } else if let Some(rest) = t.strip_prefix("m_LocalRotation:") {
                        tr.rot = parse_unity_quat(rest).unwrap_or(Quat::IDENTITY);
                    }
                }
                transforms.insert(file_id, tr);
            }
            "20" => {
                for line in body {
                    if let Some(rest) = line.trim().strip_prefix("m_GameObject:") {
                        if let Some(fid) = extract_unity_file_id(rest) {
                            camera_gos.insert(fid, true);
                        }
                    }
                }
            }
            "108" => {
                // Unity Light component (m_Type: 0=Spot, 1=Directional, 2=Point)
                let mut go_id = String::new();
                let mut kind = "point";
                let mut color = [1.0f32, 0.95, 0.88];
                let mut intensity = 1.0f32;
                let mut range = 10.0f32;
                let mut shadows = false;
                for line in body {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("m_GameObject:") {
                        if let Some(fid) = extract_unity_file_id(rest) {
                            go_id = fid;
                        }
                    } else if let Some(rest) = t.strip_prefix("m_Type:") {
                        kind = match rest.trim() {
                            "1" => "directional",
                            "0" => "spot",
                            _ => "point",
                        };
                    } else if let Some(rest) = t.strip_prefix("m_Color:") {
                        let r = extract_yaml_scalar(rest, "r:").unwrap_or(1.0);
                        let g = extract_yaml_scalar(rest, "g:").unwrap_or(0.95);
                        let b = extract_yaml_scalar(rest, "b:").unwrap_or(0.88);
                        color = [r, g, b];
                    } else if let Some(rest) = t.strip_prefix("m_Intensity:") {
                        intensity = rest.trim().parse().unwrap_or(1.0);
                    } else if let Some(rest) = t.strip_prefix("m_Range:") {
                        range = rest.trim().parse().unwrap_or(10.0);
                    } else if let Some(rest) = t.strip_prefix("m_Type:") {
                        let _ = rest;
                    } else if t.starts_with("m_Shadows:") && !t.contains("m_Type: 0") {
                        shadows = true;
                    }
                }
                if !go_id.is_empty() {
                    light_gos.insert(go_id, (kind, color, intensity * 6.0, range.max(1.0), shadows));
                }
            }
            "114" => {
                let mut go_id = String::new();
                let mut script_name = String::new();
                for line in body {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("m_GameObject:") {
                        if let Some(fid) = extract_unity_file_id(rest) {
                            go_id = fid;
                        }
                    } else if let Some(rest) = t.strip_prefix("m_Script:") {
                        script_name = rest.trim().to_string();
                    }
                }
                if !go_id.is_empty() {
                    go_scripts
                        .entry(go_id)
                        .or_default()
                        .push(if script_name.is_empty() {
                            "MonoBehaviour".into()
                        } else {
                            script_name
                        });
                }
            }
            _ => {}
        }
    }

    // Resolve parent chain in Unity LH space, then convert final world coordinates to Aether RH.
    let mut keys: Vec<String> = transforms.keys().cloned().collect();
    keys.sort();
    let mut world_cache: HashMap<String, Mat4> = HashMap::new();
    for id in &keys {
        resolve_unity_transform(id, &transforms, &mut world_cache, 0);
    }

    let mut entities = Vec::new();
    let mut lights = Vec::new();
    let mut camera = None;
    for id in &keys {
        let tr = &transforms[id];
        let name = game_objects
            .get(&tr.game_object_id)
            .cloned()
            .unwrap_or_else(|| format!("UnityEntity_{id}"));
        let world = world_cache[id];
        let (scale_v, rot_q, pos_lh) = world.to_scale_rotation_translation();
        // Unity LH (+Z forward) -> Aether RH (-Z forward): negate Z position and negate Y yaw!
        let pos_rh = [pos_lh.x, pos_lh.y, -pos_lh.z];
        let fwd_lh = rot_q * Vec3::Z;
        let yaw_lh = fwd_lh.x.atan2(fwd_lh.z);
        let yaw_rh = -yaw_lh;
        let avg_scale = ((scale_v.x.abs() + scale_v.y.abs() + scale_v.z.abs()) / 3.0).clamp(0.1, 8.0);

        if camera_gos.contains_key(&tr.game_object_id) && camera.is_none() {
            let fwd_rh = Vec3::new(fwd_lh.x, fwd_lh.y, -fwd_lh.z).try_normalize().unwrap_or(Vec3::NEG_Z);
            camera = Some(Camera {
                eye: pos_rh,
                target: (Vec3::from_array(pos_rh) + fwd_rh * 6.0).to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 400.0,
            });
            continue;
        }
        if let Some(&(kind, color, intensity, radius, cast_shadows)) = light_gos.get(&tr.game_object_id) {
            lights.push(PortedLight {
                name,
                kind,
                position: pos_rh,
                color,
                intensity,
                radius,
                cast_shadows,
            });
            continue;
        }

        let scripts = go_scripts.get(&tr.game_object_id).cloned().unwrap_or_default();
        let (kind, material) = classify_kind_and_material(&name, &scripts.join(" "));
        entities.push(PortedEntity {
            name,
            source_type: "Unity.GameObject".into(),
            kind,
            material,
            position: pos_rh,
            yaw: yaw_rh,
            scale: avg_scale,
            scripts,
            mesh_hint: None,
        });
    }

    Ok(PortedScene {
        engine: PortEngine::Unity,
        source_name: source_name.to_string(),
        entities,
        lights,
        camera,
        ecs_hints: Vec::new(),
        warnings: Vec::new(),
    })
}

fn resolve_unity_transform(
    id: &str,
    map: &HashMap<String, UnityTransform>,
    cache: &mut HashMap<String, Mat4>,
    depth: usize,
) -> Mat4 {
    if let Some(&m) = cache.get(id) {
        return m;
    }
    let Some(tr) = map.get(id) else {
        return Mat4::IDENTITY;
    };
    let local = Mat4::from_scale_rotation_translation(tr.scale, tr.rot, tr.pos);
    let world = if depth < 32 && !tr.father_id.is_empty() && tr.father_id != "0" && map.contains_key(&tr.father_id) {
        resolve_unity_transform(&tr.father_id, map, cache, depth + 1) * local
    } else {
        local
    };
    cache.insert(id.to_string(), world);
    world
}

// ---------------------------------------------------------------------------
// 3. Unreal .t3d Parser (cm Z-up LH -> Aether m Y-up RH)
// ---------------------------------------------------------------------------

fn parse_unreal_t3d(source_name: &str, text: &str) -> Result<PortedScene, String> {
    let mut entities = Vec::new();
    let mut lights = Vec::new();
    let mut camera = None;

    let mut in_actor = false;
    let mut class_name = String::new();
    let mut actor_name = String::new();
    let mut label = String::new();
    let mut mesh_hint = String::new();
    let mut loc_cm = Vec3::ZERO;
    let mut yaw_deg = 0.0f32;
    let mut scale_v = Vec3::ONE;
    let mut light_intensity = 8.0f32;
    let mut light_radius_m = 10.0f32;
    let mut light_color = [1.0f32, 0.95, 0.88];
    let mut cast_shadows = true;

    let flush_actor = |class_name: &str,
                       actor_name: &str,
                       label: &str,
                       mesh_hint: &str,
                       loc_cm: Vec3,
                       yaw_deg: f32,
                       scale_v: Vec3,
                       light_intensity: f32,
                       light_radius_m: f32,
                       light_color: [f32; 3],
                       cast_shadows: bool,
                       entities: &mut Vec<PortedEntity>,
                       lights: &mut Vec<PortedLight>,
                       camera: &mut Option<Camera>| {
        // Skip world settings / brush volumes that aren't visual props.
        let lower_class = class_name.to_ascii_lowercase();
        if lower_class.contains("worldsettings") || lower_class.contains("navigation") {
            return;
        }
        // Unreal cm (+X forward, +Y right, +Z up) -> Aether meters (+X right, +Y up, -Z forward).
        let pos_m = [loc_cm.y * 0.01, loc_cm.z * 0.01, -loc_cm.x * 0.01];
        let yaw_rad = -yaw_deg.to_radians();
        let display_name = if !label.is_empty() { label } else { actor_name };

        if (lower_class.contains("camera") || lower_class.contains("playerstart")) && camera.is_none() {
            let fwd = Quat::from_rotation_y(yaw_rad) * Vec3::NEG_Z;
            *camera = Some(Camera {
                eye: pos_m,
                target: (Vec3::from_array(pos_m) + fwd * 6.0).to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 400.0,
            });
            if lower_class.contains("camera") {
                return;
            }
        }
        if lower_class.contains("pointlight")
            || lower_class.contains("spotlight")
            || lower_class.contains("directionallight")
        {
            let kind = if lower_class.contains("directionallight") {
                "directional"
            } else if lower_class.contains("spotlight") {
                "spot"
            } else {
                "point"
            };
            lights.push(PortedLight {
                name: display_name.to_string(),
                kind,
                position: pos_m,
                color: light_color,
                intensity: light_intensity,
                radius: light_radius_m.max(1.0),
                cast_shadows,
            });
            return;
        }
        let (kind, material) = classify_kind_and_material(display_name, &format!("{class_name} {mesh_hint}"));
        let avg_scale = ((scale_v.x.abs() + scale_v.y.abs() + scale_v.z.abs()) / 3.0).clamp(0.1, 8.0);
        entities.push(PortedEntity {
            name: display_name.to_string(),
            source_type: class_name.to_string(),
            kind,
            material,
            position: pos_m,
            yaw: yaw_rad,
            scale: avg_scale,
            scripts: Vec::new(),
            mesh_hint: (!mesh_hint.is_empty()).then(|| mesh_hint.to_string()),
        });
    };

    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("Begin Actor") {
            in_actor = true;
            class_name = extract_unquoted_or_quoted_attr(rest, "Class=").unwrap_or_else(|| "Actor".into());
            actor_name = extract_unquoted_or_quoted_attr(rest, "Name=").unwrap_or_else(|| format!("Actor_{}", entities.len()));
            label.clear();
            mesh_hint.clear();
            loc_cm = Vec3::ZERO;
            yaw_deg = 0.0;
            scale_v = Vec3::ONE;
            light_intensity = 8.0;
            light_radius_m = 10.0;
            light_color = [1.0, 0.95, 0.88];
            cast_shadows = true;
            continue;
        }
        if !in_actor {
            continue;
        }
        if line.starts_with("End Actor") {
            flush_actor(
                &class_name,
                &actor_name,
                &label,
                &mesh_hint,
                loc_cm,
                yaw_deg,
                scale_v,
                light_intensity,
                light_radius_m,
                light_color,
                cast_shadows,
                &mut entities,
                &mut lights,
                &mut camera,
            );
            in_actor = false;
            continue;
        }
        if let Some(val) = line.strip_prefix("ActorLabel=") {
            label = val.trim().trim_matches('"').to_string();
        } else if let Some(val) = line.strip_prefix("StaticMesh=") {
            mesh_hint = val.trim().to_string();
        } else if let Some(val) = line.strip_prefix("Intensity=") {
            if let Ok(v) = val.trim().parse::<f32>() {
                light_intensity = if v > 100.0 { v * 0.004 } else { v }.max(0.1);
            }
        } else if let Some(val) = line.strip_prefix("AttenuationRadius=") {
            if let Ok(v) = val.trim().parse::<f32>() {
                light_radius_m = (v * 0.01).max(1.0);
            }
        } else if let Some(val) = line.strip_prefix("CastShadows=") {
            cast_shadows = !val.trim().eq_ignore_ascii_case("false");
        } else if let Some(val) = line.strip_prefix("LightColor=(") {
            let inner = val.trim_end_matches(')');
            let mut rgb = [255.0f32; 3];
            for pair in inner.split(',') {
                if let Some((k, v)) = pair.split_once('=') {
                    if let Ok(n) = v.trim().parse::<f32>() {
                        match k.trim().to_ascii_uppercase().as_str() {
                            "R" => rgb[0] = n,
                            "G" => rgb[1] = n,
                            "B" => rgb[2] = n,
                            _ => {}
                        }
                    }
                }
            }
            light_color = [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0];
        } else if let Some(val) = line.strip_prefix("RelativeLocation=(") {
            let inner = val.trim_end_matches(')');
            loc_cm = parse_named_xyz(inner, loc_cm);
        } else if let Some(val) = line.strip_prefix("RelativeRotation=(") {
            let inner = val.trim_end_matches(')');
            for pair in inner.split(',') {
                if let Some((k, v)) = pair.split_once('=') {
                    if k.trim().eq_ignore_ascii_case("Yaw") {
                        yaw_deg = v.trim().parse().unwrap_or(yaw_deg);
                    }
                }
            }
        } else if let Some(val) = line.strip_prefix("RelativeScale3D=(") {
            let inner = val.trim_end_matches(')');
            scale_v = parse_named_xyz(inner, scale_v);
        }
    }

    if entities.is_empty() && lights.is_empty() && camera.is_none() {
        return Err("no Unreal actors parsed from .t3d".into());
    }

    Ok(PortedScene {
        engine: PortEngine::Unreal,
        source_name: source_name.to_string(),
        entities,
        lights,
        camera,
        ecs_hints: Vec::new(),
        warnings: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// 4. Bevy .scn.ron Parser (RH Y-up meters -> Aether 1:1)
// ---------------------------------------------------------------------------

fn parse_bevy_ron(source_name: &str, text: &str) -> Result<PortedScene, String> {
    let mut entities = Vec::new();
    let mut lights = Vec::new();
    let mut camera = None;
    let mut ecs_hints = Vec::new();

    // Scan each `Transform(` occurrence alongside nearest surrounding entity name / component tags.
    // Supports Bevy DynamicScene `.scn.ron` (both `0: (components: {...})` and simplified entity lists).
    let chunks: Vec<&str> = text.split("components: {").collect();
    let iter_slices: Vec<&str> = if chunks.len() > 1 {
        chunks.into_iter().skip(1).collect()
    } else {
        let paren_chunks: Vec<&str> = text.split("components: (").collect();
        if paren_chunks.len() > 1 {
            paren_chunks.into_iter().skip(1).collect()
        } else {
            text.lines()
                .filter(|l| l.contains("Transform") || l.contains("translation"))
                .collect()
        }
    };

    for (idx, chunk) in iter_slices.into_iter().enumerate() {
        let name = extract_quoted_attr(chunk, "Name(")
            .or_else(|| extract_between(chunk, "name: \"", "\"").map(str::to_string))
            .unwrap_or_else(|| format!("BevyEntity_{idx}"));

        let translation = extract_ron_vec3(chunk, "translation")
            .unwrap_or(Vec3::new(idx as f32 * 2.0, 0.0, 0.0));
        let rot = extract_ron_quat(chunk, "rotation").unwrap_or(Quat::IDENTITY);
        let scale_v = extract_ron_vec3(chunk, "scale").unwrap_or(Vec3::ONE);
        let forward = rot * Vec3::NEG_Z;
        let yaw = (-forward.x).atan2(-forward.z);

        let mut scripts = Vec::new();
        for comp in ["Spin", "Bob", "Patrol", "Pulse", "Physics", "Velocity", "Camera3d"] {
            if chunk.contains(comp) {
                if comp == "Camera3d" && camera.is_none() {
                    camera = Some(Camera {
                        eye: translation.to_array(),
                        target: (translation + forward * 6.0).to_array(),
                        up: [0.0, 1.0, 0.0],
                        fovy_deg: 55.0,
                        znear: 0.1,
                        zfar: 400.0,
                    });
                } else {
                    ecs_hints.push(comp.to_string());
                    scripts.push(comp.to_string());
                }
            }
        }
        if chunk.contains("Camera3d") {
            continue;
        }
        if chunk.contains("PointLight") || chunk.contains("DirectionalLight") {
            let kind = if chunk.contains("DirectionalLight") {
                "directional"
            } else {
                "point"
            };
            let intensity = extract_yaml_scalar(chunk, "intensity:")
                .map(|v| if v > 100.0 { v * 0.005 } else { v })
                .unwrap_or(10.0)
                .max(0.1);
            let radius = extract_yaml_scalar(chunk, "range:").unwrap_or(14.0).max(1.0);
            let cast_shadows = chunk.contains("shadows_enabled: true");
            lights.push(PortedLight {
                name,
                kind,
                position: translation.to_array(),
                color: [1.0, 0.92, 0.80],
                intensity,
                radius,
                cast_shadows,
            });
            continue;
        }
        let (kind, material) = classify_kind_and_material(&name, &scripts.join(" "));
        let avg_scale = ((scale_v.x.abs() + scale_v.y.abs() + scale_v.z.abs()) / 3.0).clamp(0.1, 8.0);
        entities.push(PortedEntity {
            name,
            source_type: "Bevy.Entity".into(),
            kind,
            material,
            position: translation.to_array(),
            yaw,
            scale: avg_scale,
            scripts,
            mesh_hint: None,
        });
    }

    if entities.is_empty() && lights.is_empty() && camera.is_none() {
        return Err("no Bevy entities parsed from .scn.ron".into());
    }

    Ok(PortedScene {
        engine: PortEngine::Bevy,
        source_name: source_name.to_string(),
        entities,
        lights,
        camera,
        ecs_hints,
        warnings: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Text Scanning Helpers
// ---------------------------------------------------------------------------

fn extract_quoted_attr(haystack: &str, key: &str) -> Option<String> {
    let idx = haystack.find(key)?;
    let rest = haystack[idx + key.len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn extract_unquoted_or_quoted_attr(haystack: &str, key: &str) -> Option<String> {
    let idx = haystack.find(key)?;
    let rest = haystack[idx + key.len()..].trim_start();
    if let Some(after_q) = rest.strip_prefix('"') {
        let end = after_q.find('"')?;
        return Some(after_q[..end].to_string());
    }
    let token = rest.split_whitespace().next()?;
    Some(token.to_string())
}

fn extract_between<'a>(haystack: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = haystack.find(start)?;
    let rest = &haystack[i + start.len()..];
    let j = rest.find(end)?;
    Some(&rest[..j])
}

fn extract_paren_floats(val: &str, prefix: &str) -> Option<Vec<f32>> {
    let inner = extract_between(val, prefix, ")")?;
    let nums: Vec<f32> = inner
        .split(',')
        .filter_map(|s| s.trim().parse::<f32>().ok())
        .collect();
    Some(nums)
}

fn extract_unity_file_id(rest: &str) -> Option<String> {
    let idx = rest.find("fileID:")?;
    let after = rest[idx + "fileID:".len()..].trim_start();
    let id: String = after.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
    (!id.is_empty()).then_some(id)
}

fn parse_unity_vec3(rest: &str) -> Option<Vec3> {
    let x = extract_yaml_scalar(rest, "x:")?;
    let y = extract_yaml_scalar(rest, "y:")?;
    let z = extract_yaml_scalar(rest, "z:")?;
    Some(Vec3::new(x, y, z))
}

fn parse_unity_quat(rest: &str) -> Option<Quat> {
    let x = extract_yaml_scalar(rest, "x:")?;
    let y = extract_yaml_scalar(rest, "y:")?;
    let z = extract_yaml_scalar(rest, "z:")?;
    let w = extract_yaml_scalar(rest, "w:")?;
    Some(Quat::from_xyzw(x, y, z, w).normalize())
}

fn extract_yaml_scalar(rest: &str, key: &str) -> Option<f32> {
    let idx = rest.find(key)?;
    let after = rest[idx + key.len()..].trim_start();
    let token: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        .collect();
    token.parse().ok()
}

fn parse_named_xyz(inner: &str, fallback: Vec3) -> Vec3 {
    let mut v = fallback;
    for pair in inner.split(',') {
        if let Some((k, raw)) = pair.split_once('=') {
            if let Ok(val) = raw.trim().parse::<f32>() {
                match k.trim().to_ascii_uppercase().as_str() {
                    "X" => v.x = val,
                    "Y" => v.y = val,
                    "Z" => v.z = val,
                    _ => {}
                }
            }
        }
    }
    v
}

fn extract_ron_vec3(chunk: &str, key: &str) -> Option<Vec3> {
    let pat = format!("{key}:");
    let idx = chunk.find(&pat)?;
    let after = chunk[idx + pat.len()..].trim_start();
    let inner = extract_between(after, "(", ")")?;
    let nums = parse_ron_tuple_or_struct(inner);
    (nums.len() >= 3).then(|| Vec3::new(nums[0], nums[1], nums[2]))
}

fn extract_ron_quat(chunk: &str, key: &str) -> Option<Quat> {
    let pat = format!("{key}:");
    let idx = chunk.find(&pat)?;
    let after = chunk[idx + pat.len()..].trim_start();
    let inner = extract_between(after, "(", ")")?;
    let nums = parse_ron_tuple_or_struct(inner);
    (nums.len() >= 4).then(|| Quat::from_xyzw(nums[0], nums[1], nums[2], nums[3]).normalize())
}

fn parse_ron_tuple_or_struct(inner: &str) -> Vec<f32> {
    inner
        .split(',')
        .filter_map(|part| {
            let trimmed = part.trim();
            let val = trimmed.split(':').next_back().unwrap_or(trimmed).trim();
            val.parse::<f32>().ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_drm_game_packages() {
        for bad in ["game.unitypackage", "Level.umap", "Hero.uasset", "Data.pak"] {
            let err = PortedScene::from_path_or_source(Some(Path::new(bad)), None, None).unwrap_err();
            assert!(err.contains("refused"), "{err}");
        }
    }

    #[test]
    fn ports_godot_unity_unreal_and_bevy_with_exact_coordinate_conversions() {
        let godot = r#"[gd_scene format=3]
[ext_resource type="Script" path="res://scripts/spin_orb.gd" id="1_abc"]
[node name="World" type="Node3D"]
[node name="HeroCrystal" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 2.5, 1.0, -3.0)
script = ExtResource("1_abc")
[node name="MainCam" type="Camera3D" parent="."]
position = Vector3(0, 3, 9)
"#;
        let g = PortedScene::from_path_or_source(None, Some(godot), Some("godot")).unwrap();
        assert_eq!(g.entities.len(), 1);
        assert_eq!(g.entities[0].kind, "crystal");
        assert_eq!(g.entities[0].position, [2.5, 1.0, -3.0]);
        assert!(g.camera.is_some());

        let unity = r#"%YAML 1.1
--- !u!1 &100
GameObject:
  m_Name: GoldOrb
--- !u!4 &200
Transform:
  m_GameObject: {fileID: 100}
  m_LocalPosition: {x: 1.5, y: 2.0, z: 4.0}
  m_LocalRotation: {x: 0, y: 0.7071068, z: 0, w: 0.7071068}
  m_LocalScale: {x: 2, y: 2, z: 2}
  m_Father: {fileID: 0}
"#;
        let u = PortedScene::from_path_or_source(None, Some(unity), Some("unity")).unwrap();
        assert_eq!(u.entities.len(), 1);
        assert_eq!(u.entities[0].kind, "orb");
        // LH z=+4 -> RH z=-4; LH +90deg yaw -> RH -90deg yaw
        assert!((u.entities[0].position[2] + 4.0).abs() < 1e-4);
        assert!((u.entities[0].yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-3);

        let unreal = r#"Begin Actor Class=/Script/Engine.StaticMeshActor Name=Pillar_1
ActorLabel="MarbleTower"
StaticMesh=StaticMesh'/Game/Meshes/SM_Tower.SM_Tower'
Begin Object Name="StaticMeshComponent0"
RelativeLocation=(X=300.0,Y=-200.0,Z=150.0)
RelativeRotation=(Pitch=0.0,Yaw=90.0,Roll=0.0)
RelativeScale3D=(X=1.0,Y=1.0,Z=1.0)
End Object
End Actor
"#;
        let ue = PortedScene::from_path_or_source(None, Some(unreal), Some("unreal")).unwrap();
        assert_eq!(ue.entities.len(), 1);
        assert_eq!(ue.entities[0].kind, "tower");
        assert!((ue.entities[0].position[0] + 2.0).abs() < 1e-5);
        assert!((ue.entities[0].position[1] - 1.5).abs() < 1e-5);
        assert!((ue.entities[0].position[2] + 3.0).abs() < 1e-5);

        let bevy = r#"(
  entities: {
    1: (
      components: {
        "bevy_core::name::Name": (name: "EmberSpire"),
        "bevy_transform::components::transform::Transform": (
          translation: (-2.0, 0.5, 1.5),
          rotation: (0.0, 0.0, 0.0, 1.0),
          scale: (1.5, 1.5, 1.5),
        ),
        "Spin": (),
      }
    ),
  }
)"#;
        let b = PortedScene::from_path_or_source(None, Some(bevy), Some("bevy")).unwrap();
        assert_eq!(b.entities.len(), 1);
        assert_eq!(b.entities[0].kind, "spire");
        assert_eq!(b.entities[0].position, [-2.0, 0.5, 1.5]);

        let mut rt = ToolRuntime::new();
        let report = ue.ingest_into_runtime(&mut rt).unwrap();
        assert_eq!(report["entities_ported"], 1);
        assert_eq!(rt.world.size(), 1);
    }

    #[test]
    fn ports_point_lights_across_all_four_engines() {
        let g = PortedScene::from_path_or_source(
            None,
            Some("[gd_scene format=3]\n[node name=\"Torch\" type=\"OmniLight3D\"]\nposition = Vector3(1, 2, -3)\nlight_energy = 2.0\nomni_range = 9.0\nshadow_enabled = true\n"),
            Some("godot"),
        )
        .unwrap();
        assert_eq!(g.gpu_point_lights().len(), 1);
        assert_eq!(g.lights[0].position, [1.0, 2.0, -3.0]);
        assert!(g.lights[0].cast_shadows);

        let u = PortedScene::from_path_or_source(
            None,
            Some("%YAML 1.1\n--- !u!1 &10\nGameObject:\n  m_Name: Lamp\n--- !u!4 &20\nTransform:\n  m_GameObject: {fileID: 10}\n  m_LocalPosition: {x: 1, y: 2, z: 3}\n  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n  m_LocalScale: {x: 1, y: 1, z: 1}\n  m_Father: {fileID: 0}\n--- !u!108 &30\nLight:\n  m_GameObject: {fileID: 10}\n  m_Type: 2\n  m_Intensity: 2.5\n  m_Range: 11.0\n"),
            Some("unity"),
        )
        .unwrap();
        assert_eq!(u.gpu_point_lights().len(), 1);
        assert!((u.lights[0].position[2] + 3.0).abs() < 1e-4);

        let ue = PortedScene::from_path_or_source(
            None,
            Some("Begin Actor Class=/Script/Engine.PointLight Name=Brazier\nRelativeLocation=(X=200.0,Y=100.0,Z=300.0)\nIntensity=5000.0\nAttenuationRadius=1200.0\nLightColor=(B=64,G=180,R=255,A=255)\nEnd Actor\n"),
            Some("unreal"),
        )
        .unwrap();
        assert_eq!(ue.gpu_point_lights().len(), 1);
        assert!((ue.lights[0].position[0] - 1.0).abs() < 1e-5);
        assert!((ue.lights[0].position[1] - 3.0).abs() < 1e-5);
        assert!((ue.lights[0].position[2] + 2.0).abs() < 1e-5);
        assert!((ue.lights[0].radius - 12.0).abs() < 1e-5);

        let b = PortedScene::from_path_or_source(
            None,
            Some("(entities: { 1: (components: { \"bevy_pbr::light::PointLight\": (intensity: 1600.0, range: 15.0, shadows_enabled: true), \"bevy_transform::components::transform::Transform\": (translation: (0.0, 4.0, 2.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)) }) })"),
            Some("bevy"),
        )
        .unwrap();
        assert_eq!(b.gpu_point_lights().len(), 1);
        assert_eq!(b.lights[0].position, [0.0, 4.0, 2.0]);
        assert!(b.lights[0].cast_shadows);
    }
}
