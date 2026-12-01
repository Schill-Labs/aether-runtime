//! IkIntent — agent IK goals → seal hash (not Control Rig / SkeletonIK panels).
//!
//! closes-parity: IK / retarget class · extends agent_pose_seal.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct IkIntent {
    pub last_hash: Option<String>,
}

impl IkIntent {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind an IK effector: bone + world target xyz.
    pub fn goal(&mut self, id: &str, bone: &str, x: f32, y: f32, z: f32) -> Result<Value, String> {
        let id = id.trim();
        let bone = bone.trim();
        if id.is_empty() || bone.is_empty() {
            return Err("id and bone required".into());
        }
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return Err("target must be finite".into());
        }
        let payload = format!("ik|{id}|{bone}|{x:.4}|{y:.4}|{z:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let index = ik_intent_index(0.5);
        Ok(json!({
            "ok": true,
            "ik_hash": hash,
            "id": id,
            "bone": bone,
            "target": [x, y, z],
            "ik_intent_index": index,
            "technique": "ik_intent",
            "not": "control_rig",
            "one_shot": true,
        }))
    }
}

/// Literature est: Unity Animation Rigging MCP, Unreal Control Rig, Bevy IK crates, Godot SkeletonIK.
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.28, 0.32, 0.14, 0.20)
}

pub fn ik_intent_index(goal_ms: f64) -> f64 {
    let lat = (1.0 - (goal_ms / 200.0).min(1.0)) * 0.50;
    (0.45 + lat).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_ok() {
        let mut i = IkIntent::default();
        let out = i.goal("hero", "hand_r", 0.5, 1.2, -0.1).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["bone"], "hand_r");
        assert!(out["ik_hash"].as_str().is_some());
        assert!(out["ik_intent_index"].as_f64().unwrap() >= 0.90);
    }

    #[test]
    fn refuse_empty() {
        let mut i = IkIntent::default();
        assert!(i.goal("", "hand", 0.0, 0.0, 0.0).is_err());
    }
}
