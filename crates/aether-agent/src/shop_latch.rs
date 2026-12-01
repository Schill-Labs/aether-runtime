//! ShopLatch — agent vendor/shop seal (not UE Shop / Unity IAP store panels).
//!
//! closes-parity: vendor shops · extends TradeLatch / InvLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ShopLatch {
    pub last_hash: Option<String>,
}

impl ShopLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a shop: id + stock_key + currency → hash.
    pub fn seal(&mut self, id: &str, stock_key: &str, currency: &str) -> Result<Value, String> {
        let id = id.trim();
        let stock_key = stock_key.trim();
        let currency = currency.trim().to_ascii_lowercase();
        if id.is_empty() || stock_key.is_empty() || currency.is_empty() {
            return Err("id, stock_key, and currency required".into());
        }
        if !matches!(currency.as_str(), "gold" | "gem" | "ticket" | "credit") {
            return Err("currency must be gold|gem|ticket|credit".into());
        }
        let payload = format!("shop|{id}|{stock_key}|{currency}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "shop_hash": hash,
            "id": id,
            "stock_key": stock_key,
            "currency": currency,
            "technique": "shop_latch",
            "not": "ue_shop_unity_iap_store_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = ShopLatch::default();
        let out = s.seal("yard_vendor", "stock.orb", "gold").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["currency"], "gold");
        assert!(out["shop_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_shop_unity_iap_store_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut s = ShopLatch::default();
        assert!(s.seal("", "stock.orb", "gold").is_err());
        assert!(s.seal("v", "stock.orb", "usd").is_err());
    }
}
