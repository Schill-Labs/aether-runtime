//! Proprietary offline-capable license lease signing, verification, and feature gating.
//!
//! Token format:
//! `aeth_lic_v1.<base64url_no_pad(payload_json)>.<hex_hmac_sha256(secret, payload_b64)>`
//!
//! Uses only `std`, `sha2`, and `serde_json` so zero extra crates are required.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

/// Canonical token prefix shared between `aether-host` and `saas/server.mjs`.
pub const LICENSE_PREFIX: &str = "aeth_lic_v1";

/// Environment variable holding the HMAC-SHA256 signing secret.
pub const LICENSE_SECRET_ENV: &str = "AETHER_LICENSE_SECRET";

/// Environment variable toggling strict proprietary feature enforcement (`"1"` = enforced).
pub const LICENSE_ENFORCE_ENV: &str = "AETHER_LICENSE_ENFORCE";

/// Default dev signing secret matching `saas/server.mjs` for seamless local round-trips.
pub const DEFAULT_DEV_LICENSE_SECRET: &str = "aether-dev-signing-secret-change-in-prod";

const SECONDS_PER_DAY: u64 = 86_400;

/// Proprietary 0%-royalty licensing tiers for Aether Engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LicenseTier {
    Starter,
    IndiePro,
    Studio,
    Enterprise,
}

impl LicenseTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Starter => "starter",
            Self::IndiePro => "indie_pro",
            Self::Studio => "studio",
            Self::Enterprise => "enterprise",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Starter => "Starter",
            Self::IndiePro => "Indie Pro",
            Self::Studio => "Studio",
            Self::Enterprise => "Enterprise",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "starter" | "free" | "community" => Some(Self::Starter),
            "indie_pro" | "indie-pro" | "indiepro" | "indie" | "pro" => Some(Self::IndiePro),
            "studio" | "team" => Some(Self::Studio),
            "enterprise" | "custom" => Some(Self::Enterprise),
            _ => None,
        }
    }

    /// Monthly USD price per seat (`None` for custom Enterprise contracts).
    pub fn monthly_price_usd(&self) -> Option<u32> {
        match self {
            Self::Starter => Some(0),
            Self::IndiePro => Some(29),
            Self::Studio => Some(99),
            Self::Enterprise => None,
        }
    }

    pub fn price_label(&self) -> &'static str {
        match self {
            Self::Starter => "$0/mo",
            Self::IndiePro => "$29/mo",
            Self::Studio => "$99/mo/seat",
            Self::Enterprise => "Custom",
        }
    }

    /// All Aether tiers ship with 0% revenue royalty.
    pub fn royalty_percent(&self) -> u8 {
        0
    }

    /// Default offline grace period in days after lease expiry.
    pub fn default_offline_grace_days(&self) -> u32 {
        match self {
            Self::Starter => 0,
            Self::IndiePro => 14,
            Self::Studio => 30,
            Self::Enterprise => 90,
        }
    }

    /// Structured feature gates for UI display and runtime enforcement.
    pub fn features_json(&self) -> Value {
        let is_paid = !matches!(self, Self::Starter);
        let is_studio_plus = matches!(self, Self::Studio | Self::Enterprise);
        let is_enterprise = matches!(self, Self::Enterprise);
        json!({
            "full_studio": true,
            "dx12_vulkan_rt": true,
            "byok_ai_agents": true,
            "byok_3d_assets": true,
            "single_scene_port": true,
            "splash_watermark_on_export": !is_paid,
            "watermark_free_shipping": is_paid,
            "path_tracer_4k_ultra": is_paid,
            "batch_project_migration": is_paid,
            "offline_signed_lease": is_paid,
            "offline_grace_days": self.default_offline_grace_days(),
            "console_c_abi_targets": is_studio_plus,
            "encrypted_apak": is_studio_plus,
            "multi_seat_workspace": is_studio_plus,
            "sso": is_enterprise,
            "dedicated_sla": is_enterprise,
            "custom_binary_builds": is_enterprise,
            "royalty_percent": self.royalty_percent()
        })
    }

    /// Check whether a named feature flag is enabled on this tier.
    pub fn has_feature(&self, feature: &str) -> bool {
        let features = self.features_json();
        features
            .get(feature)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Full public pricing table for UI / CLI presentation.
    pub fn pricing_tiers_json() -> Value {
        let tiers = [
            (
                Self::Starter,
                "Full Studio, DX12/Vulkan RT, BYOK AI agents & Meshy/Tripo, single-scene Unity/Unreal port, splash watermark on export.",
            ),
            (
                Self::IndiePro,
                "0% royalty, watermark-free shipping, 4K Path Tracer & Ultra Cinema export, full Unity/Unreal whole-project batch migration, 14-day offline signed lease.",
            ),
            (
                Self::Studio,
                "0% royalty, all Indie Pro + Console C-ABI targets (PS5/Xbox/Switch 2/OpenXR VR), encrypted .apak packaging, multi-seat team workspace.",
            ),
            (
                Self::Enterprise,
                "0% royalty, all Studio + SSO, dedicated SLA, and custom stripped binary builds.",
            ),
        ];
        Value::Array(
            tiers
                .into_iter()
                .map(|(tier, summary)| {
                    json!({
                        "id": tier.as_str(),
                        "name": tier.display_name(),
                        "monthly_price_usd": tier.monthly_price_usd(),
                        "price_label": tier.price_label(),
                        "royalty_percent": tier.royalty_percent(),
                        "offline_grace_days": tier.default_offline_grace_days(),
                        "summary": summary,
                        "features": tier.features_json(),
                    })
                })
                .collect(),
        )
    }
}

