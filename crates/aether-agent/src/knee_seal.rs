//! KneeSeal recipe for full-resolution highlight compression. Timing is pending.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"taps":1}"#;
pub const TAPS: u32 = 1;
pub const KNEE: f64 = 0.75;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const PENDING_CEILING_MS: f64 = 4.10;

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32).div_ceil(4)
}

#[derive(Debug, Default)]
pub struct KneeSeal {
    pub last_hash: Option<String>,
}

impl KneeSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, taps: u32) -> Result<Value, String> {
        if taps != TAPS {
            return Err("taps must be 1 (pending highlight knee)".into());
        }
        let hash = fnv_digest(&format!("knee|taps={TAPS}|k={KNEE}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "knee_hash": hash,
            "taps": TAPS,
            "knee": KNEE,
            "full_res": true,
            "width": WIDTH,
            "height": HEIGHT,
            "pending_ceiling_ms": PENDING_CEILING_MS,
            "live": false,
            "source": "measure_pending",
            "schema_tokens": schema_tokens(),
            "technique": "knee_seal",
            "not": "curves_panel",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_recipe_parameters() {
        assert_eq!(TAPS, 1);
        assert!((KNEE - 0.75).abs() < 1e-9);
        assert!(schema_tokens() <= 16);
    }

    #[test]
    fn refuse_other_taps() {
        let mut rt = crate::ToolRuntime::new();
        for invalid in [json!(4), json!(1.5), json!("1"), json!(4294967297u64)] {
            assert!(rt.call("knee_seal", json!({"taps": invalid})).is_err());
        }
    }

    #[test]
    fn tool_one_shot_unmeasured() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("knee_seal", json!({"taps": 1})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["source"], "measure_pending");
        assert_eq!(out["taps"], 1);
        assert_eq!(out["knee"], 0.75);
        assert_eq!(out["not"], "curves_panel");
        assert!(out.get("adapter").is_none());
        assert!(out.get("measured_worst_ms").is_none());
        assert_eq!(out["pending_ceiling_ms"], PENDING_CEILING_MS);
        for attribute in ["recorded_ms", "under_16ms", "beats_all"] {
            assert!(out.get(attribute).is_none());
        }
    }
}
