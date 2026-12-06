//! Serialisable description of the chaos components of a scene.
//!
//! The unified scene format has no generic component storage (its fields are fixed and
//! hashed / snapshotted individually), so chaos components are stored in a scoped sidecar
//! document, `<scene>.chaos.json`, loaded by the player next to the scene file. The
//! document can also be produced and consumed by the agent tools.

use super::cloth::{Cloth, ClothConfig};
use super::destruct::DestructibleConfig;
use super::fields::Field;
use super::fracture::{FractureAsset, FractureParams};
use super::material::MaterialPreset;
use super::pool::Handle;
use super::scene::ChaosScene;
use super::soft::{SoftBody, SoftConfig};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const DOC_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum DestructibleSource {
    /// Authored at load time from parameters (deterministic).
    Params(FractureParams),
    /// A precomputed asset stored inline.
    Asset(Box<FractureAsset>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DestructibleDoc {
    pub name: String,
    pub source: DestructibleSource,
    pub position: [f32; 3],
    #[serde(default = "identity_quat")]
    pub rotation: [f32; 4],
    #[serde(default)]
    pub material: Option<MaterialPreset>,
    #[serde(default)]
    pub fall_level: Option<u8>,
}

fn identity_quat() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClothDoc {
    pub name: String,
    pub cols: usize,
    pub rows: usize,
    pub spacing: f32,
    pub origin: [f32; 3],
    pub u: [f32; 3],
    pub v: [f32; 3],
    pub mass_per_particle: f32,
    /// Pin the first row (`rows` index 0) in place.
    #[serde(default)]
    pub pin_first_row: bool,
    #[serde(default)]
    pub config: ClothConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftDoc {
    pub name: String,
    pub center: [f32; 3],
    pub half: [f32; 3],
    pub div: [usize; 3],
    pub density: f32,
    #[serde(default)]
    pub config: SoftConfig,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChaosSceneDoc {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub destructibles: Vec<DestructibleDoc>,
    #[serde(default)]
    pub cloths: Vec<ClothDoc>,
    #[serde(default)]
    pub softs: Vec<SoftDoc>,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default)]
pub struct InstantiateReport {
    pub destructibles: Vec<(String, Handle)>,
    pub cloths: Vec<(String, Handle)>,
    pub softs: Vec<(String, Handle)>,
    pub fields: Vec<Handle>,
}

impl ChaosSceneDoc {
    pub fn is_empty(&self) -> bool {
        self.destructibles.is_empty() && self.cloths.is_empty() && self.softs.is_empty() && self.fields.is_empty()
    }

    pub fn to_json(&self) -> Result<String, String> {
        let mut d = self.clone();
        d.version = DOC_VERSION;
        serde_json::to_string_pretty(&d).map_err(|e| e.to_string())
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let d: Self = serde_json::from_str(s).map_err(|e| format!("invalid chaos document: {e}"))?;
        if d.version != DOC_VERSION {
            return Err(format!("unsupported chaos document version {}", d.version));
        }
        Ok(d)
    }

    /// Sidecar path for a scene file: `scene.aether` -> `scene.chaos.json`.
    pub fn sidecar_path(scene_path: &std::path::Path) -> std::path::PathBuf {
        scene_path.with_extension("chaos.json")
    }

    /// Create every component in `scene`. Stops at the first failure and reports it.
    pub fn instantiate(&self, scene: &mut ChaosScene) -> Result<InstantiateReport, String> {
        let mut rep = InstantiateReport::default();
        for d in &self.destructibles {
            let asset = match &d.source {
                DestructibleSource::Params(p) => FractureAsset::author(p).map_err(|e| format!("{}: {e}", d.name))?,
                DestructibleSource::Asset(a) => {
                    a.validate().map_err(|e| format!("{}: {e}", d.name))?;
                    (**a).clone()
                }
            };
            let mut asset = asset;
            if let Some(m) = d.material {
                asset.material = m;
            }
            let cfg = DestructibleConfig {
                fall_level: d.fall_level,
                ..Default::default()
            };
            let h = scene
                .add_destructible(
                    Arc::new(asset),
                    Vec3::from_array(d.position),
                    Quat::from_array(d.rotation),
                    cfg,
                )
                .map_err(|e| format!("{}: {e}", d.name))?;
            rep.destructibles.push((d.name.clone(), h));
        }
        for c in &self.cloths {
            let mut cloth = Cloth::grid(
                c.cols,
                c.rows,
                c.spacing,
                Vec3::from_array(c.origin),
                Vec3::from_array(c.u),
                Vec3::from_array(c.v),
                c.mass_per_particle,
                c.config,
            )
            .map_err(|e| format!("{}: {e}", c.name))?;
            if c.pin_first_row {
                for i in 0..c.cols {
                    cloth.pin_in_place(i).map_err(|e| format!("{}: {e}", c.name))?;
                }
            }
            let h = scene.add_cloth(cloth).map_err(|e| format!("{}: {e}", c.name))?;
            rep.cloths.push((c.name.clone(), h));
        }
        for s in &self.softs {
            let body = SoftBody::lattice_box(
                Vec3::from_array(s.center),
                Vec3::from_array(s.half),
                s.div,
                s.density,
                s.config,
            )
            .map_err(|e| format!("{}: {e}", s.name))?;
            let h = scene.add_soft_body(body).map_err(|e| format!("{}: {e}", s.name))?;
            rep.softs.push((s.name.clone(), h));
        }
        for f in &self.fields {
            rep.fields.push(scene.add_field(*f).map_err(|e| e.to_string())?);
        }
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chaos::{ChaosConfig, FieldKind, FieldShape, Pattern};

    #[test]
    fn document_roundtrips_and_instantiates() {
        let doc = ChaosSceneDoc {
            version: DOC_VERSION,
            destructibles: vec![DestructibleDoc {
                name: "wall".into(),
                source: DestructibleSource::Params(FractureParams {
                    half_extents: [1.0, 1.0, 0.1],
                    pattern: Pattern::Brick { size: [0.4, 0.2, 0.2] },
                    ..Default::default()
                }),
                position: [0.0, 1.0, 0.0],
                rotation: identity_quat(),
                material: Some(MaterialPreset::Brick),
                fall_level: None,
            }],
            cloths: vec![ClothDoc {
                name: "flag".into(),
                cols: 10,
                rows: 8,
                spacing: 0.05,
                origin: [2.0, 3.0, 0.0],
                u: [1.0, 0.0, 0.0],
                v: [0.0, -1.0, 0.0],
                mass_per_particle: 0.01,
                pin_first_row: true,
                config: ClothConfig::default(),
            }],
            softs: vec![SoftDoc {
                name: "blob".into(),
                center: [0.0, 3.0, 2.0],
                half: [0.2, 0.2, 0.2],
                div: [3, 3, 3],
                density: 200.0,
                config: SoftConfig::default(),
            }],
            fields: vec![Field::new(
                FieldKind::Radial { strength: 3.0, impulse: false },
                FieldShape::Sphere { radius: 2.0 },
                Vec3::ZERO,
            )],
        };
        let json = doc.to_json().unwrap();
        let back = ChaosSceneDoc::from_json(&json).unwrap();
        let mut scene = ChaosScene::new(ChaosConfig::default());
        let rep = back.instantiate(&mut scene).unwrap();
        assert_eq!(rep.destructibles.len(), 1);
        assert_eq!(scene.cloth(rep.cloths[0].1).unwrap().particle_count(), 80);
        assert_eq!(scene.fields.len(), 1);
        assert!(ChaosSceneDoc::from_json("{\"version\":99}").is_err());
        assert!(ChaosSceneDoc::from_json("nonsense").is_err());
        let mut bad = back.clone();
        bad.cloths[0].cols = 1;
        assert!(bad.instantiate(&mut ChaosScene::new(ChaosConfig::default())).is_err());
    }
}
