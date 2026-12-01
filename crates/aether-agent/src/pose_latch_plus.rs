//! PoseLatch++ — extended joint bind beyond humanoid-8 (not Mecanim/AnimBP panels).
//!
//! closes-parity: skeletal depth · keep agent_pose_seal.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PoseLatchPlus {
    pub last_hash: Option<String>,
}

impl PoseLatchPlus {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind extra joints: id + joint names joined.
    pub fn bind(&mut self, id: &str, joints: &[String]) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if joints.is_empty() || joints.len() > 128 {
            return Err("joints must be 1..128".into());
        }
        for j in joints {
            if j.trim().is_empty() {
                return Err("empty joint name".into());
            }
        }
        let joined = joints.join(",");
        let payload = format!("pose++|{id}|{joined}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "pose_plus_hash": hash,
            "id": id,
            "joint_count": joints.len(),
            "technique": "pose_latch_plus",
            "not": "mecanim",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut p = PoseLatchPlus::default();
        let joints = vec!["spine".into(), "neck".into(), "head".into()];
        let out = p.bind("hero", &joints).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["joint_count"], 3);
    }
}