impl FromStr for LicenseTier {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        LicenseTier::from_str(s).ok_or_else(|| format!("unknown license tier: '{s}'"))
    }
}

/// Signed offline-capable license lease payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseLease {
    pub customer_id: String,
    pub email: String,
    pub tier: LicenseTier,
    pub issued_at_unix: u64,
    pub expires_at_unix: u64,
    pub offline_grace_days: u32,
    pub machine_id: Option<String>,
    pub seats: u32,
}

impl LicenseLease {
    pub fn to_json(&self) -> Value {
        json!({
            "customer_id": self.customer_id,
            "email": self.email,
            "tier": self.tier.as_str(),
            "issued_at_unix": self.issued_at_unix,
            "expires_at_unix": self.expires_at_unix,
            "offline_grace_days": self.offline_grace_days,
            "machine_id": self.machine_id,
            "seats": self.seats,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = v
            .as_object()
            .ok_or_else(|| "license payload must be a JSON object".to_string())?;

        let customer_id = obj
            .get("customer_id")
            .or_else(|| obj.get("customerId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "license payload missing customer_id".to_string())?
            .to_string();

        let email = obj
            .get("email")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let tier_str = obj
            .get("tier")
            .and_then(Value::as_str)
            .ok_or_else(|| "license payload missing tier".to_string())?;
        let tier = LicenseTier::from_str(tier_str)
            .ok_or_else(|| format!("invalid license tier '{tier_str}'"))?;

        let issued_at_unix = obj
            .get("issued_at_unix")
            .or_else(|| obj.get("issuedAtUnix"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "license payload missing issued_at_unix".to_string())?;

        let expires_at_unix = obj
            .get("expires_at_unix")
            .or_else(|| obj.get("expiresAtUnix"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "license payload missing expires_at_unix".to_string())?;

        let offline_grace_days = obj
            .get("offline_grace_days")
            .or_else(|| obj.get("offlineGraceDays"))
            .and_then(Value::as_u64)
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or_else(|| tier.default_offline_grace_days());

        let machine_id = obj
            .get("machine_id")
            .or_else(|| obj.get("machineId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let seats = obj
            .get("seats")
            .and_then(Value::as_u64)
            .map(|n| n.clamp(1, u32::MAX as u64) as u32)
            .unwrap_or(1);

        Ok(Self {
            customer_id,
            email,
            tier,
            issued_at_unix,
            expires_at_unix,
            offline_grace_days,
            machine_id,
            seats,
        })
    }

    /// Hard expiration timestamp including offline grace window.
    pub fn hard_deadline_unix(&self) -> u64 {
        self.expires_at_unix
            .saturating_add((self.offline_grace_days as u64).saturating_mul(SECONDS_PER_DAY))
    }
}

/// Manages local proprietary license activation, verification, and feature gates.
#[derive(Debug, Clone)]
pub struct LicenseManager {
    store_path: PathBuf,
    signing_secret: String,
    machine_id: String,
    enforced: bool,
    active_token: Option<String>,
    active_lease: Option<LicenseLease>,
    last_error: Option<String>,
}

impl LicenseManager {
    /// Construct a manager using the standard OS app-data path and environment config.
    pub fn new() -> Self {
        Self::new_with_path(default_license_path())
    }

    /// Construct a manager backed by a specific persistence path (ideal for unit tests).
    pub fn new_with_path(path: PathBuf) -> Self {
        let signing_secret = std::env::var(LICENSE_SECRET_ENV)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_DEV_LICENSE_SECRET.to_string());
        let enforced = std::env::var(LICENSE_ENFORCE_ENV)
            .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let machine_id = compute_machine_id();
        Self::new_with_config(path, signing_secret, machine_id, enforced)
    }

    /// Construct a manager with explicit secret, machine ID, and enforcement flag.
    pub fn new_with_config(
        path: PathBuf,
        signing_secret: String,
        machine_id: String,
        enforced: bool,
    ) -> Self {
        let mut mgr = Self {
            store_path: path,
            signing_secret,
            machine_id,
            enforced,
            active_token: None,
            active_lease: None,
            last_error: None,
        };
        mgr.load_persisted();
        mgr
    }

    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    pub fn machine_id(&self) -> &str {
        &self.machine_id
    }

    pub fn is_enforced(&self) -> bool {
        self.enforced
    }

    pub fn active_lease(&self) -> Option<&LicenseLease> {
        self.active_lease.as_ref()
    }

    /// Effective license tier at the current timestamp.
    pub fn effective_tier(&self) -> LicenseTier {
        self.effective_tier_at(unix_now())
    }

    pub fn effective_tier_at(&self, now_unix: u64) -> LicenseTier {
        match &self.active_lease {
            Some(lease) if now_unix <= lease.hard_deadline_unix() => lease.tier,
            _ => LicenseTier::Starter,
        }
    }

    /// Returns `true` if the feature is permitted (always permitted in dev mode when `!enforced`).
    pub fn can_use_feature(&self, feature: &str) -> bool {
        if !self.enforced {
            return true;
        }
        self.effective_tier().has_feature(feature)
    }

    /// Mint a signed `aeth_lic_v1.<b64url>.<hmac_sha256_hex>` lease token.
    pub fn mint_lease(&self, lease: &LicenseLease) -> String {
        let payload_json = lease.to_json().to_string();
        let payload_b64 = b64url_encode(payload_json.as_bytes());
        let mac = hmac_sha256(self.signing_secret.as_bytes(), payload_b64.as_bytes());
        let sig_hex = hex_encode(&mac);
        format!("{LICENSE_PREFIX}.{payload_b64}.{sig_hex}")
    }

    /// Verify token signature (constant-time), expiry + offline grace, and optional machine binding.
    pub fn verify_lease_token(&self, token: &str, now_unix: u64) -> Result<LicenseLease, String> {
        let trimmed = token.trim();
        let mut parts = trimmed.split('.');
        let prefix = parts
            .next()
            .ok_or_else(|| "malformed license token: missing prefix".to_string())?;
        let payload_b64 = parts
            .next()
            .ok_or_else(|| "malformed license token: missing payload".to_string())?;
        let sig_hex = parts
            .next()
            .ok_or_else(|| "malformed license token: missing signature".to_string())?;
        if parts.next().is_some() {
            return Err("malformed license token: unexpected extra segments".to_string());
        }
        if prefix != LICENSE_PREFIX {
            return Err(format!(
                "unsupported license prefix '{prefix}', expected '{LICENSE_PREFIX}'"
            ));
        }
        if payload_b64.is_empty() || sig_hex.len() != 64 {
            return Err("malformed license token: invalid segment lengths".to_string());
        }

        let provided_sig =
            hex_decode(sig_hex).map_err(|e| format!("invalid license signature hex: {e}"))?;
        let expected_sig = hmac_sha256(self.signing_secret.as_bytes(), payload_b64.as_bytes());
        if !constant_time_eq(&expected_sig, &provided_sig) {
            return Err("invalid license signature (tampered or wrong secret)".to_string());
        }

        let payload_bytes = b64url_decode(payload_b64)
            .map_err(|e| format!("invalid license payload encoding: {e}"))?;
        let payload_str = String::from_utf8(payload_bytes)
            .map_err(|e| format!("license payload is not valid UTF-8: {e}"))?;
        let payload_val: Value = serde_json::from_str(&payload_str)
            .map_err(|e| format!("license payload is not valid JSON: {e}"))?;
        let lease = LicenseLease::from_json(&payload_val)?;

        if lease.expires_at_unix < lease.issued_at_unix {
            return Err("license lease has expires_at_unix earlier than issued_at_unix".to_string());
        }

        let hard_deadline = lease.hard_deadline_unix();
        if now_unix > hard_deadline {
            return Err(format!(
                "license lease expired at {} (offline grace {} days ended at {})",
                lease.expires_at_unix, lease.offline_grace_days, hard_deadline
            ));
        }

        if let Some(ref bound_machine) = lease.machine_id {
            if bound_machine != &self.machine_id {
                return Err(format!(
                    "license machine_id mismatch: lease bound to '{bound_machine}', this machine is '{}'",
                    self.machine_id
                ));
            }
        }

        Ok(lease)
    }

    /// Verify and activate a signed license token, persisting it to disk.
    pub fn activate(&mut self, token: &str) -> Result<Value, String> {
        let now = unix_now();
        let lease = self.verify_lease_token(token, now)?;
        let clean_token = token.trim().to_string();

        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create license directory: {e}"))?;
        }
        let persisted = json!({
            "token": clean_token,
            "activated_at_unix": now,
            "machine_id": self.machine_id,
        });
        let serialized = serde_json::to_string_pretty(&persisted)
            .map_err(|e| format!("failed to serialize license store: {e}"))?;
        fs::write(&self.store_path, serialized)
            .map_err(|e| format!("failed to write license file: {e}"))?;

        self.active_token = Some(clean_token);
        self.active_lease = Some(lease);
        self.last_error = None;
        Ok(self.status_json())
    }

    /// Deactivate the active license and remove the persisted file.
    pub fn deactivate(&mut self) -> Result<Value, String> {
        self.active_token = None;
        self.active_lease = None;
        self.last_error = None;
        if self.store_path.exists() {
            fs::remove_file(&self.store_path)
                .map_err(|e| format!("failed to remove license file: {e}"))?;
        }
        Ok(self.status_json())
    }

    /// Return structured license status for Studio UI, MCP tools, and CLI.
    pub fn status_json(&self) -> Value {
        self.status_json_at(unix_now())
    }

    pub fn status_json_at(&self, now_unix: u64) -> Value {
        let (active, in_offline_grace, tier, expires_at_unix, days_remaining, lease_meta) =
            match &self.active_lease {
                Some(lease) if now_unix <= lease.hard_deadline_unix() => {
                    let in_grace = now_unix > lease.expires_at_unix;
                    let remaining_secs = lease.expires_at_unix.saturating_sub(now_unix);
                    let days_rem = if remaining_secs == 0 {
                        0
                    } else {
                        (remaining_secs + SECONDS_PER_DAY - 1) / SECONDS_PER_DAY
                    };
                    (
                        true,
                        in_grace,
                        lease.tier,
                        lease.expires_at_unix,
                        days_rem,
                        Some(lease),
                    )
                }
                _ => (false, false, LicenseTier::Starter, 0, 0, None),
            };

        json!({
            "enforced": self.enforced,
            "dev_mode": !self.enforced,
            "active": active,
            "in_offline_grace": in_offline_grace,
            "tier": tier.as_str(),
            "tier_name": tier.display_name(),
            "royalty_percent": tier.royalty_percent(),
            "features": tier.features_json(),
            "machine_id": self.machine_id,
            "customer_id": lease_meta.map(|l| l.customer_id.as_str()),
            "email": lease_meta.map(|l| l.email.as_str()),
            "seats": lease_meta.map(|l| l.seats).unwrap_or(1),
            "offline_grace_days": lease_meta.map(|l| l.offline_grace_days).unwrap_or(0),
            "expires_at_unix": expires_at_unix,
            "days_remaining": days_remaining,
            "store_path": self.store_path.to_string_lossy(),
            "last_error": self.last_error,
            "pricing_tiers": LicenseTier::pricing_tiers_json(),
        })
    }

    fn load_persisted(&mut self) {
        let Ok(raw) = fs::read_to_string(&self.store_path) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            self.last_error = Some("persisted license.json is corrupted".to_string());
            return;
        };
        let Some(token) = val.get("token").and_then(Value::as_str) else {
            return;
        };
        match self.verify_lease_token(token, unix_now()) {
            Ok(lease) => {
                self.active_token = Some(token.to_string());
                self.active_lease = Some(lease);
                self.last_error = None;
            }
            Err(err) => {
                self.active_token = None;
                self.active_lease = None;
                self.last_error = Some(err);
            }
        }
    }
}

impl Default for LicenseManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Current Unix timestamp in seconds.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Privacy-safe machine fingerprint: first 16 hex chars of SHA-256(hostname|os|arch).
pub fn compute_machine_id() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown-host".to_string());
    let material = format!(
        "{}|{}|{}",
        host.trim(),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let digest = Sha256::digest(material.as_bytes());
    hex_encode(&digest)[..16].to_string()
}

/// Default local persistence path for `license.json`.
pub fn default_license_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local).join("AetherEngine").join("license.json");
            }
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("aether-engine").join("license.json");
        }
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("aether-engine")
                .join("license.json");
        }
    }
    PathBuf::from("license.json")
}

