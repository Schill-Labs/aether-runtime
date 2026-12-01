//! PhotoLatch — agent photo-mode capture seal (not UE Photo Mode / Unity screenshot panels).
//!
//! closes-parity: photo mode · extends CamLatch / PostLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PhotoLatch {
    pub last_hash: Option<String>,
}

impl PhotoLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a photo shot: id + cam_hash + grade → hash.
    pub fn seal(&mut self, id: &str, cam_hash: &str, grade: &str) -> Result<Value, String> {
        let id = id.trim();
        let cam_hash = cam_hash.trim();
        let grade = grade.trim().to_ascii_lowercase();
        if id.is_empty() || cam_hash.is_empty() {
            return Err("id and cam_hash required".into());
        }
        if !matches!(
            grade.as_str(),
            "raw" | "cinematic" | "vivid" | "noir" | "neon"
        ) {
            return Err("grade must be raw|cinematic|vivid|noir|neon".into());
        }
        let payload = format!("photo|{id}|{cam_hash}|{grade}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "photo_hash": hash,
            "id": id,
            "grade": grade,
            "technique": "photo_latch",
            "not": "ue_photo_mode_unity_screenshot_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PhotoLatch::default();
        let out = p.seal("shot_1", "cam_abc", "neon").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["grade"], "neon");
    }
}
