//! TradeLatch — agent economy/trade seal (not UE Economy / Unity IAP panels).
//!
//! closes-parity: trading/economy · extends InvLatch / MarketLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TradeLatch {
    pub last_hash: Option<String>,
}

impl TradeLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a trade: buyer + seller + sku + price → hash.
    pub fn seal(
        &mut self,
        buyer: &str,
        seller: &str,
        sku: &str,
        price: u32,
    ) -> Result<Value, String> {
        let buyer = buyer.trim();
        let seller = seller.trim();
        let sku = sku.trim();
        if buyer.is_empty() || seller.is_empty() || sku.is_empty() {
            return Err("buyer, seller, and sku required".into());
        }
        let payload = format!("trade|{buyer}|{seller}|{sku}|{price}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "trade_hash": hash,
            "buyer": buyer,
            "seller": seller,
            "sku": sku,
            "price": price,
            "technique": "trade_latch",
            "not": "ue_economy_unity_iap_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut t = TradeLatch::default();
        let out = t.seal("player", "vendor_a", "neon_key", 50).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["price"], 50);
        assert!(out["trade_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_economy_unity_iap_panels");
    }

    #[test]
    fn refuse_empty() {
        let mut t = TradeLatch::default();
        assert!(t.seal("", "vendor", "sku", 1).is_err());
    }
}
