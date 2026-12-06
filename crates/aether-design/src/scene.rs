//! Greybox scene document. `version: 1` is what `loadSceneDoc` accepts.

use std::collections::BTreeMap;

use aether_core::{GreyboxBrush, GreyboxShape};
use serde::{Deserialize, Serialize};

pub const SCENE_SCHEMA: &str = "aether.greybox.scene.v1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GreyboxScene {
    pub version: u32,
    pub schema: String,
    pub name: String,
    pub mood: String,
    pub seed: u64,
    pub camera: Camera,
    pub entities: Vec<SceneEntity>,
    pub brushes: Vec<GreyboxBrush>,
    pub layout: Vec<LayoutEntry>,
    pub openings: Vec<Opening>,
    pub points: Vec<WorldPoint>,
    pub materials: Vec<GreyMaterial>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hand: BTreeMap<String, HandEdit>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SceneEntity {
    pub name: String,
    pub prefab: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    pub position: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<PhysicsHint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PhysicsHint {
    pub radius: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LayoutEntry {
    pub id: String,
    pub kind: String,
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub crouch: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Opening {
    pub id: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WorldPoint {
    pub id: String,
    pub role: String,
    pub space: String,
    pub position: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GreyMaterial {
    pub name: String,
    pub role: String,
    pub color: [f32; 3],
    /// Checker period in meters. Brushes use `uv_scale` 1 so the grid is 1 m.
    pub checker_m: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct HandEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
}

pub fn palette() -> Vec<GreyMaterial> {
    vec![
        mat("greybox_floor", "floor", [0.72, 0.74, 0.76]),
        mat("greybox_wall", "wall", [0.55, 0.58, 0.62]),
        mat("greybox_cover", "cover", [0.77, 0.65, 0.45]),
        mat("greybox_ramp", "ramp", [0.49, 0.60, 0.47]),
        mat("greybox_stairs", "stairs", [0.44, 0.56, 0.75]),
        mat("greybox_spawn", "spawn", [0.24, 0.75, 0.43]),
        mat("greybox_threat", "threat", [0.83, 0.36, 0.36]),
        mat("greybox_objective", "objective", [0.88, 0.76, 0.35]),
        mat("greybox_landmark", "landmark", [0.48, 0.42, 0.71]),
    ]
}

fn mat(name: &str, role: &str, color: [f32; 3]) -> GreyMaterial {
    GreyMaterial {
        name: name.into(),
        role: role.into(),
        color,
        checker_m: 1.0,
    }
}

pub fn material_for(role: &str) -> &'static str {
    match role {
        "floor" => "greybox_floor",
        "wall" => "greybox_wall",
        "cover" => "greybox_cover",
        "ramp" => "greybox_ramp",
        "stairs" => "greybox_stairs",
        "spawn" => "greybox_spawn",
        "threat" => "greybox_threat",
        "objective" => "greybox_objective",
        "landmark" => "greybox_landmark",
        _ => "greybox_floor",
    }
}

pub fn brush_box(
    id: &str,
    min: [f32; 3],
    max: [f32; 3],
    role: &str,
    snap: f32,
) -> Option<GreyboxBrush> {
    let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    if size.iter().any(|v| !v.is_finite() || *v < 1.0e-3) {
        return None;
    }
    Some(GreyboxBrush {
        id: id.into(),
        shape: GreyboxShape::Box { size },
        position: [(min[0] + max[0]) * 0.5, min[1], (min[2] + max[2]) * 0.5],
        rotation_deg: [0.0, 0.0, 0.0],
        snap_grid: snap,
        uv_scale: 1.0,
        material: material_for(role).into(),
    })
}

/// World AABB of a box brush. Other shapes return none; clearance uses boxes.
pub fn box_bounds(brush: &GreyboxBrush) -> Option<([f32; 3], [f32; 3])> {
    let GreyboxShape::Box { size } = &brush.shape else {
        return None;
    };
    let p = brush.position;
    Some((
        [p[0] - size[0] * 0.5, p[1], p[2] - size[2] * 0.5],
        [p[0] + size[0] * 0.5, p[1] + size[1], p[2] + size[2] * 0.5],
    ))
}
