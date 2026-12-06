//! Skeletal jiggle: spring-driven secondary motion on animated bone chains.
//!
//! Strand particles stay in [`crate::motion::VerletChain`] and [`crate::hair_groom`].
//! Full-body XPBD cloth and ragdolls live on the chaos branch. This module is the
//! layer those do not cover: hair cards, ponytails, tails, ears, capes, straps and
//! soft tissue, solved on top of an animated pose.
//!
//! The step is allocation-free after [`JiggleSim::new`]. Errors are structured
//! (`AE-JIG-*`, severity, span, fix) so they can map onto `aether-diag` later
//! without taking that crate as a dependency.
//!
//! Authoring document: [`JiggleDocument`] (`schema` = [`SCHEMA`]). Presets cover
//! hair, tail, soft body, accessory, cape, ear and strap. Numeric ranges for the
//! editor live in [`EDITOR_PARAMS`].

use glam::{Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SCHEMA: &str = "aether.jiggle.v1";

/// shortcut: 32 chains per character, raise when a rig authors more
const MAX_CHAINS: usize = 32;
/// shortcut: 64 bones per chain, raise when a braid or cape needs a longer chain
const MAX_BONES: usize = 64;
/// shortcut: 32 colliders per character, raise when a body needs denser blockers
const MAX_COLLIDERS: usize = 32;
/// shortcut: 8 fixed steps per frame, raise if slow-motion must keep the full hitch
const MAX_STEPS: u32 = 8;
/// shortcut: 12 m/s particle speed, raise if cape tips need to move faster
const MAX_PARTICLE_SPEED: f32 = 12.0;

const DEFAULT_WEIGHT: f32 = 1.0;
const DEFAULT_LOD: f32 = 0.0;

pub const CODES: &[&str] = &[
    "AE-JIG-0001",
    "AE-JIG-0002",
    "AE-JIG-0003",
    "AE-JIG-0004",
    "AE-JIG-0005",
    "AE-JIG-0006",
    "AE-JIG-0007",
    "AE-JIG-0009",
    "AE-JIG-0010",
    "AE-JIG-0011",
    "AE-JIG-0012",
    "AE-JIG-0013",
    "AE-JIG-0014",
    "AE-JIG-0015",
    "AE-JIG-0016",
    "AE-JIG-0017",
];

/// Editor and agent ranges. Validation reads this table, so the UI and the
/// checker cannot drift.
pub const EDITOR_PARAMS: &[JiggleEditorParam] = &[
    JiggleEditorParam {
        field: "stiffness",
        min: 0.0,
        max: 1.0,
        default: 0.55,
        unit: "0-1",
    },
    JiggleEditorParam {
        field: "damping",
        min: 0.0,
        max: 80.0,
        default: 10.0,
        unit: "1/s",
    },
    JiggleEditorParam {
        field: "drag",
        min: 0.0,
        max: 40.0,
        default: 0.6,
        unit: "1/s",
    },
    JiggleEditorParam {
        field: "inertia",
        min: 0.0,
        max: 1.0,
        default: 0.75,
        unit: "0-1",
    },
    JiggleEditorParam {
        field: "gravity_scale",
        min: -2.0,
        max: 4.0,
        default: 1.0,
        unit: "x",
    },
    JiggleEditorParam {
        field: "angle_limit_deg",
        min: 0.0,
        max: 180.0,
        default: 35.0,
        unit: "deg",
    },
    JiggleEditorParam {
        field: "distance_slack",
        min: 0.0,
        max: 1.0,
        default: 0.01,
        unit: "ratio",
    },
    JiggleEditorParam {
        field: "rest_length",
        min: 0.0,
        max: 10.0,
        default: 0.0,
        unit: "m",
    },
    JiggleEditorParam {
        field: "weight",
        min: 0.0,
        max: 1.0,
        default: DEFAULT_WEIGHT,
        unit: "0-1",
    },
    JiggleEditorParam {
        field: "lod_distance",
        min: 0.0,
        max: 10_000.0,
        default: DEFAULT_LOD,
        unit: "m",
    },
    JiggleEditorParam {
        field: "fixed_dt",
        min: 1.0 / 480.0,
        max: 0.05,
        default: 1.0 / 60.0,
        unit: "s",
    },
    JiggleEditorParam {
        field: "substeps",
        min: 1.0,
        max: 16.0,
        default: 4.0,
        unit: "count",
    },
    JiggleEditorParam {
        field: "wind_variation",
        min: 0.0,
        max: 50.0,
        default: 0.0,
        unit: "m/s",
    },
    JiggleEditorParam {
        field: "teleport_distance",
        min: 0.05,
        max: 1_000.0,
        default: 1.5,
        unit: "m",
    },
    JiggleEditorParam {
        field: "max_speed",
        min: 0.5,
        max: 500.0,
        default: 24.0,
        unit: "m/s",
    },
    JiggleEditorParam {
        field: "gravity",
        min: -100.0,
        max: 100.0,
        default: -9.81,
        unit: "m/s^2",
    },
    JiggleEditorParam {
        field: "wind",
        min: -100.0,
        max: 100.0,
        default: 0.0,
        unit: "m/s",
    },
    JiggleEditorParam {
        field: "collider_radius",
        min: 1.0e-4,
        max: 10.0,
        default: 0.1,
        unit: "m",
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JiggleEditorParam {
    pub field: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JiggleSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct JiggleFix {
    pub kind: &'static str,
    pub args: Value,
    pub auto: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct JiggleDiagnostic {
    pub code: &'static str,
    pub severity: JiggleSeverity,
    pub message: String,
    pub span: Option<String>,
    pub fix: Option<JiggleFix>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct JiggleReport {
    pub ok: bool,
    pub diagnostics: Vec<JiggleDiagnostic>,
}

impl JiggleReport {
    fn from_diags(diagnostics: Vec<JiggleDiagnostic>) -> Self {
        let ok = !diagnostics
            .iter()
            .any(|d| d.severity == JiggleSeverity::Error);
        Self { ok, diagnostics }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JigglePreset {
    Hair,
    Tail,
    SoftBody,
    Accessory,
    Cape,
    Ear,
    Strap,
}

impl JigglePreset {
    pub const ALL: [Self; 7] = [
        Self::Hair,
        Self::Tail,
        Self::SoftBody,
        Self::Accessory,
        Self::Cape,
        Self::Ear,
        Self::Strap,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "hair" => Some(Self::Hair),
            "tail" => Some(Self::Tail),
            "soft_body" | "softbody" | "soft-body" => Some(Self::SoftBody),
            "accessory" | "accessories" => Some(Self::Accessory),
            "cape" => Some(Self::Cape),
            "ear" | "ears" => Some(Self::Ear),
            "strap" | "straps" => Some(Self::Strap),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hair => "hair",
            Self::Tail => "tail",
            Self::SoftBody => "soft_body",
            Self::Accessory => "accessory",
            Self::Cape => "cape",
            Self::Ear => "ear",
            Self::Strap => "strap",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JiggleBoneParams {
    pub stiffness: f32,
    pub damping: f32,
    pub drag: f32,
    pub inertia: f32,
    pub gravity_scale: f32,
    pub angle_limit_deg: f32,
    pub distance_slack: f32,
    /// 0 captures the length from the first animated pose.
    pub rest_length: f32,
}

impl JiggleBoneParams {
    pub fn from_preset(preset: JigglePreset) -> Self {
        let (stiffness, damping, drag, inertia, gravity_scale, angle_limit_deg, distance_slack) =
            match preset {
                JigglePreset::Hair => (0.22, 6.0, 1.2, 0.82, 1.0, 50.0, 0.02),
                JigglePreset::Tail => (0.35, 8.0, 0.8, 0.70, 1.0, 65.0, 0.03),
                JigglePreset::SoftBody => (0.72, 14.0, 0.4, 0.45, 0.35, 18.0, 0.08),
                JigglePreset::Accessory => (0.55, 10.0, 0.6, 0.75, 1.0, 35.0, 0.01),
                JigglePreset::Cape => (0.12, 5.0, 1.6, 0.90, 1.1, 80.0, 0.05),
                JigglePreset::Ear => (0.80, 16.0, 0.3, 0.35, 0.5, 22.0, 0.01),
                JigglePreset::Strap => (0.48, 11.0, 0.7, 0.60, 1.0, 28.0, 0.02),
            };
        Self {
            stiffness,
            damping,
            drag,
            inertia,
            gravity_scale,
            angle_limit_deg,
            distance_slack,
            rest_length: 0.0,
        }
    }
}

impl Default for JiggleBoneParams {
    fn default() -> Self {
        Self::from_preset(JigglePreset::Accessory)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleBoneOverride {
    #[serde(default)]
    pub stiffness: Option<f32>,
    #[serde(default)]
    pub damping: Option<f32>,
    #[serde(default)]
    pub drag: Option<f32>,
    #[serde(default)]
    pub inertia: Option<f32>,
    #[serde(default)]
    pub gravity_scale: Option<f32>,
    #[serde(default)]
    pub angle_limit_deg: Option<f32>,
    #[serde(default)]
    pub distance_slack: Option<f32>,
    #[serde(default)]
    pub rest_length: Option<f32>,
}

impl JiggleBoneOverride {
    fn apply(&self, params: &mut JiggleBoneParams) {
        if let Some(v) = self.stiffness {
            params.stiffness = v;
        }
        if let Some(v) = self.damping {
            params.damping = v;
        }
        if let Some(v) = self.drag {
            params.drag = v;
        }
        if let Some(v) = self.inertia {
            params.inertia = v;
        }
        if let Some(v) = self.gravity_scale {
            params.gravity_scale = v;
        }
        if let Some(v) = self.angle_limit_deg {
            params.angle_limit_deg = v;
        }
        if let Some(v) = self.distance_slack {
            params.distance_slack = v;
        }
        if let Some(v) = self.rest_length {
            params.rest_length = v;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JiggleChain {
    pub name: String,
    pub bones: Vec<usize>,
    pub weight: f32,
    pub lod_distance: f32,
    pub params: JiggleBoneParams,
    pub per_bone: Vec<JiggleBoneParams>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum JiggleCollider {
    Sphere {
        bone: usize,
        center: [f32; 3],
        radius: f32,
    },
    Capsule {
        bone: usize,
        a: [f32; 3],
        b: [f32; 3],
        radius: f32,
    },
    Plane {
        bone: usize,
        point: [f32; 3],
        normal: [f32; 3],
    },
}

fn default_link_stiffness() -> f32 {
    0.5
}

fn default_link_slack() -> f32 {
    0.02
}

fn default_link_start() -> usize {
    1
}

/// Cloth-strip cross constraint: bone `k` of `chain_a` keeps its rest distance to bone `k` of
/// `chain_b` (from `start`), so neighbouring strips of a cape, skirt or banner move together
/// instead of tearing apart. Rest distances are captured from the first animated pose.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleCrossLink {
    pub chain_a: usize,
    pub chain_b: usize,
    /// 0 = no coupling, 1 = rigid.
    #[serde(default = "default_link_stiffness")]
    pub stiffness: f32,
    /// Fraction the distance may stretch or shrink around the rest distance.
    #[serde(default = "default_link_slack")]
    pub slack: f32,
    /// First bone index along the chains that is linked (0 is the pinned root).
    #[serde(default = "default_link_start")]
    pub start: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleChainDocument {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub bones: Vec<usize>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub weight: Option<f32>,
    #[serde(default)]
    pub lod_distance: Option<f32>,
    #[serde(default)]
    pub stiffness: Option<f32>,
    #[serde(default)]
    pub damping: Option<f32>,
    #[serde(default)]
    pub drag: Option<f32>,
    #[serde(default)]
    pub inertia: Option<f32>,
    #[serde(default)]
    pub gravity_scale: Option<f32>,
    #[serde(default)]
    pub angle_limit_deg: Option<f32>,
    #[serde(default)]
    pub distance_slack: Option<f32>,
    #[serde(default)]
    pub rest_length: Option<f32>,
    #[serde(default)]
    pub per_bone: Option<Vec<JiggleBoneOverride>>,
}

impl JiggleChainDocument {
    fn overrides(&self) -> JiggleBoneOverride {
        JiggleBoneOverride {
            stiffness: self.stiffness,
            damping: self.damping,
            drag: self.drag,
            inertia: self.inertia,
            gravity_scale: self.gravity_scale,
            angle_limit_deg: self.angle_limit_deg,
            distance_slack: self.distance_slack,
            rest_length: self.rest_length,
        }
    }
}

/// JSON document agents author. Missing fields take the preset, then [`EDITOR_PARAMS`] defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleDocument {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub fixed_dt: Option<f32>,
    #[serde(default)]
    pub substeps: Option<u32>,
    #[serde(default)]
    pub gravity: Option<[f32; 3]>,
    #[serde(default)]
    pub wind: Option<[f32; 3]>,
    #[serde(default)]
    pub wind_variation: Option<f32>,
    #[serde(default)]
    pub teleport_distance: Option<f32>,
    #[serde(default)]
    pub max_speed: Option<f32>,
    #[serde(default)]
    pub chains: Vec<JiggleChainDocument>,
    #[serde(default)]
    pub colliders: Vec<JiggleCollider>,
    #[serde(default)]
    pub cross_links: Vec<JiggleCrossLink>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JiggleConfig {
    pub fixed_dt: f32,
    pub substeps: u32,
    pub gravity: [f32; 3],
    pub wind: [f32; 3],
    pub wind_variation: f32,
    pub teleport_distance: f32,
    pub max_speed: f32,
    pub chains: Vec<JiggleChain>,
    pub colliders: Vec<JiggleCollider>,
    #[serde(default)]
    pub cross_links: Vec<JiggleCrossLink>,
}

impl Default for JiggleConfig {
    fn default() -> Self {
        Self {
            fixed_dt: 1.0 / 60.0,
            substeps: 4,
            gravity: [0.0, -9.81, 0.0],
            wind: [0.0; 3],
            wind_variation: 0.0,
            teleport_distance: 1.5,
            max_speed: 24.0,
            chains: Vec::new(),
            colliders: Vec::new(),
            cross_links: Vec::new(),
        }
    }
}

impl JiggleConfig {
    pub fn from_json(text: &str) -> Result<Self, JiggleReport> {
        match serde_json::from_str::<JiggleDocument>(text) {
            Ok(doc) => doc.resolve(),
            Err(err) => Err(parse_report(&err)),
        }
    }

    pub fn to_json(&self) -> String {
        let chains: Vec<Value> = self
            .chains
            .iter()
            .map(|c| {
                json!({
                    "name": c.name,
                    "bones": c.bones,
                    "weight": c.weight,
                    "lod_distance": c.lod_distance,
                    "stiffness": c.params.stiffness,
                    "damping": c.params.damping,
                    "drag": c.params.drag,
                    "inertia": c.params.inertia,
                    "gravity_scale": c.params.gravity_scale,
                    "angle_limit_deg": c.params.angle_limit_deg,
                    "distance_slack": c.params.distance_slack,
                    "rest_length": c.params.rest_length,
                    "per_bone": c.per_bone.iter().map(bone_json).collect::<Vec<_>>(),
                })
            })
            .collect();
        let value = json!({
            "schema": SCHEMA,
            "fixed_dt": self.fixed_dt,
            "substeps": self.substeps,
            "gravity": self.gravity,
            "wind": self.wind,
            "wind_variation": self.wind_variation,
            "teleport_distance": self.teleport_distance,
            "max_speed": self.max_speed,
            "chains": chains,
            "colliders": self.colliders,
            "cross_links": self.cross_links,
        });
        serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn validate(&self) -> JiggleReport {
        let mut diags = Vec::new();
        check_range(
            &mut diags,
            "fixed_dt",
            "fixed_dt",
            self.fixed_dt,
            "AE-JIG-0014",
        );
        check_range(
            &mut diags,
            "substeps",
            "substeps",
            self.substeps as f32,
            "AE-JIG-0014",
        );
        check_vec3(
            &mut diags,
            "gravity",
            "gravity",
            self.gravity,
            "AE-JIG-0014",
        );
        check_vec3(&mut diags, "wind", "wind", self.wind, "AE-JIG-0014");
        check_range(
            &mut diags,
            "wind_variation",
            "wind_variation",
            self.wind_variation,
            "AE-JIG-0014",
        );
        check_range(
            &mut diags,
            "teleport_distance",
            "teleport_distance",
            self.teleport_distance,
            "AE-JIG-0014",
        );
        check_range(
            &mut diags,
            "max_speed",
            "max_speed",
            self.max_speed,
            "AE-JIG-0014",
        );
        if self.chains.is_empty() {
            diags.push(diag(
                "AE-JIG-0002",
                "jiggle config has no chains",
                Some("chains".into()),
                Some(fix("add_chain", json!({"min": 2}), false)),
            ));
        }
        if self.chains.len() > MAX_CHAINS {
            diags.push(limit_diag("chains", self.chains.len(), MAX_CHAINS));
        }
        if self.colliders.len() > MAX_COLLIDERS {
            diags.push(limit_diag("colliders", self.colliders.len(), MAX_COLLIDERS));
        }
        let mut seen = Vec::new();
        for (ci, chain) in self.chains.iter().enumerate() {
            let span = format!("chains[{ci}]");
            if chain.name.trim().is_empty() {
                diags.push(diag(
                    "AE-JIG-0006",
                    format!("{span} name is empty"),
                    Some(format!("{span}.name")),
                    Some(fix(
                        "set_name",
                        json!({"span": format!("{span}.name")}),
                        false,
                    )),
                ));
            }
            if chain.bones.len() < 2 {
                diags.push(diag(
                    "AE-JIG-0003",
                    format!("{span} needs a pinned root and at least one simulated bone"),
                    Some(format!("{span}.bones")),
                    Some(fix("extend_chain", json!({"min_bones": 2}), false)),
                ));
            }
            if chain.bones.len() > MAX_BONES {
                diags.push(limit_diag(
                    &format!("{span}.bones"),
                    chain.bones.len(),
                    MAX_BONES,
                ));
            }
            check_range(
                &mut diags,
                &format!("{span}.weight"),
                "weight",
                chain.weight,
                "AE-JIG-0005",
            );
            check_range(
                &mut diags,
                &format!("{span}.lod_distance"),
                "lod_distance",
                chain.lod_distance,
                "AE-JIG-0005",
            );
            check_bone(&mut diags, &format!("{span}.params"), &chain.params);
            if chain.per_bone.len() != chain.bones.len() {
                diags.push(diag(
                    "AE-JIG-0013",
                    format!(
                        "{span}.per_bone has {} entries for {} bones",
                        chain.per_bone.len(),
                        chain.bones.len()
                    ),
                    Some(format!("{span}.per_bone")),
                    Some(fix(
                        "resize_per_bone",
                        json!({"got": chain.per_bone.len(), "want": chain.bones.len()}),
                        false,
                    )),
                ));
            }
            for (k, bone) in chain.bones.iter().enumerate() {
                if seen.contains(bone) {
                    diags.push(diag(
                        "AE-JIG-0004",
                        format!("{span}.bones[{k}] duplicates bone {bone}"),
                        Some(format!("{span}.bones[{k}]")),
                        Some(fix("unique_bones", json!({"bone": bone}), false)),
                    ));
                } else {
                    seen.push(*bone);
                }
                if let Some(params) = chain.per_bone.get(k) {
                    check_bone(&mut diags, &format!("{span}.per_bone[{k}]"), params);
                }
            }
        }
        for (i, col) in self.colliders.iter().enumerate() {
            check_collider(&mut diags, i, col);
        }
        for (i, link) in self.cross_links.iter().enumerate() {
            let span = format!("cross_links[{i}]");
            let n = self.chains.len();
            if link.chain_a >= n || link.chain_b >= n || link.chain_a == link.chain_b {
                diags.push(diag(
                    "AE-JIG-0016",
                    format!(
                        "{span} needs two different chains below {n}, got {} and {}",
                        link.chain_a, link.chain_b
                    ),
                    Some(span.clone()),
                    Some(fix("set_link_chains", json!({"chains": n}), false)),
                ));
            }
            check_range(
                &mut diags,
                &format!("{span}.stiffness"),
                "stiffness",
                link.stiffness,
                "AE-JIG-0016",
            );
            if !link.slack.is_finite() || !(0.0..=1.0).contains(&link.slack) {
                diags.push(diag(
                    "AE-JIG-0016",
                    format!("{span}.slack {} is outside 0..=1", link.slack),
                    Some(format!("{span}.slack")),
                    Some(fix("set_link_slack", json!({"min": 0.0, "max": 1.0}), false)),
                ));
            }
        }
        if self.cross_links.len() > MAX_CHAINS * 2 {
            diags.push(limit_diag(
                "cross_links",
                self.cross_links.len(),
                MAX_CHAINS * 2,
            ));
        }
        JiggleReport::from_diags(diags)
    }

    pub fn validate_bone_count(&self, bone_count: usize) -> JiggleReport {
        let mut diags = Vec::new();
        for (ci, chain) in self.chains.iter().enumerate() {
            for (k, bone) in chain.bones.iter().enumerate() {
                if *bone >= bone_count {
                    diags.push(bone_oob(
                        format!("chains[{ci}].bones[{k}]"),
                        *bone,
                        bone_count,
                    ));
                }
            }
        }
        for (i, col) in self.colliders.iter().enumerate() {
            let bone = collider_bone(col);
            if bone >= bone_count {
                diags.push(bone_oob(format!("colliders[{i}].bone"), bone, bone_count));
            }
        }
        JiggleReport::from_diags(diags)
    }

    /// Chain order is the spring parent order and must match the skeleton.
    pub fn validate_hierarchy(&self, parents: &[Option<usize>]) -> JiggleReport {
        let mut diags = Vec::new();
        for (ci, chain) in self.chains.iter().enumerate() {
            for k in 1..chain.bones.len() {
                let bone = chain.bones[k];
                let expect = chain.bones[k - 1];
                let got = parents.get(bone).copied().flatten();
                if got != Some(expect) {
                    diags.push(diag(
                        "AE-JIG-0012",
                        format!(
                            "chains[{ci}].bones[{k}] parent is {got:?}, chain expects {expect}"
                        ),
                        Some(format!("chains[{ci}].bones[{k}]")),
                        Some(fix(
                            "parent_chain",
                            json!({"bone": bone, "parent": expect}),
                            false,
                        )),
                    ));
                }
            }
        }
        JiggleReport::from_diags(diags)
    }
}

impl JiggleDocument {
    pub fn resolve(&self) -> Result<JiggleConfig, JiggleReport> {
        let mut diags = Vec::new();
        if self.schema != SCHEMA {
            diags.push(diag(
                "AE-JIG-0001",
                format!("schema {:?} != {SCHEMA}", self.schema),
                Some("schema".into()),
                Some(fix("set_schema", json!({"schema": SCHEMA}), true)),
            ));
        }
        let mut cfg = JiggleConfig {
            fixed_dt: self.fixed_dt.unwrap_or(1.0 / 60.0),
            substeps: self.substeps.unwrap_or(4),
            gravity: self.gravity.unwrap_or([0.0, -9.81, 0.0]),
            wind: self.wind.unwrap_or([0.0; 3]),
            wind_variation: self.wind_variation.unwrap_or(0.0),
            teleport_distance: self.teleport_distance.unwrap_or(1.5),
            max_speed: self.max_speed.unwrap_or(24.0),
            chains: Vec::with_capacity(self.chains.len()),
            colliders: self.colliders.clone(),
            cross_links: self.cross_links.clone(),
        };
        for (ci, chain) in self.chains.iter().enumerate() {
            let mut params = JiggleBoneParams::default();
            if let Some(name) = &chain.preset {
                match JigglePreset::parse(name) {
                    Some(preset) => params = JiggleBoneParams::from_preset(preset),
                    None => diags.push(diag(
                        "AE-JIG-0009",
                        format!("chains[{ci}] unknown preset {name:?}"),
                        Some(format!("chains[{ci}].preset")),
                        Some(fix(
                            "set_preset",
                            json!({
                                "presets": JigglePreset::ALL.iter().map(|p| p.as_str()).collect::<Vec<_>>()
                            }),
                            false,
                        )),
                    )),
                }
            }
            chain.overrides().apply(&mut params);
            let mut per_bone = Vec::with_capacity(chain.bones.len());
            if let Some(overrides) = &chain.per_bone {
                if overrides.len() != chain.bones.len() {
                    diags.push(diag(
                        "AE-JIG-0013",
                        format!(
                            "chains[{ci}].per_bone has {} entries for {} bones",
                            overrides.len(),
                            chain.bones.len()
                        ),
                        Some(format!("chains[{ci}].per_bone")),
                        Some(fix(
                            "resize_per_bone",
                            json!({"got": overrides.len(), "want": chain.bones.len()}),
                            false,
                        )),
                    ));
                }
                for (k, _) in chain.bones.iter().enumerate() {
                    let mut p = params;
                    if let Some(over) = overrides.get(k) {
                        over.apply(&mut p);
                    }
                    per_bone.push(p);
                }
            } else {
                per_bone.resize(chain.bones.len(), params);
            }
            cfg.chains.push(JiggleChain {
                name: chain.name.clone(),
                bones: chain.bones.clone(),
                weight: chain.weight.unwrap_or(DEFAULT_WEIGHT),
                lod_distance: chain.lod_distance.unwrap_or(DEFAULT_LOD),
                params,
                per_bone,
            });
        }
        diags.extend(cfg.validate().diagnostics);
        let report = JiggleReport::from_diags(diags);
        if report.ok {
            Ok(cfg)
        } else {
            Err(report)
        }
    }
}

pub fn authoring_schema_json() -> String {
    serde_json::to_string_pretty(&schemars::schema_for!(JiggleDocument))
        .unwrap_or_else(|_| "{}".into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoneWorld {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl BoneWorld {
    pub fn is_finite(self) -> bool {
        self.translation.is_finite()
            && self.rotation.x.is_finite()
            && self.rotation.y.is_finite()
            && self.rotation.z.is_finite()
            && self.rotation.w.is_finite()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct JiggleStep<'a> {
    pub animated: &'a [BoneWorld],
    pub dt: f32,
    pub character_velocity: Vec3,
    pub viewer_distance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Advanced,
    Reset,
    LodDisabled,
    IgnoredDt,
    BadPose,
    BoneCount,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JiggleDebugPrim {
    Line { a: Vec3, b: Vec3 },
    Sphere { center: Vec3, radius: f32 },
    Capsule { a: Vec3, b: Vec3, radius: f32 },
    Plane { point: Vec3, normal: Vec3 },
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    pos: Vec3,
    prev: Vec3,
    prev_anim: Vec3,
    rest: f32,
    rest_override: f32,
    stiffness: f32,
    damping: f32,
    drag: f32,
    inertia: f32,
    gravity_scale: f32,
    angle_limit: f32,
    distance_slack: f32,
    /// Per-substep constants for the current substep length (see `prepare_frame`).
    damp_k: f32,
    drag_k: f32,
    stiff_k: f32,
    cos_limit: f32,
}

#[derive(Clone, Debug)]
struct ChainRt {
    bones: Vec<usize>,
    first: usize,
    weight: f32,
    lod_distance: f32,
}

#[derive(Clone, Copy, Debug)]
enum ColKind {
    Sphere { center: Vec3, radius: f32 },
    Capsule { a: Vec3, b: Vec3, radius: f32 },
    Plane { point: Vec3, normal: Vec3 },
}

#[derive(Clone, Copy, Debug)]
struct Col {
    bone: usize,
    kind: ColKind,
}

#[derive(Clone, Debug)]
struct LinkRt {
    a: usize,
    b: usize,
    stiffness: f32,
    slack: f32,
    start: usize,
    /// Offset of this link's rest distances in `JiggleSim::link_rest`.
    rest_off: usize,
    count: usize,
}

#[derive(Clone, Debug)]
pub struct JiggleSim {
    cfg: JiggleConfig,
    chains: Vec<ChainRt>,
    links: Vec<LinkRt>,
    link_rest: Vec<f32>,
    link_rest_ready: bool,
    particles: Vec<Particle>,
    colliders: Vec<Col>,
    lod: Vec<bool>,
    driven: Vec<bool>,
    world_rot: Vec<Quat>,
    blended: Vec<Vec3>,
    accum: f64,
    time: f32,
    ready: bool,
    /// Substep length the particle constants were computed for.
    cache_h: f32,
    /// Direction of each bone from its parent in the animated pose, per particle slot.
    anim_dir: Vec<Vec3>,
    /// Wind sampled for each particle slot at the start of the fixed step.
    wind_cache: Vec<Vec3>,
}

impl JiggleSim {
    pub fn new(cfg: JiggleConfig) -> Result<Self, JiggleReport> {
        let report = cfg.validate();
        if !report.ok {
            return Err(report);
        }
        let mut particles = Vec::new();
        let mut chains = Vec::with_capacity(cfg.chains.len());
        let mut max_bone = 0usize;
        for chain in &cfg.chains {
            let first = particles.len();
            for (k, params) in chain.per_bone.iter().enumerate() {
                max_bone = max_bone.max(chain.bones[k]);
                particles.push(Particle {
                    pos: Vec3::ZERO,
                    prev: Vec3::ZERO,
                    prev_anim: Vec3::ZERO,
                    rest: 0.0,
                    rest_override: params.rest_length,
                    stiffness: params.stiffness,
                    damping: params.damping,
                    drag: params.drag,
                    inertia: params.inertia,
                    gravity_scale: params.gravity_scale,
                    angle_limit: params.angle_limit_deg.to_radians(),
                    distance_slack: params.distance_slack,
                    damp_k: 0.0,
                    drag_k: 0.0,
                    stiff_k: 0.0,
                    cos_limit: params.angle_limit_deg.to_radians().cos(),
                });
            }
            chains.push(ChainRt {
                bones: chain.bones.clone(),
                first,
                weight: chain.weight,
                lod_distance: chain.lod_distance,
            });
        }
        let mut links = Vec::with_capacity(cfg.cross_links.len());
        let mut link_total = 0usize;
        for l in &cfg.cross_links {
            let na = chains[l.chain_a].bones.len();
            let nb = chains[l.chain_b].bones.len();
            let count = na.min(nb).saturating_sub(l.start);
            links.push(LinkRt {
                a: l.chain_a,
                b: l.chain_b,
                stiffness: l.stiffness.clamp(0.0, 1.0),
                slack: l.slack.clamp(0.0, 1.0),
                start: l.start,
                rest_off: link_total,
                count,
            });
            link_total += count;
        }
        let slots = max_bone + 1;
        let colliders = cfg
            .colliders
            .iter()
            .copied()
            .map(Col::from_authored)
            .collect();
        let particles_len = particles.len();
        Ok(Self {
            lod: vec![false; chains.len()],
            driven: vec![false; slots],
            world_rot: vec![Quat::IDENTITY; slots],
            blended: vec![Vec3::ZERO; slots],
            chains,
            links,
            link_rest: vec![0.0; link_total],
            link_rest_ready: false,
            particles,
            colliders,
            cfg,
            accum: 0.0,
            time: 0.0,
            ready: false,
            cache_h: f32::NAN,
            anim_dir: vec![Vec3::NEG_Y; particles_len],
            wind_cache: vec![Vec3::ZERO; particles_len],
        })
    }

    pub fn config(&self) -> &JiggleConfig {
        &self.cfg
    }

    pub fn set_wind(&mut self, wind: [f32; 3], variation: f32) {
        self.cfg.wind = wind;
        self.cfg.wind_variation = variation;
    }

    /// Forget the simulated state: the next [`Self::step`] snaps every chain to the animated
    /// pose (teleports, respawns, scene loads).
    pub fn reset(&mut self) {
        self.ready = false;
        self.accum = 0.0;
    }

    /// Seconds of simulated time the chains have advanced.
    pub fn elapsed(&self) -> f32 {
        self.time
    }

    /// True once the first step has captured the rest lengths.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn bone_position(&self, chain: usize, index: usize) -> Option<Vec3> {
        let chain = self.chains.get(chain)?;
        let bone = *chain.bones.get(index)?;
        self.blended.get(bone).copied()
    }

    pub fn rest_length(&self, chain: usize, index: usize) -> Option<f32> {
        let chain = self.chains.get(chain)?;
        self.particles.get(chain.first + index).map(|p| p.rest)
    }

    /// Advance secondary motion. Does not allocate.
    pub fn step(&mut self, input: &JiggleStep<'_>) -> StepStatus {
        let animated = input.animated;
        if !input.dt.is_finite() || input.dt <= 0.0 {
            return StepStatus::IgnoredDt;
        }
        if !input.character_velocity.is_finite() || !input.viewer_distance.is_finite() {
            return StepStatus::BadPose;
        }
        if animated.iter().any(|b| !b.is_finite()) {
            return StepStatus::BadPose;
        }
        if self
            .chains
            .iter()
            .any(|c| c.bones.iter().any(|b| *b >= animated.len()))
        {
            return StepStatus::BoneCount;
        }
        if !self.ready {
            self.snap_all(animated);
            self.ready = true;
            self.accum = 0.0;
            return StepStatus::Reset;
        }
        let speed = input.character_velocity.length();
        if speed > self.cfg.max_speed || self.root_jumped(animated) {
            self.snap_all(animated);
            return StepStatus::Reset;
        }
        let mut any_live = false;
        for ci in 0..self.chains.len() {
            let limit = self.chains[ci].lod_distance;
            let off = limit > 0.0 && input.viewer_distance > limit;
            self.lod[ci] = off;
            any_live |= !off;
        }
        if !any_live {
            self.snap_all(animated);
            self.accum = 0.0;
            return StepStatus::LodDisabled;
        }
        self.accum += f64::from(input.dt);
        let fixed = f64::from(self.cfg.fixed_dt);
        let mut n = 0u32;
        while self.accum + 1.0e-9 >= fixed && n < MAX_STEPS {
            self.accum -= fixed;
            self.fixed_step(animated);
            n += 1;
        }
        if n == MAX_STEPS {
            self.accum = 0.0;
        }
        self.finalize(animated);
        StepStatus::Advanced
    }

    pub fn copy_blended_positions(&self, animated: &[BoneWorld], out: &mut [Vec3]) -> bool {
        if out.len() < animated.len() {
            return false;
        }
        for (i, bone) in animated.iter().enumerate() {
            out[i] = if i < self.driven.len() && self.driven[i] {
                self.blended[i]
            } else {
                bone.translation
            };
        }
        true
    }

    pub fn copy_world_rotations(&self, animated: &[BoneWorld], out: &mut [Quat]) -> bool {
        if out.len() < animated.len() {
            return false;
        }
        for (i, bone) in animated.iter().enumerate() {
            out[i] = if i < self.driven.len() && self.driven[i] {
                self.world_rot[i]
            } else {
                bone.rotation
            };
        }
        true
    }

    /// Local rotations for skinning. Chain order must be the skeleton parent order.
    /// Bones this sim does not drive are left untouched.
    pub fn write_local_rotations(
        &self,
        animated: &[BoneWorld],
        parents: &[Option<usize>],
        out: &mut [Quat],
    ) -> bool {
        if out.len() < animated.len() || parents.len() < animated.len() {
            return false;
        }
        for i in 0..animated.len() {
            if i >= self.driven.len() || !self.driven[i] {
                continue;
            }
            let parent_rot = match parents[i] {
                Some(p) if p < self.driven.len() && self.driven[p] => self.world_rot[p],
                Some(p) if p < animated.len() => animated[p].rotation,
                _ => Quat::IDENTITY,
            };
            out[i] = parent_rot.inverse() * self.world_rot[i];
        }
        true
    }

    pub fn push_debug(&self, animated: &[BoneWorld], out: &mut Vec<JiggleDebugPrim>) {
        out.clear();
        for chain in &self.chains {
            for w in chain.bones.windows(2) {
                let (a, b) = (w[0], w[1]);
                if a < self.blended.len() && b < self.blended.len() {
                    out.push(JiggleDebugPrim::Line {
                        a: self.blended[a],
                        b: self.blended[b],
                    });
                }
            }
        }
        for link in &self.links {
            for i in 0..link.count {
                let k = link.start + i;
                let (ba, bb) = (self.chains[link.a].bones[k], self.chains[link.b].bones[k]);
                if ba < self.blended.len() && bb < self.blended.len() {
                    out.push(JiggleDebugPrim::Line {
                        a: self.blended[ba],
                        b: self.blended[bb],
                    });
                }
            }
        }
        for col in &self.colliders {
            if col.bone >= animated.len() {
                continue;
            }
            let bone = animated[col.bone];
            match col.kind {
                ColKind::Sphere { center, radius } => out.push(JiggleDebugPrim::Sphere {
                    center: bone.translation + bone.rotation * center,
                    radius,
                }),
                ColKind::Capsule { a, b, radius } => out.push(JiggleDebugPrim::Capsule {
                    a: bone.translation + bone.rotation * a,
                    b: bone.translation + bone.rotation * b,
                    radius,
                }),
                ColKind::Plane { point, normal } => out.push(JiggleDebugPrim::Plane {
                    point: bone.translation + bone.rotation * point,
                    normal: (bone.rotation * normal).normalize_or_zero(),
                }),
            }
        }
    }

    fn root_jumped(&self, animated: &[BoneWorld]) -> bool {
        let limit = self.cfg.teleport_distance;
        self.chains.iter().any(|c| {
            let now = animated[c.bones[0]].translation;
            now.distance(self.particles[c.first].prev_anim) > limit
        })
    }

    fn snap_all(&mut self, animated: &[BoneWorld]) {
        for ci in 0..self.chains.len() {
            self.snap_chain(ci, animated);
        }
        if !self.link_rest_ready {
            self.capture_link_rests();
            self.link_rest_ready = true;
        }
        self.finalize(animated);
    }

    fn capture_link_rests(&mut self) {
        for li in 0..self.links.len() {
            let l = &self.links[li];
            let (fa, fb) = (self.chains[l.a].first, self.chains[l.b].first);
            for i in 0..l.count {
                let k = l.start + i;
                self.link_rest[l.rest_off + i] = self.particles[fa + k]
                    .pos
                    .distance(self.particles[fb + k].pos)
                    .max(1.0e-4);
            }
        }
    }

    /// Pull linked strip particles toward their rest spacing, then restore the chain lengths.
    fn solve_links(&mut self, animated: &[BoneWorld]) {
        for li in 0..self.links.len() {
            let (a, b, stiffness, slack, start, rest_off, count) = {
                let l = &self.links[li];
                (l.a, l.b, l.stiffness, l.slack, l.start, l.rest_off, l.count)
            };
            if self.lod[a] || self.lod[b] || stiffness <= 0.0 {
                continue;
            }
            let (fa, fb) = (self.chains[a].first, self.chains[b].first);
            for i in 0..count {
                let k = start + i;
                let rest = self.link_rest[rest_off + i];
                let delta = self.particles[fb + k].pos - self.particles[fa + k].pos;
                let dist = delta.length().max(1.0e-6);
                let target = dist.clamp(rest * (1.0 - slack), rest * (1.0 + slack));
                let corr = delta / dist * ((dist - target) * 0.5 * stiffness);
                self.particles[fa + k].pos += corr;
                self.particles[fb + k].pos -= corr;
            }
            for ci in [a, b] {
                let first = self.chains[ci].first;
                for k in start.max(1)..self.chains[ci].bones.len() {
                    let bone = self.chains[ci].bones[k];
                    let parent = self.chains[ci].bones[k - 1];
                    self.project_one(
                        first,
                        k,
                        animated[bone].translation,
                        animated[parent].translation,
                    );
                }
            }
        }
    }

    fn snap_chain(&mut self, ci: usize, animated: &[BoneWorld]) {
        let n = self.chains[ci].bones.len();
        let first = self.chains[ci].first;
        for k in 0..n {
            let b = self.chains[ci].bones[k];
            let pos = animated[b].translation;
            let parent = if k == 0 {
                pos
            } else {
                animated[self.chains[ci].bones[k - 1]].translation
            };
            let p = &mut self.particles[first + k];
            p.pos = pos;
            p.prev = pos;
            p.prev_anim = pos;
            if k > 0 && p.rest <= 0.0 {
                p.rest = if p.rest_override > 0.0 {
                    p.rest_override
                } else {
                    pos.distance(parent).max(1.0e-4)
                };
            }
        }
    }

    fn fixed_step(&mut self, animated: &[BoneWorld]) {
        self.apply_inertia(animated);
        let sub = self.cfg.substeps.max(1);
        let h = self.cfg.fixed_dt / sub as f32;
        self.prepare_frame(animated, h);
        for _ in 0..sub {
            self.substep(animated, h);
            self.time += h;
        }
        self.store_prev_anim(animated);
    }

    /// Everything the substeps would otherwise recompute: the exponentials of the per-particle
    /// constants (only when the substep length changes), the animated bone directions and the
    /// wind at each particle (the animated pose is the same across a fixed step's substeps).
    fn prepare_frame(&mut self, animated: &[BoneWorld], h: f32) {
        if self.cache_h != h {
            for p in &mut self.particles {
                p.damp_k = (-p.damping * h).exp();
                p.drag_k = (1.0 - (-p.drag * h).exp()).clamp(0.0, 1.0);
                p.stiff_k = (1.0 - (-p.stiffness * 60.0 * h).exp()).clamp(0.0, 1.0);
            }
            self.cache_h = h;
        }
        let wind = Vec3::from_array(self.cfg.wind);
        let variation = self.cfg.wind_variation;
        for ci in 0..self.chains.len() {
            let first = self.chains[ci].first;
            for k in 1..self.chains[ci].bones.len() {
                let b = self.chains[ci].bones[k];
                let parent_b = self.chains[ci].bones[k - 1];
                self.anim_dir[first + k] = unit_or(
                    animated[b].translation - animated[parent_b].translation,
                    Vec3::NEG_Y,
                );
                self.wind_cache[first + k] = sample_wind(wind, variation, self.time, first + k);
            }
        }
    }

    fn apply_inertia(&mut self, animated: &[BoneWorld]) {
        for ci in 0..self.chains.len() {
            if self.lod[ci] {
                continue;
            }
            let n = self.chains[ci].bones.len();
            let first = self.chains[ci].first;
            for k in 0..n {
                let b = self.chains[ci].bones[k];
                let anim = animated[b].translation;
                let p = &mut self.particles[first + k];
                let follow = 1.0 - p.inertia;
                let delta = (anim - p.prev_anim) * follow;
                p.pos += delta;
                p.prev += delta;
            }
        }
    }

    fn substep(&mut self, animated: &[BoneWorld], h: f32) {
        let gravity = Vec3::from_array(self.cfg.gravity);
        let has_col = !self.colliders.is_empty();
        for ci in 0..self.chains.len() {
            if self.lod[ci] {
                self.snap_chain(ci, animated);
                continue;
            }
            let n = self.chains[ci].bones.len();
            let first = self.chains[ci].first;
            let root_b = self.chains[ci].bones[0];
            let root_pos = animated[root_b].translation;
            {
                let p = &mut self.particles[first];
                p.pos = root_pos;
                p.prev = root_pos;
            }
            for k in 1..n {
                let b = self.chains[ci].bones[k];
                let parent_b = self.chains[ci].bones[k - 1];
                let anim_pos = animated[b].translation;
                let anim_parent = animated[parent_b].translation;
                let wind_i = self.wind_cache[first + k];
                let anim_dir = self.anim_dir[first + k];
                let parent_pos = self.particles[first + k - 1].pos;
                {
                    let p = &mut self.particles[first + k];
                    let mut vel = p.pos - p.prev;
                    vel *= p.damp_k;
                    // `vel` is the displacement per substep, so accelerations scale with h*h and
                    // the wind (a velocity in m/s) with h
                    vel += gravity * p.gravity_scale * (h * h);
                    vel = vel.lerp(wind_i * h, p.drag_k);
                    let sp = vel.length();
                    let max_step = MAX_PARTICLE_SPEED * h;
                    if sp > max_step {
                        vel *= max_step / sp;
                    }
                    p.prev = p.pos;
                    p.pos += vel;
                    let target = parent_pos + anim_dir * p.rest.max(1.0e-4);
                    p.pos = p.pos.lerp(target, p.stiff_k);
                }
                self.project_one(first, k, anim_pos, anim_parent);
                if has_col {
                    self.collide_one(first + k, animated);
                    self.project_one(first, k, anim_pos, anim_parent);
                    self.collide_one(first + k, animated);
                }
            }
        }
        if !self.links.is_empty() {
            self.solve_links(animated);
        }
    }

    fn project_one(&mut self, first: usize, k: usize, anim_pos: Vec3, anim_parent: Vec3) {
        let axis_n = self.anim_dir[first + k];
        let parent_pos = self.particles[first + k - 1].pos;
        let p = &mut self.particles[first + k];
        let rest = p.rest.max(1.0e-4);
        let slack = p.distance_slack.clamp(0.0, 1.0);
        let delta = p.pos - parent_pos;
        let dist = delta.length().max(1.0e-6);
        let target_l = dist.clamp(rest * (1.0 - slack), rest * (1.0 + slack));
        let mut dir = delta / dist;
        if (anim_pos - anim_parent).length_squared() > 1.0e-8 {
            dir = clamp_cone_n(dir, axis_n, p.angle_limit, p.cos_limit);
        }
        p.pos = parent_pos + dir * target_l;
    }

    fn collide_one(&mut self, pi: usize, animated: &[BoneWorld]) {
        for ci in 0..self.colliders.len() {
            let col = self.colliders[ci];
            if col.bone >= animated.len() {
                continue;
            }
            let bone = animated[col.bone];
            let pos = self.particles[pi].pos;
            let Some((surface, normal)) = push_out(col.kind, bone, pos) else {
                continue;
            };
            let p = &mut self.particles[pi];
            let v = p.pos - p.prev;
            p.pos = surface;
            let vn = v.dot(normal);
            let v2 = if vn < 0.0 { v - normal * vn } else { v };
            p.prev = p.pos - v2;
        }
    }

    fn store_prev_anim(&mut self, animated: &[BoneWorld]) {
        for ci in 0..self.chains.len() {
            let n = self.chains[ci].bones.len();
            let first = self.chains[ci].first;
            for k in 0..n {
                let b = self.chains[ci].bones[k];
                self.particles[first + k].prev_anim = animated[b].translation;
            }
        }
    }

    fn finalize(&mut self, animated: &[BoneWorld]) {
        self.driven.fill(false);
        for ci in 0..self.chains.len() {
            let w = if self.lod[ci] {
                0.0
            } else {
                self.chains[ci].weight.clamp(0.0, 1.0)
            };
            let n = self.chains[ci].bones.len();
            let first = self.chains[ci].first;
            for k in 0..n {
                let b = self.chains[ci].bones[k];
                let anim = animated[b].translation;
                let sim = self.particles[first + k].pos;
                self.blended[b] = anim.lerp(sim, w);
                self.driven[b] = true;
            }
            for k in 0..n.saturating_sub(1) {
                let b = self.chains[ci].bones[k];
                let c = self.chains[ci].bones[k + 1];
                let swing = swing_between(
                    animated[c].translation - animated[b].translation,
                    self.blended[c] - self.blended[b],
                );
                self.world_rot[b] = (swing * animated[b].rotation).normalize();
            }
            if n >= 2 {
                let tip = self.chains[ci].bones[n - 1];
                let parent = self.chains[ci].bones[n - 2];
                let swing =
                    self.world_rot[parent] * animated[parent].rotation.normalize().inverse();
                self.world_rot[tip] = (swing * animated[tip].rotation).normalize();
            }
        }
    }
}

pub fn demo_config() -> Result<JiggleConfig, JiggleReport> {
    JiggleConfig::from_json(include_str!("../../../scenes/jiggle_demo.json"))
}

pub fn demo_pose_into(time: f32, out: &mut [BoneWorld]) {
    let sway = (time * 2.2).sin() * 0.1;
    let root = Vec3::new(sway, 1.55, 0.0);
    let dir = Vec3::new(0.04 * (time * 1.3).sin(), -0.98, 0.18).normalize();
    let len = 0.075;
    for (i, bone) in out.iter_mut().enumerate() {
        bone.translation = root + dir * (i as f32 * len);
        bone.rotation = Quat::IDENTITY;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemoSample {
    pub tip: [f32; 3],
    pub root: [f32; 3],
    pub max_segment_error: f32,
    pub finite: bool,
}

pub fn simulate_demo(frames: u32) -> Result<DemoSample, JiggleReport> {
    let cfg = demo_config()?;
    let bones = cfg.chains.first().map(|c| c.bones.len()).unwrap_or(0);
    let mut sim = JiggleSim::new(cfg)?;
    let mut pose = vec![BoneWorld::default(); bones];
    let mut sample = DemoSample {
        tip: [0.0; 3],
        root: [0.0; 3],
        max_segment_error: 0.0,
        finite: true,
    };
    let mut prev_root = Vec3::ZERO;
    for frame in 0..frames {
        let dt = sim.config().fixed_dt;
        demo_pose_into(frame as f32 * dt, &mut pose);
        let root = pose.first().map(|b| b.translation).unwrap_or(Vec3::ZERO);
        let velocity = if frame == 0 || dt <= 0.0 {
            Vec3::ZERO
        } else {
            (root - prev_root) / dt
        };
        prev_root = root;
        sim.step(&JiggleStep {
            animated: &pose,
            dt,
            character_velocity: velocity,
            viewer_distance: 2.0,
        });
        sample.root = root.to_array();
        if bones > 0 {
            if let Some(tip) = sim.bone_position(0, bones - 1) {
                sample.tip = tip.to_array();
                sample.finite = sample.finite && tip.is_finite();
            }
        }
        for k in 1..bones {
            let (Some(a), Some(b), Some(rest)) = (
                sim.bone_position(0, k - 1),
                sim.bone_position(0, k),
                sim.rest_length(0, k),
            ) else {
                continue;
            };
            sample.finite = sample.finite && a.is_finite() && b.is_finite();
            sample.max_segment_error = sample.max_segment_error.max((a.distance(b) - rest).abs());
        }
    }
    Ok(sample)
}

/// One-diagnostic error report, for callers (components, tools) that fail before a document
/// exists. `code` must be one of [`CODES`].
pub fn error_report(code: &'static str, message: impl Into<String>, span: Option<String>) -> JiggleReport {
    JiggleReport::from_diags(vec![diag(code, message, span, None)])
}

fn bone_json(p: &JiggleBoneParams) -> Value {
    json!({
        "stiffness": p.stiffness,
        "damping": p.damping,
        "drag": p.drag,
        "inertia": p.inertia,
        "gravity_scale": p.gravity_scale,
        "angle_limit_deg": p.angle_limit_deg,
        "distance_slack": p.distance_slack,
        "rest_length": p.rest_length,
    })
}

fn range_of(field: &str) -> (f32, f32) {
    EDITOR_PARAMS
        .iter()
        .find(|p| p.field == field)
        .map(|p| (p.min, p.max))
        .unwrap_or((f32::MIN, f32::MAX))
}

fn diag(
    code: &'static str,
    message: impl Into<String>,
    span: Option<String>,
    fix: Option<JiggleFix>,
) -> JiggleDiagnostic {
    debug_assert!(CODES.contains(&code), "{code} is not registered");
    JiggleDiagnostic {
        code,
        severity: JiggleSeverity::Error,
        message: message.into(),
        span,
        fix,
    }
}

fn fix(kind: &'static str, args: Value, auto: bool) -> JiggleFix {
    JiggleFix { kind, args, auto }
}

fn parse_report(err: &serde_json::Error) -> JiggleReport {
    JiggleReport {
        ok: false,
        diagnostics: vec![diag(
            "AE-JIG-0010",
            format!("json parse error at {}:{}: {err}", err.line(), err.column()),
            Some(format!("{}:{}", err.line(), err.column())),
            Some(fix(
                "fix_json",
                json!({"line": err.line(), "column": err.column()}),
                false,
            )),
        )],
    }
}

fn check_range(
    diags: &mut Vec<JiggleDiagnostic>,
    span: &str,
    field: &str,
    value: f32,
    code: &'static str,
) {
    let (min, max) = range_of(field);
    if !value.is_finite() || value < min || value > max {
        diags.push(diag(
            code,
            format!("{span} {field}={value} is outside [{min}, {max}]"),
            Some(span.to_string()),
            Some(fix(
                "clamp",
                json!({"field": field, "min": min, "max": max}),
                true,
            )),
        ));
    }
}

fn check_vec3(
    diags: &mut Vec<JiggleDiagnostic>,
    span: &str,
    field: &str,
    value: [f32; 3],
    code: &'static str,
) {
    for (axis, component) in ["x", "y", "z"].into_iter().zip(value) {
        check_range(diags, &format!("{span}.{axis}"), field, component, code);
    }
}

fn check_bone(diags: &mut Vec<JiggleDiagnostic>, span: &str, params: &JiggleBoneParams) {
    check_range(
        diags,
        &format!("{span}.stiffness"),
        "stiffness",
        params.stiffness,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.damping"),
        "damping",
        params.damping,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.drag"),
        "drag",
        params.drag,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.inertia"),
        "inertia",
        params.inertia,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.gravity_scale"),
        "gravity_scale",
        params.gravity_scale,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.angle_limit_deg"),
        "angle_limit_deg",
        params.angle_limit_deg,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.distance_slack"),
        "distance_slack",
        params.distance_slack,
        "AE-JIG-0005",
    );
    check_range(
        diags,
        &format!("{span}.rest_length"),
        "rest_length",
        params.rest_length,
        "AE-JIG-0005",
    );
}

fn check_collider(diags: &mut Vec<JiggleDiagnostic>, index: usize, col: &JiggleCollider) {
    let span = format!("colliders[{index}]");
    let (radius, points) = match col {
        JiggleCollider::Sphere { center, radius, .. } => (*radius, vec![*center]),
        JiggleCollider::Capsule { a, b, radius, .. } => (*radius, vec![*a, *b]),
        JiggleCollider::Plane { point, normal, .. } => {
            if Vec3::from_array(*normal).length_squared() < 1.0e-8 {
                diags.push(diag(
                    "AE-JIG-0007",
                    format!("{span}.normal is zero"),
                    Some(format!("{span}.normal")),
                    Some(fix("set_normal", json!({"normal": [0.0, 1.0, 0.0]}), true)),
                ));
            }
            for (axis, component) in ["x", "y", "z"].into_iter().zip(*normal) {
                if !component.is_finite() {
                    diags.push(diag(
                        "AE-JIG-0007",
                        format!("{span}.normal.{axis} is not finite"),
                        Some(format!("{span}.normal.{axis}")),
                        None,
                    ));
                }
            }
            (1.0, vec![*point])
        }
    };
    if !matches!(col, JiggleCollider::Plane { .. }) {
        check_range(
            diags,
            &format!("{span}.radius"),
            "collider_radius",
            radius,
            "AE-JIG-0007",
        );
    }
    for (pi, point) in points.iter().enumerate() {
        for (axis, component) in ["x", "y", "z"].into_iter().zip(*point) {
            if !component.is_finite() {
                diags.push(diag(
                    "AE-JIG-0007",
                    format!("{span} point {pi} {axis} is not finite"),
                    Some(span.to_string()),
                    None,
                ));
            }
        }
    }
}

fn limit_diag(span: &str, got: usize, max: usize) -> JiggleDiagnostic {
    diag(
        "AE-JIG-0011",
        format!("{span} has {got} entries; max is {max}"),
        Some(span.to_string()),
        Some(fix("shrink", json!({"max": max}), false)),
    )
}

fn bone_oob(span: String, bone: usize, bone_count: usize) -> JiggleDiagnostic {
    diag(
        "AE-JIG-0015",
        format!("{span} bone {bone} is outside a skeleton of {bone_count}"),
        Some(span),
        Some(fix(
            "remap_bone",
            json!({"bone": bone, "bone_count": bone_count}),
            false,
        )),
    )
}

fn collider_bone(col: &JiggleCollider) -> usize {
    match col {
        JiggleCollider::Sphere { bone, .. }
        | JiggleCollider::Capsule { bone, .. }
        | JiggleCollider::Plane { bone, .. } => *bone,
    }
}

impl Col {
    fn from_authored(col: JiggleCollider) -> Self {
        match col {
            JiggleCollider::Sphere {
                bone,
                center,
                radius,
            } => Self {
                bone,
                kind: ColKind::Sphere {
                    center: Vec3::from_array(center),
                    radius,
                },
            },
            JiggleCollider::Capsule { bone, a, b, radius } => Self {
                bone,
                kind: ColKind::Capsule {
                    a: Vec3::from_array(a),
                    b: Vec3::from_array(b),
                    radius,
                },
            },
            JiggleCollider::Plane {
                bone,
                point,
                normal,
            } => Self {
                bone,
                kind: ColKind::Plane {
                    point: Vec3::from_array(point),
                    normal: Vec3::from_array(normal),
                },
            },
        }
    }
}

fn sample_wind(base: Vec3, variation: f32, time: f32, index: usize) -> Vec3 {
    if variation == 0.0 {
        return base;
    }
    let s = index as f32;
    base + Vec3::new(
        (time * 3.1 + s * 1.7).sin(),
        (time * 2.3 + s * 0.9).sin(),
        (time * 2.7 + s * 1.3).cos(),
    ) * variation
}

fn unit_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let len = v.length();
    if len > 1.0e-6 {
        v / len
    } else {
        fallback
    }
}

/// Clamp `dir` into the cone around the unit `axis_n`; `min_dot` is the limit's cosine.
fn clamp_cone_n(dir: Vec3, axis_n: Vec3, limit_rad: f32, min_dot: f32) -> Vec3 {
    let dir_n = unit_or(dir, axis_n);
    if limit_rad >= std::f32::consts::PI - 1.0e-4 {
        return dir_n;
    }
    if limit_rad <= 1.0e-4 {
        return axis_n;
    }
    let d = dir_n.dot(axis_n).clamp(-1.0, 1.0);
    if d >= min_dot {
        return dir_n;
    }
    let mut tangent = dir_n - axis_n * d;
    if tangent.length_squared() < 1.0e-8 {
        tangent = axis_n.cross(Vec3::Y);
        if tangent.length_squared() < 1.0e-8 {
            tangent = Vec3::X;
        }
    }
    let sin_l = (1.0 - min_dot * min_dot).max(0.0).sqrt();
    (axis_n * min_dot + tangent.normalize() * sin_l).normalize()
}

fn swing_between(from: Vec3, to: Vec3) -> Quat {
    let fl = from.length();
    let tl = to.length();
    if fl < 1.0e-6 || tl < 1.0e-6 {
        return Quat::IDENTITY;
    }
    let a = from / fl;
    let b = to / tl;
    let d = a.dot(b).clamp(-1.0, 1.0);
    if d > 0.999_9 {
        return Quat::IDENTITY;
    }
    if d < -0.999_9 {
        let mut axis = a.cross(Vec3::Y);
        if axis.length_squared() < 1.0e-6 {
            axis = Vec3::X;
        }
        return Quat::from_axis_angle(axis.normalize(), std::f32::consts::PI);
    }
    Quat::from_rotation_arc(a, b)
}

fn push_out(kind: ColKind, bone: BoneWorld, pos: Vec3) -> Option<(Vec3, Vec3)> {
    match kind {
        ColKind::Sphere { center, radius } => {
            let center = bone.translation + bone.rotation * center;
            let d = pos - center;
            let dist = d.length();
            if dist < radius {
                let n = unit_or(d, Vec3::Y);
                Some((center + n * radius, n))
            } else {
                None
            }
        }
        ColKind::Capsule { a, b, radius } => {
            let a = bone.translation + bone.rotation * a;
            let b = bone.translation + bone.rotation * b;
            let ab = b - a;
            let ab_len2 = ab.length_squared();
            let t = if ab_len2 < 1.0e-8 {
                0.0
            } else {
                ((pos - a).dot(ab) / ab_len2).clamp(0.0, 1.0)
            };
            let closest = a + ab * t;
            let d = pos - closest;
            let dist = d.length();
            if dist < radius {
                let n = unit_or(d, Vec3::Y);
                Some((closest + n * radius, n))
            } else {
                None
            }
        }
        ColKind::Plane { point, normal } => {
            let point = bone.translation + bone.rotation * point;
            let normal = (bone.rotation * normal).normalize_or_zero();
            if normal.length_squared() < 1.0e-8 {
                return None;
            }
            let signed = (pos - point).dot(normal);
            if signed < 0.0 {
                Some((pos - normal * signed, normal))
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> JiggleBoneParams {
        JiggleBoneParams {
            stiffness: 0.15,
            damping: 4.0,
            drag: 0.0,
            inertia: 0.8,
            gravity_scale: 1.0,
            angle_limit_deg: 90.0,
            distance_slack: 0.0,
            rest_length: 0.0,
        }
    }

    fn chain_sim(
        n: usize,
        bone_params: JiggleBoneParams,
        colliders: Vec<JiggleCollider>,
    ) -> JiggleSim {
        JiggleSim::new(JiggleConfig {
            wind_variation: 0.0,
            colliders,
            chains: vec![JiggleChain {
                name: "c".into(),
                bones: (0..n).collect(),
                weight: 1.0,
                lod_distance: 0.0,
                per_bone: vec![bone_params; n],
                params: bone_params,
            }],
            ..JiggleConfig::default()
        })
        .unwrap()
    }

    fn pose_along(root: Vec3, dir: Vec3, n: usize, len: f32) -> Vec<BoneWorld> {
        let dir = unit_or(dir, Vec3::NEG_Y);
        (0..n)
            .map(|i| BoneWorld {
                translation: root + dir * (i as f32 * len),
                rotation: Quat::IDENTITY,
            })
            .collect()
    }

    fn step(
        sim: &mut JiggleSim,
        pose: &[BoneWorld],
        dt: f32,
        velocity: Vec3,
        viewer: f32,
    ) -> StepStatus {
        sim.step(&JiggleStep {
            animated: pose,
            dt,
            character_velocity: velocity,
            viewer_distance: viewer,
        })
    }

    fn pos_bits(sim: &JiggleSim) -> Vec<u32> {
        sim.particles
            .iter()
            .flat_map(|p| [p.pos.x.to_bits(), p.pos.y.to_bits(), p.pos.z.to_bits()])
            .collect()
    }

    fn codes(report: &JiggleReport) -> Vec<&'static str> {
        report.diagnostics.iter().map(|d| d.code).collect()
    }

    #[test]
    fn codes_are_registered_and_unique() {
        let mut sorted = CODES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), CODES.len());
        let accessory = JiggleBoneParams::from_preset(JigglePreset::Accessory);
        let spec = EDITOR_PARAMS
            .iter()
            .find(|p| p.field == "stiffness")
            .unwrap();
        assert!((spec.default - accessory.stiffness).abs() < 1e-6);
    }

    #[test]
    fn presets_cover_hair_tail_soft_and_accessories() {
        let hair = JiggleBoneParams::from_preset(JigglePreset::Hair);
        let tail = JiggleBoneParams::from_preset(JigglePreset::Tail);
        let soft = JiggleBoneParams::from_preset(JigglePreset::SoftBody);
        let accessory = JiggleBoneParams::from_preset(JigglePreset::Accessory);
        let cape = JiggleBoneParams::from_preset(JigglePreset::Cape);
        let ear = JiggleBoneParams::from_preset(JigglePreset::Ear);
        let strap = JiggleBoneParams::from_preset(JigglePreset::Strap);
        assert!(hair.stiffness < ear.stiffness);
        assert!(hair.angle_limit_deg > ear.angle_limit_deg);
        assert!(soft.gravity_scale < hair.gravity_scale);
        assert!(cape.drag > accessory.drag);
        assert!(tail.angle_limit_deg > strap.angle_limit_deg);
        assert!(JigglePreset::parse("soft-body") == Some(JigglePreset::SoftBody));
        assert!(JigglePreset::parse("nope").is_none());
    }

    #[test]
    fn demo_json_resolves_presets_and_round_trips() {
        let cfg = demo_config().unwrap();
        assert_eq!(cfg.chains.len(), 1);
        assert_eq!(cfg.chains[0].name, "ponytail");
        assert!((cfg.chains[0].per_bone[0].stiffness - 0.22).abs() < 1e-6);
        assert!((cfg.chains[0].per_bone[5].stiffness - 0.08).abs() < 1e-6);
        assert!((cfg.chains[0].per_bone[5].angle_limit_deg - 70.0).abs() < 1e-6);
        assert!((cfg.chains[0].per_bone[0].angle_limit_deg - 50.0).abs() < 1e-6);
        assert_eq!(cfg.colliders.len(), 3);
        let again = JiggleConfig::from_json(&cfg.to_json()).unwrap();
        assert_eq!(again.chains.len(), cfg.chains.len());
        assert!(
            (again.chains[0].per_bone[5].stiffness - cfg.chains[0].per_bone[5].stiffness).abs()
                < 1e-5
        );
        assert!((again.fixed_dt - cfg.fixed_dt).abs() < 1e-6);
        assert!(authoring_schema_json().contains("chains"));
        let hierarchy =
            cfg.validate_hierarchy(&[None, Some(0), Some(1), Some(2), Some(3), Some(4)]);
        assert!(hierarchy.ok);
        let broken = cfg.validate_hierarchy(&[None, Some(0), Some(0), Some(2), Some(3), Some(4)]);
        assert!(codes(&broken).contains(&"AE-JIG-0012"));
        assert!(!cfg.validate_bone_count(3).ok);
        assert!(codes(&cfg.validate_bone_count(3)).contains(&"AE-JIG-0015"));
    }

    #[test]
    fn validation_reports_structured_codes() {
        let cases = [
            (
                r#"{"schema":"nope","chains":[{"name":"a","bones":[0,1]}]}"#,
                "AE-JIG-0001",
            ),
            (r#"{"schema":"aether.jiggle.v1"}"#, "AE-JIG-0002"),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"a","bones":[0]}]}"#,
                "AE-JIG-0003",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"a","bones":[1,1]}]}"#,
                "AE-JIG-0004",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"a","bones":[0,1],"stiffness":2}]}"#,
                "AE-JIG-0005",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"","bones":[0,1]}]}"#,
                "AE-JIG-0006",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"a","bones":[0,1]}],"colliders":[{"kind":"sphere","bone":0,"center":[0,0,0],"radius":0}]}"#,
                "AE-JIG-0007",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"a","bones":[0,1],"preset":"nope"}]}"#,
                "AE-JIG-0009",
            ),
            ("{", "AE-JIG-0010"),
            (
                r#"{"schema":"aether.jiggle.v1","nope":1,"chains":[{"name":"a","bones":[0,1]}]}"#,
                "AE-JIG-0010",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","chains":[{"name":"a","bones":[0,1],"per_bone":[{}]}]}"#,
                "AE-JIG-0013",
            ),
            (
                r#"{"schema":"aether.jiggle.v1","substeps":0,"chains":[{"name":"a","bones":[0,1]}]}"#,
                "AE-JIG-0014",
            ),
        ];
        for (json, code) in cases {
            let err = JiggleConfig::from_json(json).unwrap_err();
            assert!(codes(&err).contains(&code), "{json} -> {:?}", codes(&err));
            assert!(err.diagnostics.iter().all(|d| CODES.contains(&d.code)));
            assert!(err
                .diagnostics
                .iter()
                .all(|d| d.severity == JiggleSeverity::Error));
        }
        let mut doc = JiggleDocument {
            schema: SCHEMA.into(),
            fixed_dt: None,
            substeps: None,
            gravity: None,
            wind: None,
            wind_variation: None,
            teleport_distance: None,
            max_speed: None,
            chains: Vec::new(),
            colliders: Vec::new(),
            cross_links: Vec::new(),
        };
        for i in 0..MAX_CHAINS + 1 {
            doc.chains.push(JiggleChainDocument {
                name: format!("c{i}"),
                bones: vec![i * 2, i * 2 + 1],
                preset: None,
                weight: None,
                lod_distance: None,
                stiffness: None,
                damping: None,
                drag: None,
                inertia: None,
                gravity_scale: None,
                angle_limit_deg: None,
                distance_slack: None,
                rest_length: None,
                per_bone: None,
            });
        }
        let err = doc.resolve().unwrap_err();
        assert!(codes(&err).contains(&"AE-JIG-0011"));
    }

    #[test]
    fn stable_under_large_dt_and_high_speed_and_resets() {
        let mut bone_params = params();
        bone_params.inertia = 1.0;
        bone_params.distance_slack = 0.05;
        bone_params.angle_limit_deg = 80.0;
        let mut sim = chain_sim(5, bone_params, Vec::new());
        sim.cfg.teleport_distance = 1_000.0;
        sim.cfg.max_speed = 1_000.0;
        let mut pose = pose_along(Vec3::new(0.0, 1.2, 0.0), Vec3::NEG_Y, 5, 0.15);
        assert_eq!(
            step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0),
            StepStatus::Reset
        );
        for frame in 0..40 {
            let x = (frame as f32 * 1.7).sin() * 0.4;
            pose = pose_along(Vec3::new(x, 1.2, 0.0), Vec3::NEG_Y, 5, 0.15);
            let status = step(&mut sim, &pose, 0.5, Vec3::new(3.0, 0.0, 0.0), 0.0);
            assert_ne!(status, StepStatus::BadPose);
            let root = pose[0].translation;
            for p in &sim.particles {
                assert!(p.pos.is_finite(), "non-finite particle");
                assert!(p.pos.distance(root) < 3.0, "exploded to {}", p.pos);
            }
        }
        step(&mut sim, &pose, 100.0, Vec3::ZERO, 0.0);
        assert!(sim.particles.iter().all(|p| p.pos.is_finite()));

        let mut sim = chain_sim(4, params(), Vec::new());
        let pose = pose_along(Vec3::ZERO, Vec3::NEG_Y, 4, 0.2);
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let moved = pose_along(Vec3::new(0.15, 0.0, 0.0), Vec3::NEG_Y, 4, 0.2);
        step(&mut sim, &moved, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let lag = sim.bone_position(0, 3).unwrap();
        assert!(
            lag.x < moved[3].translation.x - 0.02,
            "expected a bend before the speed reset"
        );
        let status = step(
            &mut sim,
            &moved,
            1.0 / 60.0,
            Vec3::new(100.0, 0.0, 0.0),
            0.0,
        );
        assert_eq!(status, StepStatus::Reset);
        let tip = sim.bone_position(0, 3).unwrap();
        assert!(tip.distance(moved[3].translation) < 1.0e-3);

        let mut sim = chain_sim(4, params(), Vec::new());
        let pose = pose_along(Vec3::ZERO, Vec3::NEG_Y, 4, 0.2);
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let far = pose_along(Vec3::new(0.0, 0.0, 50.0), Vec3::NEG_Y, 4, 0.2);
        let status = step(&mut sim, &far, 1.0 / 60.0, Vec3::ZERO, 0.0);
        assert_eq!(status, StepStatus::Reset);
        let tip = sim.bone_position(0, 3).unwrap();
        assert!(tip.distance(far[3].translation) < 1.0e-3);
        assert_eq!(
            step(&mut sim, &far, f32::NAN, Vec3::ZERO, 0.0),
            StepStatus::IgnoredDt
        );
    }

    #[test]
    fn deterministic_and_framerate_independent() {
        let run = |steps: &[(f32, f32)]| -> Vec<u32> {
            let mut bone_params = params();
            bone_params.inertia = 0.7;
            let mut sim = chain_sim(5, bone_params, Vec::new());
            sim.cfg.wind = [1.5, 0.2, -0.4];
            sim.cfg.wind_variation = 0.35;
            let pose = pose_along(Vec3::new(0.0, 1.0, 0.0), Vec3::NEG_Y, 5, 0.12);
            let dt0 = sim.cfg.fixed_dt;
            step(&mut sim, &pose, dt0, Vec3::ZERO, 0.0);
            for &(dt, x) in steps {
                let pose = pose_along(Vec3::new(x, 1.0, 0.0), Vec3::NEG_Y, 5, 0.12);
                step(&mut sim, &pose, dt, Vec3::new(0.2, 0.0, 0.0), 0.0);
            }
            pos_bits(&sim)
        };
        let dt = 1.0 / 60.0;
        let seq = [(dt, 0.02), (dt, 0.05), (dt, 0.01)];
        assert_eq!(run(&seq), run(&seq));

        let mut a = chain_sim(4, params(), Vec::new());
        let mut b = chain_sim(4, params(), Vec::new());
        a.cfg.wind_variation = 0.4;
        b.cfg.wind_variation = 0.4;
        a.cfg.wind = [1.0, 0.0, 0.2];
        b.cfg.wind = [1.0, 0.0, 0.2];
        let pose = pose_along(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.1, -1.0, 0.0), 4, 0.18);
        let dt = a.cfg.fixed_dt;
        step(&mut a, &pose, dt, Vec3::ZERO, 0.0);
        step(&mut b, &pose, dt, Vec3::ZERO, 0.0);
        step(&mut a, &pose, dt * 2.0, Vec3::ZERO, 0.0);
        step(&mut b, &pose, dt, Vec3::ZERO, 0.0);
        step(&mut b, &pose, dt, Vec3::ZERO, 0.0);
        assert_eq!(pos_bits(&a), pos_bits(&b));
    }

    #[test]
    fn colliders_and_limits_hold() {
        let mut loose = params();
        loose.stiffness = 0.0;
        loose.inertia = 0.0;
        loose.distance_slack = 0.5;
        loose.angle_limit_deg = 180.0;
        let sphere = vec![JiggleCollider::Sphere {
            bone: 0,
            center: [0.0, 0.0, 0.0],
            radius: 0.3,
        }];
        let mut sim = chain_sim(3, loose, sphere);
        let pose = pose_along(Vec3::ZERO, Vec3::NEG_Y, 3, 0.2);
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        for _ in 0..20 {
            step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        }
        for k in 1..3 {
            let p = sim.particles[k].pos;
            assert!(
                p.distance(Vec3::ZERO) >= 0.3 - 1.0e-3,
                "sphere penetration {p}"
            );
        }

        let capsule = vec![JiggleCollider::Capsule {
            bone: 0,
            a: [0.0, -0.05, 0.0],
            b: [0.0, -0.7, 0.0],
            radius: 0.2,
        }];
        let mut sim = chain_sim(3, loose, capsule);
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        for _ in 0..20 {
            step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        }
        for k in 1..3 {
            let p = sim.particles[k].pos;
            let closest_y = p.y.clamp(-0.7, -0.05);
            let closest = Vec3::new(0.0, closest_y, 0.0);
            assert!(
                p.distance(closest) >= 0.2 - 1.0e-3,
                "capsule penetration {p}"
            );
        }

        let plane = vec![JiggleCollider::Plane {
            bone: 0,
            point: [0.0, -0.25, 0.0],
            normal: [0.0, 1.0, 0.0],
        }];
        let mut sim = chain_sim(4, loose, plane);
        let pose = pose_along(Vec3::ZERO, Vec3::NEG_Y, 4, 0.2);
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        for _ in 0..20 {
            step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        }
        for p in &sim.particles {
            assert!(p.pos.y >= -0.25 - 1.0e-3, "plane penetration {}", p.pos);
        }

        let mut limited = params();
        limited.stiffness = 0.0;
        limited.inertia = 0.0;
        limited.drag = 0.0;
        limited.distance_slack = 0.0;
        limited.angle_limit_deg = 20.0;
        let mut sim = chain_sim(4, limited, Vec::new());
        let up = pose_along(Vec3::ZERO, Vec3::Y, 4, 0.2);
        step(&mut sim, &up, 1.0 / 60.0, Vec3::ZERO, 0.0);
        for _ in 0..30 {
            step(&mut sim, &up, 1.0 / 60.0, Vec3::ZERO, 0.0);
            for k in 1..4 {
                let dir = unit_or(sim.particles[k].pos - sim.particles[k - 1].pos, Vec3::Y);
                let min_dot = 20.0_f32.to_radians().cos() - 1.0e-3;
                assert!(dir.dot(Vec3::Y) >= min_dot, "angle limit broken {}", dir);
                let len = sim.particles[k].pos.distance(sim.particles[k - 1].pos);
                assert!((len - 0.2).abs() < 1.0e-3, "distance limit broken {len}");
            }
        }
    }

    #[test]
    fn inertia_weight_lod_rotation_and_no_alloc() {
        let mut follow = params();
        follow.inertia = 0.0;
        follow.stiffness = 0.0;
        let mut lag = params();
        lag.inertia = 1.0;
        lag.stiffness = 0.0;
        let mut sim_follow = chain_sim(4, follow, Vec::new());
        let mut sim_lag = chain_sim(4, lag, Vec::new());
        let pose = pose_along(Vec3::ZERO, Vec3::NEG_Y, 4, 0.2);
        step(&mut sim_follow, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        step(&mut sim_lag, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let moved = pose_along(Vec3::new(0.25, 0.0, 0.0), Vec3::NEG_Y, 4, 0.2);
        step(&mut sim_follow, &moved, 1.0 / 60.0, Vec3::ZERO, 0.0);
        step(&mut sim_lag, &moved, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let follow_tip = sim_follow.bone_position(0, 3).unwrap();
        let lag_tip = sim_lag.bone_position(0, 3).unwrap();
        assert!(
            (follow_tip.x - 0.25).abs() < 0.02,
            "zero inertia should track, {follow_tip}"
        );
        assert!(
            lag_tip.x + 0.02 < follow_tip.x,
            "full inertia should lag, {lag_tip} vs {follow_tip}"
        );

        let mut bone_params = params();
        bone_params.inertia = 1.0;
        let cfg = JiggleConfig {
            chains: vec![JiggleChain {
                name: "c".into(),
                bones: vec![0, 1, 2, 3],
                weight: 0.0,
                lod_distance: 0.0,
                per_bone: vec![bone_params; 4],
                params: bone_params,
            }],
            ..JiggleConfig::default()
        };
        let mut sim = JiggleSim::new(cfg).unwrap();
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        step(&mut sim, &moved, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let mut blended = vec![Vec3::ZERO; 4];
        assert!(sim.copy_blended_positions(&moved, &mut blended));
        for (i, bone) in moved.iter().enumerate() {
            assert!(blended[i].distance(bone.translation) < 1.0e-5);
        }

        let cfg = JiggleConfig {
            chains: vec![JiggleChain {
                name: "c".into(),
                bones: vec![0, 1, 2, 3],
                weight: 1.0,
                lod_distance: 2.0,
                per_bone: vec![bone_params; 4],
                params: bone_params,
            }],
            ..JiggleConfig::default()
        };
        let mut sim = JiggleSim::new(cfg).unwrap();
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let status = step(&mut sim, &moved, 1.0 / 60.0, Vec3::ZERO, 10.0);
        assert_eq!(status, StepStatus::LodDisabled);
        assert!(
            sim.bone_position(0, 3)
                .unwrap()
                .distance(moved[3].translation)
                < 1.0e-4
        );

        let mut bone_params = params();
        bone_params.inertia = 1.0;
        bone_params.stiffness = 0.0;
        bone_params.distance_slack = 0.0;
        let mut sim = chain_sim(4, bone_params, Vec::new());
        step(&mut sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
        step(&mut sim, &moved, 1.0 / 60.0, Vec3::ZERO, 0.0);
        let mut world_rot = vec![Quat::IDENTITY; 4];
        let mut local = vec![Quat::IDENTITY; 4];
        let parents = [None, Some(0), Some(1), Some(2)];
        assert!(sim.copy_world_rotations(&moved, &mut world_rot));
        assert!(sim.write_local_rotations(&moved, &parents, &mut local));
        let mut world_pos = moved[0].translation;
        let mut rot = local[0];
        for i in 1..4 {
            let local_t =
                moved[i - 1].rotation.inverse() * (moved[i].translation - moved[i - 1].translation);
            world_pos += rot * local_t;
            let blended_dir = unit_or(sim.blended[i] - sim.blended[i - 1], Vec3::NEG_Y);
            let recon_dir = unit_or(world_pos - (world_pos - rot * local_t), Vec3::NEG_Y);
            assert!(
                blended_dir.dot(recon_dir) > 0.999,
                "rotation does not rebuild the chain"
            );
            rot = world_rot[i];
        }

        let caps = (
            sim.particles.capacity(),
            sim.blended.capacity(),
            sim.world_rot.capacity(),
            sim.colliders.capacity(),
            sim.lod.capacity(),
        );
        for _ in 0..20 {
            step(&mut sim, &moved, 1.0 / 60.0, Vec3::ZERO, 0.0);
        }
        assert_eq!(
            caps,
            (
                sim.particles.capacity(),
                sim.blended.capacity(),
                sim.world_rot.capacity(),
                sim.colliders.capacity(),
                sim.lod.capacity(),
            )
        );
    }

    #[test]
    fn demo_scene_swings_and_many_characters_stay_bounded() {
        let sample = simulate_demo(90).unwrap();
        assert!(sample.finite);
        let tip = Vec3::from_array(sample.tip);
        let root = Vec3::from_array(sample.root);
        assert!(tip.y < root.y);
        assert!(tip.distance(root) > 0.2);
        assert!(
            sample.max_segment_error < 0.08,
            "segment error {}",
            sample.max_segment_error
        );

        let cfg = demo_config().unwrap();
        let mut calm = JiggleSim::new(cfg.clone()).unwrap();
        calm.set_wind([0.0; 3], 0.0);
        let mut windy = JiggleSim::new(cfg).unwrap();
        let mut pose = vec![BoneWorld::default(); 6];
        let dt = calm.config().fixed_dt;
        for frame in 0..90 {
            demo_pose_into(frame as f32 * dt, &mut pose);
            let input = |sim: &mut JiggleSim| {
                sim.step(&JiggleStep {
                    animated: &pose,
                    dt,
                    character_velocity: Vec3::ZERO,
                    viewer_distance: 2.0,
                });
            };
            input(&mut calm);
            input(&mut windy);
        }
        let calm_tip = calm.bone_position(0, 5).unwrap();
        let wind_tip = windy.bone_position(0, 5).unwrap();
        assert!(
            wind_tip.x > calm_tip.x + 0.01,
            "wind should push +X, {wind_tip} vs {calm_tip}"
        );

        let mut debug = Vec::new();
        windy.push_debug(&pose, &mut debug);
        assert!(
            debug.len() >= 8,
            "chains plus three colliders, got {}",
            debug.len()
        );

        let mut crowd = Vec::new();
        for _ in 0..48 {
            crowd.push(chain_sim(8, params(), Vec::new()));
        }
        for frame in 0..10 {
            let pose = pose_along(
                Vec3::new(frame as f32 * 0.02, 1.0, 0.0),
                Vec3::NEG_Y,
                8,
                0.1,
            );
            for sim in &mut crowd {
                step(sim, &pose, 1.0 / 60.0, Vec3::ZERO, 0.0);
                assert!(sim.particles.iter().all(|p| p.pos.is_finite()));
            }
        }
    }

    fn strip_cfg(link: bool) -> JiggleConfig {
        let bp = params();
        let chain = |name: &str, first: usize| JiggleChain {
            name: name.into(),
            bones: (first..first + 5).collect(),
            weight: 1.0,
            lod_distance: 0.0,
            per_bone: vec![bp; 5],
            params: bp,
        };
        JiggleConfig {
            chains: vec![chain("a", 0), chain("b", 5)],
            cross_links: if link {
                vec![JiggleCrossLink {
                    chain_a: 0,
                    chain_b: 1,
                    stiffness: 1.0,
                    slack: 0.02,
                    start: 1,
                }]
            } else {
                Vec::new()
            },
            ..JiggleConfig::default()
        }
    }

    fn strip_pose(x: f32) -> Vec<BoneWorld> {
        let mut pose = pose_along(Vec3::new(x, 1.0, 0.0), Vec3::NEG_Y, 5, 0.1);
        pose.extend(pose_along(Vec3::new(x + 0.2, 1.0, 0.0), Vec3::NEG_Y, 5, 0.1));
        pose
    }

    #[test]
    fn cross_links_keep_neighbouring_strips_together() {
        let mut spread = [0.0f32; 2];
        for (slot, link) in [false, true].into_iter().enumerate() {
            let mut sim = JiggleSim::new(strip_cfg(link)).unwrap();
            // strip a is shoved sideways by a different wind than strip b would see: use a pose
            // jerk on the whole rig, then compare how far the tips drift apart
            for frame in 0..90 {
                let x = if frame < 30 { 0.0 } else { 0.4 };
                step(&mut sim, &strip_pose(x), 1.0 / 60.0, Vec3::ZERO, 0.0);
            }
            let a = sim.bone_position(0, 4).unwrap();
            let b = sim.bone_position(1, 4).unwrap();
            spread[slot] = (a.distance(b) - 0.2).abs();
            assert!(a.is_finite() && b.is_finite());
        }
        assert!(
            spread[1] <= spread[0] + 1.0e-5,
            "links must not loosen the strips: {spread:?}"
        );
        assert!(spread[1] < 0.05, "linked tips keep their spacing: {spread:?}");
    }

    #[test]
    fn cross_link_validation_reports_bad_chain_indices() {
        let mut cfg = strip_cfg(true);
        cfg.cross_links[0].chain_b = 0;
        assert!(cfg
            .validate()
            .diagnostics
            .iter()
            .any(|d| d.code == "AE-JIG-0016"));
        cfg.cross_links[0].chain_b = 9;
        assert!(!cfg.validate().ok);
        let text = strip_cfg(true).to_json();
        let back = JiggleConfig::from_json(&text).unwrap();
        assert_eq!(back.cross_links, strip_cfg(true).cross_links);
    }
}
