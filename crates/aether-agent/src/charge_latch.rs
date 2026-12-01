//! ChargeLatch — one-shot limited uses (not a counter script + spend script + HUD).
//! First call stocks `n`. Later calls with the same id spend one.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ChargeLatch {
    id: String,
    left: Option<u32>,
}

impl ChargeLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn use_charge(&mut self, id: &str, n: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        let (left, spent) = if self.left.is_none() || self.id != id {
            self.id = id.to_string();
            self.left = Some(n);
            (n, false)
        } else {
            let have = self.left.unwrap_or(0);
            if have == 0 {
                return Err("empty".into());
            }
            let left = have - 1;
            self.left = Some(left);
            (left, true)
        };
        let hash = fnv_digest(&format!("charge|{id}|{left}|{spent}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "charge_hash": hash,
            "id": id,
            "n": n,
            "left": left,
            "spent": spent,
            "technique": "charge_latch",
            "not": "counter_script_spend_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "ch", "n": 3})) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("counter", "Assets/Scripts/Charges.cs"),
            ("spend", "Assets/Scripts/UseCharge.cs"),
            ("hud", "Assets/UI/Charges.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("counter", "/Game/BP/Charges"),
            ("spend", "/Game/BP/UseCharge"),
            ("widget", "/Game/UI/Charges"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("counter", "crates/game/src/charge.rs"),
            ("spend", "crates/game/src/charge.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("counter", "res://charges.gd"),
            ("spend", "res://use_charge.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_then_spend_until_empty() {
        let mut latch = ChargeLatch::default();
        let stock = latch.use_charge("ch", 2).unwrap();
        assert_eq!(stock["spent"], false);
        assert_eq!(stock["left"], 2);
        assert_eq!(stock["schema_tokens"], 5);
        let once = latch.use_charge("ch", 2).unwrap();
        assert_eq!(once["spent"], true);
        assert_eq!(once["left"], 1);
        let last = latch.use_charge("ch", 2).unwrap();
        assert_eq!(last["left"], 0);
        assert!(latch.use_charge("ch", 2).is_err());
        assert!(latch.use_charge("", 2).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 5.0);
        assert_eq!((u, ue, b, g), (62.0, 68.0, 45.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
