//! MountLatch — agent ride/mount seal (not UE Mount / Unity ride panels).
//!
//! closes-parity: mounts/rides · extends DriveLatch / WheelLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MountLatch {
    pub last_hash: Option<String>,
}

impl MountLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a mount: id + mount_key + gait → hash.
    pub fn seal(&mut self, id: &str, mount_key: &str, gait: &str) -> Result<Value, String> {
        let id = id.trim();
        let mount_key = mount_key.trim();
        let gait = gait.trim().to_ascii_lowercase();
        if id.is_empty() || mount_key.is_empty() {
            return Err("id and mount_key required".into());
        }
        if !matches!(gait.as_str(), "walk" | "trot" | "gallop" | "fly" | "swim") {
            return Err("gait must be walk|trot|gallop|fly|swim".into());
        }
        let payload = format!("mount|{id}|{mount_key}|{gait}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mount_hash": hash,
            "id": id,
            "mount_key": mount_key,
            "gait": gait,
            "technique": "mount_latch",
            "not": "ue_mount_unity_ride_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MountLatch::default();
        let out = m.seal("neon_bike", "mount.hover", "gallop").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["gait"], "gallop");
    }
}
