//! Agent tool `native_chaos_scene`: drives the `aether_core::chaos` suite (fracture, damage,
//! fields) in a self-contained physics sandbox with a ground plane.
//!
//! The sandbox owns its own `ParryPhysicsWorld`; it does not (yet) mirror the editor scene.

use aether_core::chaos::{
    AnchorRule, ChaosConfig, ChaosScene, DamageShape, DamageSpec, DestructibleConfig, Falloff, Field, FieldFalloff,
    FieldKind, FieldShape, FractureAsset, FractureParams, Handle, MaterialPreset, Pattern,
};
use aether_core::physics_parry::ParryPhysicsWorld;
use glam::{Quat, Vec3};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct ChaosToolState {
    world: ParryPhysicsWorld,
    scene: ChaosScene,
    destructibles: Vec<Handle>,
    fields: Vec<Handle>,
}

impl Default for ChaosToolState {
    fn default() -> Self {
        Self::new()
    }
}

fn num(args: &Value, key: &str, default: f64) -> f64 {
    args.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn vec3(args: &Value, key: &str, default: [f32; 3]) -> Result<[f32; 3], String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Array(a)) if a.len() == 3 => {
            let mut out = [0.0f32; 3];
            for (o, v) in out.iter_mut().zip(a) {
                let f = v.as_f64().ok_or_else(|| format!("{key} must hold numbers"))?;
                if !f.is_finite() {
                    return Err(format!("{key} must be finite"));
                }
                *o = f as f32;
            }
            Ok(out)
        }
        _ => Err(format!("{key} must be [x, y, z]")),
    }
}

impl ChaosToolState {
    pub fn new() -> Self {
        let mut world = ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
        let _ = world.add_ground_plane([0.0, 1.0, 0.0], 0.0);
        Self { world, scene: ChaosScene::new(ChaosConfig::default()), destructibles: Vec::new(), fields: Vec::new() }
    }

    fn destructible(&self, args: &Value) -> Result<Handle, String> {
        let idx = num(args, "index", 0.0);
        if idx < 0.0 || idx.fract() != 0.0 {
            return Err("index must be a non-negative integer".into());
        }
        self.destructibles
            .get(idx as usize)
            .copied()
            .ok_or_else(|| format!("no destructible at index {idx}; call fracture first"))
    }

    fn stats_json(&self) -> Value {
        let s = self.scene.stats();
        json!({
            "steps": s.steps,
            "destructibles": s.destructibles,
            "bodies": s.bodies,
            "bodies_awake": s.bodies_awake,
            "bodies_sleeping": s.bodies_sleeping,
            "contacts": s.contacts,
            "breaks_last_step": s.breaks_last_step,
            "pending_breaks": s.pending_breaks,
            "pending_falls": s.pending_falls,
            "leaves_attached": s.leaves_attached,
            "leaves_in_bodies": s.leaves_in_bodies,
            "leaves_removed": s.leaves_removed,
            "last_step_ms": s.last_step_ms,
            "state_hash": format!("{:016x}", self.scene.state_hash()),
        })
    }

