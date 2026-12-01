//! TraceDigest — agent profile digest (not Insights / Tracy panels).
//!
//! closes-parity: profiling · extends observe_tokens.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TraceDigest {
    pub last_hash: Option<String>,
}

impl TraceDigest {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Digest a frame profile sample: frame_ms + draw_calls.
    pub fn digest(&mut self, frame_ms: f32, draw_calls: u32) -> Result<Value, String> {
        if !(0.0..=1000.0).contains(&frame_ms) {
            return Err("frame_ms out of range".into());
        }
        if draw_calls > 1_000_000 {
            return Err("draw_calls out of range".into());
        }
        let payload = format!("trace|f={frame_ms:.3}|d={draw_calls}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "trace_hash": hash,
            "frame_ms": frame_ms,
            "draw_calls": draw_calls,
            "technique": "trace_digest",
            "not": "ue_insights",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_ok() {
        let mut t = TraceDigest::default();
        let out = t.digest(8.3, 420).unwrap();
        assert_eq!(out["ok"], true);
    }
}