/// Pure-Rust RFC 2104 HMAC-SHA256 using `sha2::Sha256`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let outer_hash = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_hash);
    out
}

/// Constant-time byte slice comparison to prevent signature timing side channels.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Lowercase hexadecimal encoder.
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Hexadecimal decoder (case-insensitive).
pub fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    if hex.len() % 2 != 0 {
        return Err("odd hex string length".to_string());
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(c: u8) -> Result<u8, String> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(format!("invalid hex character '{}'", c as char)),
    }
}

/// Pure-Rust RFC 4648 URL-safe Base64 encoder (no `=` padding).
pub fn b64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4 + 2) / 3);
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        _ => {}
    }
    out
}

/// Pure-Rust RFC 4648 URL-safe Base64 decoder (no padding required).
pub fn b64url_decode(input: &str) -> Result<Vec<u8>, String> {
    let stripped = input.trim_end_matches('=');
    let bytes = stripped.as_bytes();
    if bytes.len() % 4 == 1 {
        return Err("invalid base64url length".to_string());
    }
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let mut chunks = bytes.chunks_exact(4);
    for chunk in &mut chunks {
        let a = b64url_val(chunk[0])?;
        let b = b64url_val(chunk[1])?;
        let c = b64url_val(chunk[2])?;
        let d = b64url_val(chunk[3])?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    let rem = chunks.remainder();
    match rem.len() {
        2 => {
            let a = b64url_val(rem[0])?;
            let b = b64url_val(rem[1])?;
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let a = b64url_val(rem[0])?;
            let b = b64url_val(rem[1])?;
            let c = b64url_val(rem[2])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => {}
    }
    Ok(out)
}

fn b64url_val(c: u8) -> Result<u8, String> {
    match c {
        b'A'..=b'Z' => Ok(c - b'A'),
        b'a'..=b'z' => Ok(c - b'a' + 26),
        b'0'..=b'9' => Ok(c - b'0' + 52),
        b'-' => Ok(62),
        b'_' => Ok(63),
        _ => Err(format!("invalid base64url character '{}'", c as char)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_license_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "aether_lic_test_{}_{}_{}.json",
            name,
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn hmac_sha256_matches_rfc4231_test_case_2() {
        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex_encode(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn b64url_round_trips_all_lengths() {
        for input in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"{\"tier\":\"indie_pro\",\"seats\":1}",
            &[0u8, 255, 254, 251, 62, 63, 128, 127],
        ] {
            let encoded = b64url_encode(input);
            assert!(!encoded.contains('='));
            assert!(!encoded.contains('+'));
            assert!(!encoded.contains('/'));
            let decoded = b64url_decode(&encoded).expect("decode should succeed");
            assert_eq!(decoded, input);
        }
    }

    #[test]
    fn sign_verify_and_activate_deactivate_round_trip() {
        let path = temp_license_path("roundtrip");
        let mut mgr = LicenseManager::new_with_config(
            path.clone(),
            DEFAULT_DEV_LICENSE_SECRET.to_string(),
            "0123456789abcdef".to_string(),
            true,
        );
        let now = unix_now();
        let lease = LicenseLease {
            customer_id: "cus_indie_01".to_string(),
            email: "dev@studio.example".to_string(),
            tier: LicenseTier::IndiePro,
            issued_at_unix: now.saturating_sub(60),
            expires_at_unix: now + 30 * SECONDS_PER_DAY,
            offline_grace_days: 14,
            machine_id: Some("0123456789abcdef".to_string()),
            seats: 1,
        };
        let token = mgr.mint_lease(&lease);
        assert!(token.starts_with("aeth_lic_v1."));

        let verified = mgr
            .verify_lease_token(&token, now)
            .expect("valid lease must verify");
        assert_eq!(verified, lease);

        let status = mgr.activate(&token).expect("activate should succeed");
        assert_eq!(status["active"], true);
        assert_eq!(status["tier"], "indie_pro");
        assert_eq!(status["enforced"], true);
        assert_eq!(status["dev_mode"], false);
        assert!(status["days_remaining"].as_u64().unwrap_or(0) >= 29);

        // Reload from disk with a fresh manager to verify persistence.
        let reloaded = LicenseManager::new_with_config(
            path.clone(),
            DEFAULT_DEV_LICENSE_SECRET.to_string(),
            "0123456789abcdef".to_string(),
            true,
        );
        assert_eq!(reloaded.effective_tier(), LicenseTier::IndiePro);
        assert!(reloaded.can_use_feature("watermark_free_shipping"));
        assert!(!reloaded.can_use_feature("encrypted_apak"));

        let deactivated = mgr.deactivate().expect("deactivate should succeed");
        assert_eq!(deactivated["active"], false);
        assert_eq!(deactivated["tier"], "starter");
        assert!(!path.exists());
    }

    #[test]
    fn rejects_tampered_payload_or_signature() {
        let path = temp_license_path("tamper");
        let mgr = LicenseManager::new_with_config(
            path,
            "super-secret-key".to_string(),
            "aaaaaaaaaaaaaaaa".to_string(),
            true,
        );
        let now = 1_750_000_000;
        let lease = LicenseLease {
            customer_id: "cus_tamper".to_string(),
            email: "a@b.com".to_string(),
            tier: LicenseTier::IndiePro,
            issued_at_unix: now - 10,
            expires_at_unix: now + 86_400,
            offline_grace_days: 14,
            machine_id: None,
            seats: 1,
        };
        let token = mgr.mint_lease(&lease);
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);

        // Tamper payload: escalate tier to enterprise without re-signing.
        let mut fake = lease.clone();
        fake.tier = LicenseTier::Enterprise;
        let fake_b64 = b64url_encode(fake.to_json().to_string().as_bytes());
        let tampered_payload = format!("{}.{}.{}", parts[0], fake_b64, parts[2]);
        assert!(mgr.verify_lease_token(&tampered_payload, now).is_err());

        // Tamper signature last hex nibble.
        let last = parts[2].chars().last().unwrap();
        let flipped = if last == '0' { '1' } else { '0' };
        let bad_sig = format!("{}{}", &parts[2][..63], flipped);
        let tampered_sig = format!("{}.{}.{}", parts[0], parts[1], bad_sig);
        assert!(mgr.verify_lease_token(&tampered_sig, now).is_err());
    }

    #[test]
    fn enforces_expiry_and_offline_grace_window() {
        let path = temp_license_path("expiry");
        let mgr = LicenseManager::new_with_config(
            path,
            DEFAULT_DEV_LICENSE_SECRET.to_string(),
            "bbbbbbbbbbbbbbbb".to_string(),
            true,
        );
        let issued = 1_750_000_000;
        let expires = issued + 30 * SECONDS_PER_DAY;
        let lease = LicenseLease {
            customer_id: "cus_exp".to_string(),
            email: "exp@example.com".to_string(),
            tier: LicenseTier::IndiePro,
            issued_at_unix: issued,
            expires_at_unix: expires,
            offline_grace_days: 14,
            machine_id: None,
            seats: 1,
        };
        let token = mgr.mint_lease(&lease);

        // Before expiry: valid.
        assert!(mgr.verify_lease_token(&token, expires - 1).is_ok());
        // Inside 14-day offline grace window: still valid.
        assert!(mgr
            .verify_lease_token(&token, expires + 10 * SECONDS_PER_DAY)
            .is_ok());
        // Past 14-day offline grace window: rejected.
        let past_grace = expires + 14 * SECONDS_PER_DAY + 1;
        let err = mgr
            .verify_lease_token(&token, past_grace)
            .expect_err("must reject past offline grace");
        assert!(err.contains("expired"));
    }

    #[test]
    fn rejects_machine_binding_mismatch() {
        let path = temp_license_path("machine");
        let mgr = LicenseManager::new_with_config(
            path,
            DEFAULT_DEV_LICENSE_SECRET.to_string(),
            "1111222233334444".to_string(),
            true,
        );
        let now = 1_750_000_000;
        let lease = LicenseLease {
            customer_id: "cus_bound".to_string(),
            email: "bound@example.com".to_string(),
            tier: LicenseTier::Studio,
            issued_at_unix: now - 10,
            expires_at_unix: now + 86_400,
            offline_grace_days: 30,
            machine_id: Some("9999888877776666".to_string()),
            seats: 5,
        };
        let token = mgr.mint_lease(&lease);
        let err = mgr
            .verify_lease_token(&token, now)
            .expect_err("must reject mismatched machine_id");
        assert!(err.contains("machine_id mismatch"));
    }

    #[test]
    fn tier_feature_gates_match_pricing_matrix() {
        // Starter
        assert_eq!(LicenseTier::Starter.monthly_price_usd(), Some(0));
        assert!(LicenseTier::Starter.has_feature("full_studio"));
        assert!(LicenseTier::Starter.has_feature("byok_ai_agents"));
        assert!(LicenseTier::Starter.has_feature("splash_watermark_on_export"));
        assert!(!LicenseTier::Starter.has_feature("watermark_free_shipping"));
        assert!(!LicenseTier::Starter.has_feature("path_tracer_4k_ultra"));
        assert!(!LicenseTier::Starter.has_feature("encrypted_apak"));

        // IndiePro
        assert_eq!(LicenseTier::IndiePro.monthly_price_usd(), Some(29));
        assert!(!LicenseTier::IndiePro.has_feature("splash_watermark_on_export"));
        assert!(LicenseTier::IndiePro.has_feature("watermark_free_shipping"));
        assert!(LicenseTier::IndiePro.has_feature("path_tracer_4k_ultra"));
        assert!(LicenseTier::IndiePro.has_feature("batch_project_migration"));
        assert!(LicenseTier::IndiePro.has_feature("offline_signed_lease"));
        assert!(!LicenseTier::IndiePro.has_feature("console_c_abi_targets"));
        assert!(!LicenseTier::IndiePro.has_feature("encrypted_apak"));

        // Studio
        assert_eq!(LicenseTier::Studio.monthly_price_usd(), Some(99));
        assert!(LicenseTier::Studio.has_feature("console_c_abi_targets"));
        assert!(LicenseTier::Studio.has_feature("encrypted_apak"));
        assert!(LicenseTier::Studio.has_feature("multi_seat_workspace"));
        assert!(!LicenseTier::Studio.has_feature("sso"));

        // Enterprise
        assert_eq!(LicenseTier::Enterprise.monthly_price_usd(), None);
        assert!(LicenseTier::Enterprise.has_feature("sso"));
        assert!(LicenseTier::Enterprise.has_feature("dedicated_sla"));
        assert!(LicenseTier::Enterprise.has_feature("custom_binary_builds"));
    }
}
