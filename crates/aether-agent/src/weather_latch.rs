//! WeatherLatch — agent weather/atmosphere seal (not UE Sky Atmosphere / Unity Weather panels).
//!
//! closes-parity: weather/atmosphere · extends VolumeIntent / PostLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WeatherLatch {
    pub last_hash: Option<String>,
}

impl WeatherLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal weather: preset + intensity + time_of_day → hash.
    pub fn seal(
        &mut self,
        preset: &str,
        intensity: f32,
        time_of_day: &str,
    ) -> Result<Value, String> {
        let preset = preset.trim().to_ascii_lowercase();
        let time_of_day = time_of_day.trim().to_ascii_lowercase();
        if !matches!(
            preset.as_str(),
            "clear" | "rain" | "fog" | "storm" | "snow" | "dust"
        ) {
            return Err("preset must be clear|rain|fog|storm|snow|dust".into());
        }
        if !(0.0..=1.0).contains(&intensity) {
            return Err("intensity must be 0..=1".into());
        }
        if !matches!(
            time_of_day.as_str(),
            "dawn" | "day" | "dusk" | "night"
        ) {
            return Err("time_of_day must be dawn|day|dusk|night".into());
        }
        let payload = format!("weather|{preset}|{intensity:.4}|{time_of_day}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "weather_hash": hash,
            "preset": preset,
            "intensity": intensity,
            "time_of_day": time_of_day,
            "technique": "weather_latch",
            "not": "ue_sky_unity_weather_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut w = WeatherLatch::default();
        let out = w.seal("rain", 0.6, "dusk").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["preset"], "rain");
    }
}
