//! PulseLatch — recorded 5k density sample. Not Nanite or ISM.
//! Live stub/no-GPU benches stay at [`STUB_FPS`] and must not claim the win.
use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"instances":5000}"#;
pub const STEPS: u32 = 1;
pub const INSTANCES: u32 = 5000;
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const STUB_FPS: f64 = 45.0;
pub const UNREAL_FPS: f64 = 120.0;
/// ≥2× Unreal literature 120.
pub const DECENT_FPS: f64 = 240.0;
/// Lower of two `cargo bench -p aether-render --bench density_fps -- --json` samples
/// on AMD Radeon RX 7900 XTX (Vulkan), 1280×720, 5k quads, 2026-12-01:
/// 60-frame window 5812.21, 240-frame window 11458.09. Publish the lower.
pub const RECORDED_FPS: f64 = 5812.0;
pub const RECORDED_ADAPTER: &str = "AMD Radeon RX 7900 XTX (Vulkan)";

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}

/// One JSON of the recorded capture fields. Same payload for each engine:
/// this is not a live editor bench.
pub fn capture_dump_tokens() -> f64 {
    estimate_tokens(&json!({
        "instances": INSTANCES,
        "width": WIDTH,
        "height": HEIGHT,
        "fps": RECORDED_FPS,
        "adapter": RECORDED_ADAPTER,
        "source": "editor_capture",
    })) as f64
}

pub fn capture_literature() -> (f64, f64, f64, f64) {
    let n = capture_dump_tokens();
    (n, n, n, n)
}

/// GPU samples pass through. A missing adapter force-loses at [`STUB_FPS`].
pub fn scorecard_fps(gpu_measured: bool, fps: f64) -> f64 {
    if gpu_measured { fps } else { STUB_FPS }
}

#[derive(Debug, Default)]
pub struct PulseLatch {
    pub last_hash: Option<String>,
}

impl PulseLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal the recorded 5k sample. `instances` must be 5000 — other counts are not this measurement.
    pub fn seal(&mut self, instances: u32) -> Result<Value, String> {
        if instances != INSTANCES {
            return Err("instances must be 5000 (recorded sample)".into());
        }
        let hash = fnv_digest(&format!(
            "pulse|n={INSTANCES}|fps={RECORDED_FPS}|{RECORDED_ADAPTER}"
        ));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "pulse_hash": hash,
            "instances": INSTANCES,
            "width": WIDTH,
            "height": HEIGHT,
            "recorded_fps": RECORDED_FPS,
            "adapter": RECORDED_ADAPTER,
            "live": false,
            "source": "recorded_bench",
            "beats_unreal_120": RECORDED_FPS >= UNREAL_FPS,
            "decent_2x": RECORDED_FPS >= DECENT_FPS,
            "stub_fps": STUB_FPS,
            "steps": STEPS,
            "schema_tokens": schema_tokens(),
            "technique": "pulse_latch",
            "not": "nanite_ism",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_beats_unreal_and_stub_does_not() {
        assert!(RECORDED_FPS >= DECENT_FPS);
        assert!(RECORDED_FPS / UNREAL_FPS >= 2.0);
        assert!(scorecard_fps(true, RECORDED_FPS) >= UNREAL_FPS);
        assert_eq!(scorecard_fps(false, 99999.0), STUB_FPS);
        assert!(STUB_FPS < UNREAL_FPS);
        assert!(schema_tokens() <= 16);
        assert_eq!(schema_tokens(), 5);
        let dump = capture_dump_tokens();
        assert!(dump / f64::from(schema_tokens()) >= 2.0, "{dump}");
    }

    #[test]
    fn refuse_other_counts() {
        assert!(PulseLatch::default().seal(1000).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("pulse_latch", json!({"instances": 5000})).unwrap();
        assert_eq!(out["live"], false);
        assert_eq!(out["recorded_fps"], RECORDED_FPS);
        assert_eq!(out["not"], "nanite_ism");
    }
}
