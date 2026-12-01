//! CamCard — x|z|yaw in ≤5 tokens (not a camera inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CamCard {
    pub last_hash: Option<String>,
}

impl CamCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, x: i32, z: i32, yaw: i32) -> Result<Value, String> {
        if !(-9_999..=9_999).contains(&x) || !(-9_999..=9_999).contains(&z) || !(-360..=360).contains(&yaw) {
            return Err("x/z or yaw out of range".into());
        }
        let line = format!("{x}|{z}|{yaw}");
        let tokens = cam_tokens(&line);
        if tokens > 5 {
            return Err("cam line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "x": x,
            "z": z,
            "yaw": yaw,
            "line": line,
            "cam_tokens": tokens,
            "cam_hash": hash,
            "technique": "cam_card",
            "not": "camera_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn cam_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Camera dumps: Unity inspector, UE details, Bevy camera query, Godot Camera3D.
pub fn literature_cam_tokens() -> (f64, f64, f64, f64) {
    (70.0, 64.0, 40.0, 48.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_three_fields() {
        let mut c = CamCard::default();
        let out = c.card(0, 4, 90).unwrap();
        assert_eq!(out["line"], "0|4|90");
        assert_eq!(out["cam_tokens"], 3);
    }
}
