//! EmoteLatch — agent gesture/emote seal (not UE Emote / Unity Animation Event panels).
//!
//! closes-parity: emotes/gestures · extends PoseLatch / LineLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct EmoteLatch {
    pub last_hash: Option<String>,
}

impl EmoteLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal an emote: id + clip + loop_flag → hash.
    pub fn seal(&mut self, id: &str, clip: &str, looping: bool) -> Result<Value, String> {
        let id = id.trim();
        let clip = clip.trim();
        if id.is_empty() || clip.is_empty() {
            return Err("id and clip required".into());
        }
        let payload = format!("emote|{id}|{clip}|{}", if looping { "1" } else { "0" });
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "emote_hash": hash,
            "id": id,
            "clip": clip,
            "looping": looping,
            "technique": "emote_latch",
            "not": "ue_emote_unity_anim_event_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut e = EmoteLatch::default();
        let out = e.seal("wave", "wave_clip", false).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["looping"], false);
        assert!(out["emote_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_emote_unity_anim_event_panels");
    }

    #[test]
    fn refuse_empty() {
        let mut e = EmoteLatch::default();
        assert!(e.seal("", "clip", false).is_err());
    }
}
