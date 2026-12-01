//! VehicleclearLatch — agent vehicle-clear seal (not UE/Unity CQB panels).
//!
//! closes-parity: vehicleclear · extends ClearLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct VehicleclearLatch {
    pub last_hash: Option<String>,
}

impl VehicleclearLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal vehicle-clear: id + vehicle + approach → hash.
    pub fn seal(&mut self, id: &str, vehicle: &str, approach: &str) -> Result<Value, String> {
        let id = id.trim();
        let vehicle = vehicle.trim().to_ascii_lowercase();
        let approach = approach.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(vehicle.as_str(), "car" | "van" | "bus" | "truck") {
            return Err("vehicle must be car|van|bus|truck".into());
        }
        if !matches!(approach.as_str(), "near" | "far" | "rear") {
            return Err("approach must be near|far|rear".into());
        }
        let payload = format!("vehicleclear|{id}|{vehicle}|{approach}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "vehicleclear_hash": hash,
            "id": id,
            "vehicle": vehicle,
            "approach": approach,
            "technique": "vehicleclear_latch",
            "not": "ue_unity_cqb_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = VehicleclearLatch::default();
        let out = b.seal("v1", "van", "near").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["vehicle"], "van");
        assert!(out["vehicleclear_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = VehicleclearLatch::default();
        assert!(b.seal("", "van", "near").is_err());
        assert!(b.seal("x", "bike", "near").is_err());
        assert!(b.seal("x", "van", "side").is_err());
    }
}