    pub fn handle(&mut self, args: &Value) -> Result<Value, String> {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("stats");
        match action {
            "reset" => {
                *self = Self::new();
                Ok(json!({ "ok": true }))
            }
            "stats" => Ok(self.stats_json()),
            "fracture" => {
                let half = vec3(args, "half_extents", [2.0, 1.5, 0.25])?;
                let material = match args.get("material").and_then(Value::as_str) {
                    None => MaterialPreset::Concrete,
                    Some(m) => MaterialPreset::parse(m).ok_or_else(|| format!("unknown material '{m}'"))?,
                };
                let pieces = num(args, "pieces", 32.0).clamp(2.0, 4096.0) as usize;
                let pattern = match args.get("pattern").and_then(Value::as_str).unwrap_or("uniform") {
                    "uniform" => Pattern::Uniform { count: pieces },
                    "brick" => Pattern::Brick { size: vec3(args, "brick_size", [0.4, 0.2, half[2] * 2.0])? },
                    "slice" => {
                        let n = (pieces as f32).cbrt().ceil().max(1.0) as usize;
                        Pattern::Slice { nx: n, ny: n, nz: n, jitter: 0.2 }
                    }
                    other => return Err(format!("unknown pattern '{other}' (uniform|brick|slice)")),
                };
                let anchor = match args.get("anchor").and_then(Value::as_str).unwrap_or("bottom") {
                    "none" => AnchorRule::None,
                    "bottom" => AnchorRule::Bottom,
                    "bottom_and_sides" => AnchorRule::BottomAndSides,
                    other => return Err(format!("unknown anchor '{other}' (none|bottom|bottom_and_sides)")),
                };
                let params = FractureParams {
                    half_extents: half,
                    pattern,
                    material,
                    anchor,
                    seed: num(args, "seed", 1.0).max(0.0) as u64,
                    ..Default::default()
                };
                let asset = Arc::new(FractureAsset::author(&params).map_err(|e| e.to_string())?);
                let origin = vec3(args, "origin", [0.0, half[1], 0.0])?;
                let h = self
                    .scene
                    .add_destructible(
                        asset.clone(),
                        Vec3::from_array(origin),
                        Quat::IDENTITY,
                        DestructibleConfig::default(),
                    )
                    .map_err(|e| e.to_string())?;
                self.destructibles.push(h);
                Ok(json!({
                    "index": self.destructibles.len() - 1,
                    "topology_hash": format!("{:016x}", asset.topology_hash()),
                    "stats": self.stats_json(),
                }))
            }
            "set_material" => {
                let h = self.destructible(args)?;
                let m = args.get("material").and_then(Value::as_str).ok_or("set_material needs 'material'")?;
                let preset = MaterialPreset::parse(m).ok_or_else(|| format!("unknown material '{m}'"))?;
                self.scene.set_material(h, preset).map_err(|e| e.to_string())?;
                Ok(json!({ "ok": true, "material": m }))
            }
            "apply_damage" => {
                let h = self.destructible(args)?;
                let center = vec3(args, "point", [0.0, 0.0, 0.0])?;
                let radius = num(args, "radius", 1.0) as f32;
                let amount = num(args, "amount", 500.0) as f32;
                if !(radius.is_finite() && radius > 0.0 && amount.is_finite() && amount >= 0.0) {
                    return Err("radius must be > 0 and amount >= 0".into());
                }
                let spec = DamageSpec { shape: DamageShape::Radial { center, radius }, amount, falloff: Falloff::Linear };
                let hit = self.scene.apply_damage(h, &spec).map_err(|e| e.to_string())?;
                Ok(json!({ "bonds_damaged": hit, "stats": self.stats_json() }))
            }
            "add_field" => {
                let pos = vec3(args, "point", [0.0, 0.0, 0.0])?;
                let radius = num(args, "radius", 3.0) as f32;
                let strength = num(args, "amount", 8.0) as f32;
                let kind = match args.get("field").and_then(Value::as_str).unwrap_or("radial") {
                    "radial" => FieldKind::Radial { strength, impulse: true },
                    "vortex" => FieldKind::Vortex { strength, inward: 0.0 },
                    "attractor" => FieldKind::Attractor { strength, softening: 0.5 },
                    "kill" => FieldKind::Kill,
                    "strain" => FieldKind::Strain { rate: strength },
                    other => return Err(format!("unknown field '{other}' (radial|vortex|attractor|kill|strain)")),
                };
                let mut f = Field::new(kind, FieldShape::Sphere { radius }, Vec3::from_array(pos));
                f.falloff = FieldFalloff::Linear;
                f.lifetime = Some(num(args, "lifetime", 1.0) as f32);
                f.validate().map_err(|e| e.to_string())?;
                let h = self.scene.add_field(f).map_err(|e| e.to_string())?;
                self.fields.push(h);
                Ok(json!({ "ok": true }))
            }
            "step" => {
                let n = num(args, "steps", 60.0).clamp(1.0, 3600.0) as u32;
                for _ in 0..n {
                    self.scene.step_fixed(&mut self.world);
                    self.world.step(self.scene.cfg.fixed_dt);
                }
                Ok(self.stats_json())
            }
            other => Err(format!(
                "unknown action '{other}' (reset|stats|fracture|set_material|apply_damage|add_field|step)"
            )),
        }
    }
}
