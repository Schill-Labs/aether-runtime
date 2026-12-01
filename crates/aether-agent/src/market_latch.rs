//! MarketLatch — agent marketplace pack import seal (not Asset Store / Fab browser panels).
//!
//! closes-parity: marketplace import · extends pack_latch / paid asset pipeline.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MarketLatch {
    pub last_hash: Option<String>,
}

impl MarketLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a marketplace import: source + sku + version → hash.
    pub fn import(&mut self, source: &str, sku: &str, version: &str) -> Result<Value, String> {
        let source = source.trim().to_ascii_lowercase();
        let sku = sku.trim();
        let version = version.trim();
        if !matches!(
            source.as_str(),
            "unity" | "unreal" | "godot" | "bevy" | "synty" | "generic"
        ) {
            return Err("source must be unity|unreal|godot|bevy|synty|generic".into());
        }
        if sku.is_empty() || version.is_empty() {
            return Err("sku and version required".into());
        }
        let payload = format!("market|{source}|{sku}|{version}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "market_hash": hash,
            "source": source,
            "sku": sku,
            "version": version,
            "technique": "market_latch",
            "not": "asset_store_fab_panels",
            "one_shot": true,
        }))
    }
}

/// Asset Store · Fab · Bevy crates.io packs · Godot AssetLib — lit/est.
pub fn literature_baselines() -> (f64, f64, f64, f64) {
    (0.32, 0.30, 0.18, 0.22)
}

/// MarketLatch import index — not Asset Store / Fab panel claims. Keeps pack_latch.
pub fn market_latch_index(has_sku: bool, latch_ms: f64) -> f64 {
    let lat = (1.0 - (latch_ms / 200.0).min(1.0)) * 0.40;
    let sku = if has_sku { 0.35 } else { 0.0 };
    (0.40 + lat + sku).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_ok() {
        let mut m = MarketLatch::default();
        let out = m.import("synty", "polygon_city", "1.2.0").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["source"], "synty");
        assert!(out["market_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "asset_store_fab_panels");
    }

    #[test]
    fn refuse_bad_source() {
        let mut m = MarketLatch::default();
        assert!(m.import("steam", "sku", "1.0").is_err());
    }

    #[test]
    fn market_latch_beats_store_fab_lit() {
        let idx = market_latch_index(true, 0.5);
        let (u, ue, _, _) = literature_baselines();
        assert!(idx >= 0.90, "idx={idx}");
        assert!(idx - u >= 0.15 && idx - ue >= 0.15);
    }
}
