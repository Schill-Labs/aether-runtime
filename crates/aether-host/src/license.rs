//! Proprietary offline-capable Ed25519 license lease verification, revocation,
//! release manifest verification, and feature gating.
//!
//! Token format:
//! `aeth_lic_v2.<base64url_no_pad(payload_json)>.<base64url_no_pad(ed25519_sig_64bytes)>`
//!
//! Signed payload bytes: UTF-8 bytes of `aeth_lic_v2.<payload_b64>`.
//! Client binaries embed ONLY the 32-byte Ed25519 public verifying key — never any
//! private signing key or shared secret.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha512};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

/// Canonical token prefix shared between `aether-host` and `saas/entitlements.mjs`.
pub const LICENSE_PREFIX: &str = "aeth_lic_v2";

/// Optional compile-time override for the 32-byte Ed25519 verifying key (64 hex chars).
pub const LICENSE_PUBLIC_KEY_HEX_ENV: &str = "AETHER_LICENSE_PUBLIC_KEY_HEX";

/// Environment variable toggling strict proprietary feature enforcement (`"1"` = enforced).
pub const LICENSE_ENFORCE_ENV: &str = "AETHER_LICENSE_ENFORCE";

/// Default dev Ed25519 public verifying key matching `saas/entitlements.mjs`'s dev keypair.
pub const DEFAULT_DEV_PUBLIC_KEY_HEX: &str =
    "e496da7379df07063406e9ec6edd29941670ad86c1bf60909f27ce1e5999f297";

const SECONDS_PER_DAY: u64 = 86_400;

/// Runtime opt-in (`"1"`/`"true"`) that lets a build WITHOUT a production verifying key trust the
/// public dev key. Never set this on a machine that should only accept production licences.
pub const LICENSE_ALLOW_DEV_KEY_ENV: &str = "AETHER_LICENSE_ALLOW_DEV_KEY";

/// Error text used when no production key is compiled in and the dev key is not permitted.
pub const NO_PRODUCTION_KEY_ERROR: &str = "no production licence key compiled in: set AETHER_LICENSE_PUBLIC_KEY_HEX at build time (or AETHER_LICENSE_ALLOW_DEV_KEY=1 for development only)";

/// Pure key-selection policy (testable without a release build).
///
/// * a non-empty production key (compile-time `AETHER_LICENSE_PUBLIC_KEY_HEX`) always wins;
/// * otherwise the public dev key is trusted only in debug builds or with an explicit opt-in;
/// * otherwise verification fails closed.
pub fn resolve_verifying_key(
    production_key_hex: Option<&str>,
    debug_build: bool,
    allow_dev_key: bool,
) -> Result<[u8; 32], String> {
    let prod = production_key_hex.map(str::trim).filter(|s| !s.is_empty());
    if let Some(hex_str) = prod {
        return parse_verifying_key_hex(hex_str);
    }
    if debug_build || allow_dev_key {
        return parse_verifying_key_hex(DEFAULT_DEV_PUBLIC_KEY_HEX);
    }
    Err(NO_PRODUCTION_KEY_ERROR.to_string())
}

fn env_flag_enabled(name: &str) -> bool {
    std::env::var(name)
        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Resolve the compiled-in verifying key using the real build profile and environment.
pub fn try_embedded_verifying_key() -> Result<[u8; 32], String> {
    resolve_verifying_key(
        option_env!("AETHER_LICENSE_PUBLIC_KEY_HEX"),
        cfg!(debug_assertions),
        env_flag_enabled(LICENSE_ALLOW_DEV_KEY_ENV),
    )
}

/// Like [`try_embedded_verifying_key`] but panics on failure. Prefer the `Result` form;
/// `LicenseManager::new` handles failure by failing closed instead of panicking.
pub fn embedded_verifying_key() -> [u8; 32] {
    try_embedded_verifying_key().unwrap_or_else(|e| panic!("{e}"))
}

/// Parse a 64-character hex string into a 32-byte Ed25519 verifying key.
pub fn parse_verifying_key_hex(hex_str: &str) -> Result<[u8; 32], String> {
    let bytes = hex_decode(hex_str.trim())
        .map_err(|e| format!("invalid Ed25519 public key hex: {e}"))?;
    let arr: [u8; 32] = bytes.try_into().map_err(|v: Vec<u8>| {
        format!(
            "invalid Ed25519 public key length: expected 32 bytes, got {}",
            v.len()
        )
    })?;
    Ok(arr)
}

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

/// Signed offline-capable `aeth_lic_v2` license lease payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseLease {
    pub version: u32,
    pub license_id: String,
    pub customer_id: String,
    pub email: String,
    pub tier: LicenseTier,
    pub machine_id: Option<String>,
    pub issued_at_unix: u64,
    pub expires_at_unix: u64,
    pub offline_grace_days: u64,
    pub seats: u32,
    pub features: Vec<String>,
}

impl LicenseLease {
    pub fn to_json(&self) -> Value {
        json!({
            "version": self.version,
            "license_id": self.license_id,
            "customer_id": self.customer_id,
            "email": self.email,
            "tier": self.tier.as_str(),
            "machine_id": self.machine_id,
            "issued_at_unix": self.issued_at_unix,
            "expires_at_unix": self.expires_at_unix,
            "offline_grace_days": self.offline_grace_days,
            "seats": self.seats,
            "features": self.features,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = v
            .as_object()
            .ok_or_else(|| "license payload must be a JSON object".to_string())?;

        let version = obj
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| "license payload missing version".to_string())?;
        if version != 2 {
            return Err(format!("unsupported license payload version {version}, expected 2"));
        }

        let license_id = obj
            .get("license_id")
            .or_else(|| obj.get("licenseId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "license payload missing license_id".to_string())?
            .to_string();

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
            .unwrap_or_else(|| tier.default_offline_grace_days() as u64);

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

        let features = obj
            .get("features")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        Ok(Self {
            version: 2,
            license_id,
            customer_id,
            email,
            tier,
            machine_id,
            issued_at_unix,
            expires_at_unix,
            offline_grace_days,
            seats,
            features,
        })
    }

    /// Hard expiration timestamp including offline grace window.
    pub fn hard_deadline_unix(&self) -> u64 {
        self.expires_at_unix
            .saturating_add(self.offline_grace_days.saturating_mul(SECONDS_PER_DAY))
    }
}

/// Artifact entry inside a signed `UpdateManifest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateArtifact {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
    pub url: String,
}

/// Ed25519-signed release update manifest matching `GET /api/updater/manifest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub product: String,
    pub version: String,
    pub channel: String,
    pub platform: String,
    pub published_at_utc: String,
    pub download_url: String,
    pub sha256: String,
    pub bytes: u64,
    #[serde(default)]
    pub release_notes: String,
    #[serde(default)]
    pub artifacts: Vec<UpdateArtifact>,
    pub signature_alg: String,
    #[serde(default)]
    pub public_key_hex: String,
    pub signature: String,
}

impl UpdateManifest {
    /// Canonical newline-delimited signing message shared byte-for-byte with `saas/entitlements.mjs`.
    pub fn canonical_signing_message(&self) -> String {
        let artifacts_line = self
            .artifacts
            .iter()
            .map(|a| format!("{}|{}|{}|{}", a.name, a.sha256, a.bytes, a.url))
            .collect::<Vec<_>>()
            .join(";");
        format!(
            "aether_update_v1\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            self.product,
            self.version,
            self.channel,
            self.platform,
            self.published_at_utc,
            self.download_url,
            self.sha256,
            self.bytes,
            artifacts_line
        )
    }
}

/// Compute lowercase hexadecimal SHA-256 digest of a byte slice.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex_encode(&digest)
}

/// Verify a byte slice against an expected 64-character SHA-256 hex digest (constant-time).
pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let expected = hex_decode(expected_hex.trim())
        .map_err(|e| format!("invalid expected SHA-256 hex: {e}"))?;
    if expected.len() != 32 {
        return Err(format!(
            "expected 32-byte SHA-256 hex digest, got {} bytes",
            expected.len()
        ));
    }
    let actual = Sha256::digest(bytes);
    if !constant_time_eq(&actual, &expected) {
        return Err(format!(
            "SHA-256 mismatch: expected {}, got {}",
            expected_hex.trim().to_ascii_lowercase(),
            hex_encode(&actual)
        ));
    }
    Ok(())
}

/// Verify a JSON `UpdateManifest` against a trusted 32-byte Ed25519 verifying key.
pub fn verify_update_manifest_json(
    json: &str,
    verifying_key: &[u8; 32],
) -> Result<UpdateManifest, String> {
    let manifest: UpdateManifest = serde_json::from_str(json)
        .map_err(|e| format!("invalid UpdateManifest JSON: {e}"))?;

    if manifest.version.trim().is_empty() {
        return Err("UpdateManifest missing version".to_string());
    }
    if !manifest.signature_alg.trim().eq_ignore_ascii_case("ed25519") {
        return Err(format!(
            "unsupported UpdateManifest signature_alg '{}', expected 'ed25519' (Ed25519)",
            manifest.signature_alg
        ));
    }

    if !manifest.public_key_hex.trim().is_empty() {
        let declared = parse_verifying_key_hex(&manifest.public_key_hex)?;
        if !constant_time_eq(&declared, verifying_key) {
            return Err(
                "UpdateManifest Ed25519 public_key_hex does not match trusted verifying key"
                    .to_string(),
            );
        }
    }

    validate_sha256_hex_format(&manifest.sha256, "manifest.sha256")?;
    for art in &manifest.artifacts {
        validate_sha256_hex_format(&art.sha256, &format!("artifact '{}' sha256", art.name))?;
    }

    let sig_arr = decode_ed25519_sig_b64url(&manifest.signature)?;
    let msg = manifest.canonical_signing_message();
    ed25519_verify(verifying_key, msg.as_bytes(), &sig_arr)?;
    Ok(manifest)
}

fn validate_sha256_hex_format(hex_str: &str, label: &str) -> Result<(), String> {
    let clean = hex_str.trim();
    let decoded = hex_decode(clean).map_err(|e| format!("invalid {label}: {e}"))?;
    if decoded.len() != 32 {
        return Err(format!(
            "invalid {label}: expected 32-byte hex digest, got {} bytes",
            decoded.len()
        ));
    }
    Ok(())
}

fn decode_ed25519_sig_b64url(sig_b64: &str) -> Result<[u8; 64], String> {
    let trimmed = sig_b64.trim();
    if trimmed.is_empty() || trimmed.contains('=') {
        return Err("malformed Ed25519 license signature encoding".to_string());
    }
    let sig_bytes = b64url_decode(trimmed)
        .map_err(|e| format!("malformed Ed25519 license signature: {e}"))?;
    sig_bytes.try_into().map_err(|v: Vec<u8>| {
        format!(
            "malformed Ed25519 signature length: expected 64 bytes, got {}",
            v.len()
        )
    })
}

fn revocations_path_for(store_path: &Path) -> PathBuf {
    let fname = store_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("license.json");
    store_path.with_file_name(format!("{fname}.revocations.json"))
}

/// Manages local proprietary license activation, verification, revocation, and feature gates.
#[derive(Debug, Clone)]
pub struct LicenseManager {
    store_path: PathBuf,
    revocations_path: PathBuf,
    verifying_key: [u8; 32],
    machine_id: String,
    enforced: bool,
    /// Set when no trustworthy verifying key is available; every verification then fails closed.
    key_error: Option<String>,
    revoked_license_ids: BTreeSet<String>,
    active_token: Option<String>,
    active_lease: Option<LicenseLease>,
    last_error: Option<String>,
}

impl LicenseManager {
    /// Construct a manager using the standard OS app-data path and compiled-in Ed25519 verifying key.
    pub fn new() -> Self {
        Self::new_with_path(default_license_path())
    }

    /// Construct a manager backed by a specific persistence path (ideal for unit tests).
    pub fn new_with_path(path: PathBuf) -> Self {
        let enforced = std::env::var(LICENSE_ENFORCE_ENV)
            .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let machine_id = compute_machine_id();
        match try_embedded_verifying_key() {
            Ok(key) => Self::new_with_config(path, key, machine_id, enforced),
            Err(e) => Self::build(path, [0u8; 32], Some(e), machine_id, enforced),
        }
    }

    /// Construct a manager with explicit 32-byte Ed25519 verifying key, machine ID, and enforcement flag.
    pub fn new_with_config(
        path: PathBuf,
        verifying_key: [u8; 32],
        machine_id: String,
        enforced: bool,
    ) -> Self {
        Self::build(path, verifying_key, None, machine_id, enforced)
    }

    fn build(
        path: PathBuf,
        verifying_key: [u8; 32],
        key_error: Option<String>,
        machine_id: String,
        enforced: bool,
    ) -> Self {
        let revocations_path = revocations_path_for(&path);
        let mut mgr = Self {
            store_path: path,
            revocations_path,
            verifying_key,
            machine_id,
            enforced,
            key_error,
            revoked_license_ids: BTreeSet::new(),
            active_token: None,
            active_lease: None,
            last_error: None,
        };
        mgr.load_revocations();
        mgr.load_persisted();
        mgr
    }

    /// Override the trusted Ed25519 verifying key (for tests), re-validating any persisted lease.
    pub fn with_verifying_key(mut self, pk: [u8; 32]) -> Self {
        self.verifying_key = pk;
        self.key_error = None;
        self.active_token = None;
        self.active_lease = None;
        self.load_persisted();
        self
    }

    /// Toggle strict feature enforcement (`true` = enforce tier gates).
    pub fn with_enforced(mut self, enforced: bool) -> Self {
        self.enforced = enforced;
        self
    }

    pub fn set_enforced(&mut self, enforced: bool) {
        self.enforced = enforced;
    }

    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    pub fn verifying_key(&self) -> &[u8; 32] {
        &self.verifying_key
    }

    pub fn verifying_key_hex(&self) -> String {
        hex_encode(&self.verifying_key)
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

    /// Return `true` if `license_id` has been revoked locally.
    pub fn is_revoked(&self, license_id: &str) -> bool {
        let clean = license_id.trim();
        !clean.is_empty() && self.revoked_license_ids.contains(clean)
    }

    /// List all locally revoked `license_id` values.
    pub fn revoked_license_ids(&self) -> Vec<String> {
        self.revoked_license_ids.iter().cloned().collect()
    }

    /// Revoke a `license_id`, persist the revocation list, and clear matching active lease.
    pub fn revoke_license_id(&mut self, license_id: &str) -> Result<(), String> {
        let clean = license_id.trim();
        if clean.is_empty() {
            return Err("license_id must not be empty".to_string());
        }
        self.revoked_license_ids.insert(clean.to_string());
        self.save_revocations()?;
        if self
            .active_lease
            .as_ref()
            .is_some_and(|l| l.license_id == clean)
        {
            self.active_token = None;
            self.active_lease = None;
            self.last_error = Some(format!("license '{clean}' has been revoked"));
        }
        Ok(())
    }

    /// Effective license tier at the current timestamp.
    pub fn effective_tier(&self) -> LicenseTier {
        self.effective_tier_at(unix_now())
    }

    pub fn effective_tier_at(&self, now_unix: u64) -> LicenseTier {
        match &self.active_lease {
            Some(lease)
                if now_unix <= lease.hard_deadline_unix()
                    && !self.is_revoked(&lease.license_id) =>
            {
                lease.tier
            }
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

    /// Verify Ed25519 signature, revocation status, expiry + offline grace, and machine binding.
    pub fn verify_lease_token(&self, token: &str, now_unix: u64) -> Result<LicenseLease, String> {
        if let Some(e) = &self.key_error {
            return Err(e.clone());
        }
        let trimmed = token.trim();
        let mut parts = trimmed.split('.');
        let prefix = parts
            .next()
            .ok_or_else(|| "malformed license token: missing prefix".to_string())?;
        let payload_b64 = parts
            .next()
            .ok_or_else(|| "malformed license token: missing payload".to_string())?;
        let sig_b64 = parts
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
        if payload_b64.is_empty() {
            return Err("malformed license token: empty payload".to_string());
        }

        let sig_arr = decode_ed25519_sig_b64url(sig_b64)?;
        let signing_input = format!("{LICENSE_PREFIX}.{payload_b64}");
        ed25519_verify(&self.verifying_key, signing_input.as_bytes(), &sig_arr)?;

        let payload_bytes = b64url_decode(payload_b64)
            .map_err(|e| format!("invalid license payload encoding: {e}"))?;
        let payload_str = String::from_utf8(payload_bytes)
            .map_err(|e| format!("license payload is not valid UTF-8: {e}"))?;
        let payload_val: Value = serde_json::from_str(&payload_str)
            .map_err(|e| format!("license payload is not valid JSON: {e}"))?;
        let lease = LicenseLease::from_json(&payload_val)?;

        if self.is_revoked(&lease.license_id) {
            return Err(format!("license '{}' has been revoked", lease.license_id));
        }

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

    /// Verify and activate a signed `aeth_lic_v2` license token, persisting it to disk.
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

    /// Deactivate the active license and remove the persisted file (revocations survive).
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
                Some(lease)
                    if now_unix <= lease.hard_deadline_unix()
                        && !self.is_revoked(&lease.license_id) =>
                {
                    let in_grace = now_unix > lease.expires_at_unix;
                    let remaining_secs = lease.expires_at_unix.saturating_sub(now_unix);
                    let days_rem = remaining_secs.div_ceil(SECONDS_PER_DAY);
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
            "license_id": lease_meta.map(|l| l.license_id.as_str()),
            "customer_id": lease_meta.map(|l| l.customer_id.as_str()),
            "email": lease_meta.map(|l| l.email.as_str()),
            "seats": lease_meta.map(|l| l.seats).unwrap_or(1),
            "offline_grace_days": lease_meta.map(|l| l.offline_grace_days).unwrap_or(0),
            "expires_at_unix": expires_at_unix,
            "days_remaining": days_remaining,
            "revoked_count": self.revoked_license_ids.len(),
            "verifying_key_hex": self.verifying_key_hex(),
            "store_path": self.store_path.to_string_lossy(),
            "last_error": self.last_error,
            "pricing_tiers": LicenseTier::pricing_tiers_json(),
        })
    }

    fn load_revocations(&mut self) {
        let Ok(raw) = fs::read_to_string(&self.revocations_path) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return;
        };
        if let Some(arr) = val.get("revoked_ids").and_then(Value::as_array) {
            for item in arr {
                if let Some(id) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    self.revoked_license_ids.insert(id.to_string());
                }
            }
        }
    }

    fn save_revocations(&self) -> Result<(), String> {
        if let Some(parent) = self.revocations_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create revocations directory: {e}"))?;
        }
        let ids: Vec<&str> = self.revoked_license_ids.iter().map(String::as_str).collect();
        let payload = json!({
            "updated_at_unix": unix_now(),
            "revoked_ids": ids,
        });
        let serialized = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("failed to serialize revocations: {e}"))?;
        fs::write(&self.revocations_path, serialized)
            .map_err(|e| format!("failed to write revocations file: {e}"))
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

// ============================================================================
// Pure-Rust RFC 8032 Ed25519 Verification (using `sha2::Sha512`)
// ============================================================================

const MASK51: u64 = (1u64 << 51) - 1;

/// Field element in GF(2^255 - 19), radix 2^51.
#[derive(Clone, Copy, Debug)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Self = Self([0, 0, 0, 0, 0]);
    const ONE: Self = Self([1, 0, 0, 0, 0]);

    /// Curve parameter d = -121665 / 121666 mod p.
    const EDWARDS_D: Self = Self([
        929955233495203,
        466365720129213,
        1662059464998953,
        2033849074728123,
        1442794654840575,
    ]);

    /// 2 * d mod p.
    const EDWARDS_2D: Self = Self([
        1859910466990425,
        932731440258426,
        1072319116312658,
        1815898335770999,
        633789495995903,
    ]);

    /// sqrt(-1) = 2^((p - 1) / 4) mod p.
    const SQRT_M1: Self = Self([
        1718705420411056,
        234908883556509,
        2233514472574048,
        2117202627021982,
        765476049583133,
    ]);

    #[inline]
    fn carry_reduce(mut h: [u64; 5]) -> Self {
        for _ in 0..2 {
            let c0 = h[0] >> 51;
            h[0] &= MASK51;
            h[1] += c0;
            let c1 = h[1] >> 51;
            h[1] &= MASK51;
            h[2] += c1;
            let c2 = h[2] >> 51;
            h[2] &= MASK51;
            h[3] += c2;
            let c3 = h[3] >> 51;
            h[3] &= MASK51;
            h[4] += c3;
            let c4 = h[4] >> 51;
            h[4] &= MASK51;
            h[0] += c4 * 19;
        }
        Self(h)
    }

    fn from_bytes(b: &[u8; 32]) -> Self {
        let l0 = u64::from_le_bytes(b[0..8].try_into().unwrap());
        let l1 = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let l2 = u64::from_le_bytes(b[16..24].try_into().unwrap());
        let l3 = u64::from_le_bytes(b[24..32].try_into().unwrap());

        let h0 = l0 & MASK51;
        let h1 = ((l0 >> 51) | (l1 << 13)) & MASK51;
        let h2 = ((l1 >> 38) | (l2 << 26)) & MASK51;
        let h3 = ((l2 >> 25) | (l3 << 39)) & MASK51;
        let h4 = (l3 >> 12) & MASK51;
        Self([h0, h1, h2, h3, h4])
    }

    fn to_bytes(self) -> [u8; 32] {
        let mut h = Self::carry_reduce(self.0).0;
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;

        h[0] += 19 * q;
        let c0 = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c0;
        let c1 = h[1] >> 51;
        h[1] &= MASK51;
        h[2] += c1;
        let c2 = h[2] >> 51;
        h[2] &= MASK51;
        h[3] += c2;
        let c3 = h[3] >> 51;
        h[3] &= MASK51;
        h[4] += c3;
        h[4] &= MASK51;

        let l0 = h[0] | (h[1] << 51);
        let l1 = (h[1] >> 13) | (h[2] << 38);
        let l2 = (h[2] >> 26) | (h[3] << 25);
        let l3 = (h[3] >> 39) | (h[4] << 12);

        let mut out = [0u8; 32];
        out[0..8].copy_from_slice(&l0.to_le_bytes());
        out[8..16].copy_from_slice(&l1.to_le_bytes());
        out[16..24].copy_from_slice(&l2.to_le_bytes());
        out[24..32].copy_from_slice(&l3.to_le_bytes());
        out
    }

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::carry_reduce([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
            self.0[4] + rhs.0[4],
        ])
    }

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        // Add 4*p to prevent underflow for reduced or slightly unreduced inputs.
        const P4_0: u64 = (1u64 << 53) - 76;
        const P4_1: u64 = (1u64 << 53) - 4;
        Self::carry_reduce([
            self.0[0] + P4_0 - rhs.0[0],
            self.0[1] + P4_1 - rhs.0[1],
            self.0[2] + P4_1 - rhs.0[2],
            self.0[3] + P4_1 - rhs.0[3],
            self.0[4] + P4_1 - rhs.0[4],
        ])
    }

    #[inline]
    fn neg(self) -> Self {
        Self::ZERO.sub(self)
    }

    fn mul(self, rhs: Self) -> Self {
        let a0 = self.0[0] as u128;
        let a1 = self.0[1] as u128;
        let a2 = self.0[2] as u128;
        let a3 = self.0[3] as u128;
        let a4 = self.0[4] as u128;

        let b0 = rhs.0[0] as u128;
        let b1 = rhs.0[1] as u128;
        let b2 = rhs.0[2] as u128;
        let b3 = rhs.0[3] as u128;
        let b4 = rhs.0[4] as u128;

        let b1_19 = b1 * 19;
        let b2_19 = b2 * 19;
        let b3_19 = b3 * 19;
        let b4_19 = b4 * 19;

        let mut t0 = a0 * b0 + a1 * b4_19 + a2 * b3_19 + a3 * b2_19 + a4 * b1_19;
        let mut t1 = a0 * b1 + a1 * b0 + a2 * b4_19 + a3 * b3_19 + a4 * b2_19;
        let mut t2 = a0 * b2 + a1 * b1 + a2 * b0 + a3 * b4_19 + a4 * b3_19;
        let mut t3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + a4 * b4_19;
        let mut t4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

        let r0 = (t0 as u64) & MASK51;
        t1 += t0 >> 51;
        let r1 = (t1 as u64) & MASK51;
        t2 += t1 >> 51;
        let r2 = (t2 as u64) & MASK51;
        t3 += t2 >> 51;
        let r3 = (t3 as u64) & MASK51;
        t4 += t3 >> 51;
        let r4 = (t4 as u64) & MASK51;
        t0 = (r0 as u128) + (t4 >> 51) * 19;
        let r0 = (t0 as u64) & MASK51;
        let r1 = r1 + ((t0 >> 51) as u64);

        Self::carry_reduce([r0, r1, r2, r3, r4])
    }

    #[inline]
    fn sq(self) -> Self {
        self.mul(self)
    }

    /// Compute `self^((p - 5) / 8) = self^(2^252 - 3)` using standard addition chain.
    fn pow22523(self) -> Self {
        let mut t0 = self.sq();
        let mut t1 = t0.sq().sq();
        t1 = self.mul(t1);
        t0 = t0.mul(t1);
        let t0 = t0.sq();
        let t0 = t1.mul(t0);
        let mut t1 = t0.sq();
        for _ in 1..5 {
            t1 = t1.sq();
        }
        let t0 = t1.mul(t0);
        let mut t1 = t0.sq();
        for _ in 1..10 {
            t1 = t1.sq();
        }
        let t1 = t1.mul(t0);
        let mut t2 = t1.sq();
        for _ in 1..20 {
            t2 = t2.sq();
        }
        let t1 = t2.mul(t1);
        let mut t1 = t1.sq();
        for _ in 1..10 {
            t1 = t1.sq();
        }
        let t0 = t1.mul(t0);
        let mut t1 = t0.sq();
        for _ in 1..50 {
            t1 = t1.sq();
        }
        let t1 = t1.mul(t0);
        let mut t2 = t1.sq();
        for _ in 1..100 {
            t2 = t2.sq();
        }
        let t1 = t2.mul(t1);
        let mut t1 = t1.sq();
        for _ in 1..50 {
            t1 = t1.sq();
        }
        let t0 = t1.mul(t0);
        let t0 = t0.sq().sq();
        t0.mul(self)
    }

    /// Compute `self^(p - 2) mod p` (multiplicative inverse for nonzero `self`).
    fn invert(self) -> Self {
        let mut t0 = self.sq();
        let mut t1 = t0.sq().sq();
        t1 = self.mul(t1);
        t0 = t0.mul(t1);
        let t2 = t0.sq();
        t1 = t1.mul(t2);
        let mut t2 = t1.sq();
        for _ in 1..5 {
            t2 = t2.sq();
        }
        t1 = t2.mul(t1);
        let mut t2 = t1.sq();
        for _ in 1..10 {
            t2 = t2.sq();
        }
        t2 = t2.mul(t1);
        let mut t3 = t2.sq();
        for _ in 1..20 {
            t3 = t3.sq();
        }
        t2 = t3.mul(t2);
        let mut t2 = t2.sq();
        for _ in 1..10 {
            t2 = t2.sq();
        }
        t1 = t2.mul(t1);
        let mut t2 = t1.sq();
        for _ in 1..50 {
            t2 = t2.sq();
        }
        t2 = t2.mul(t1);
        let mut t3 = t2.sq();
        for _ in 1..100 {
            t3 = t3.sq();
        }
        t2 = t3.mul(t2);
        let mut t2 = t2.sq();
        for _ in 1..50 {
            t2 = t2.sq();
        }
        t1 = t2.mul(t1);
        let mut t1 = t1.sq();
        for _ in 1..5 {
            t1 = t1.sq();
        }
        t1.mul(t0)
    }

    fn is_zero(self) -> bool {
        self.to_bytes() == [0u8; 32]
    }

    fn is_negative(self) -> bool {
        (self.to_bytes()[0] & 1) == 1
    }

    fn eq_ct(self, other: Self) -> bool {
        constant_time_eq(&self.to_bytes(), &other.to_bytes())
    }

    fn conditional_select(a: Self, b: Self, choice: u8) -> Self {
        let mask = 0u64.wrapping_sub((choice & 1) as u64);
        Self([
            a.0[0] ^ (mask & (a.0[0] ^ b.0[0])),
            a.0[1] ^ (mask & (a.0[1] ^ b.0[1])),
            a.0[2] ^ (mask & (a.0[2] ^ b.0[2])),
            a.0[3] ^ (mask & (a.0[3] ^ b.0[3])),
            a.0[4] ^ (mask & (a.0[4] ^ b.0[4])),
        ])
    }
}

/// Extended twisted Edwards point `(X, Y, Z, T)` on Ed25519 (`-x^2 + y^2 = 1 + d*x^2*y^2`).
#[derive(Clone, Copy, Debug)]
struct ExtPoint {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl ExtPoint {
    const IDENTITY: Self = Self {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    /// RFC 8032 §5.1 Ed25519 basepoint B (compressed `58666666...66`).
    fn basepoint() -> Self {
        let mut b_bytes = [0x66u8; 32];
        b_bytes[0] = 0x58;
        Self::decompress(&b_bytes).expect("Ed25519 basepoint must decompress")
    }

    fn decompress(bytes: &[u8; 32]) -> Result<Self, String> {
        let sign_bit = (bytes[31] >> 7) & 1;
        let mut y_bytes = *bytes;
        y_bytes[31] &= 0x7f;

        let y = Fe::from_bytes(&y_bytes);
        if !constant_time_eq(&y.to_bytes(), &y_bytes) {
            return Err("invalid Ed25519 point: non-canonical y coordinate".to_string());
        }

        let y2 = y.sq();
        let u = y2.sub(Fe::ONE);
        let v = Fe::EDWARDS_D.mul(y2).add(Fe::ONE);

        // Candidate x = u * v^3 * (u * v^7)^((p - 5) / 8)
        let v3 = v.sq().mul(v);
        let v7 = v3.sq().mul(v);
        let uv3 = u.mul(v3);
        let uv7 = u.mul(v7);
        let mut x = uv3.mul(uv7.pow22523());

        let vx2 = v.mul(x.sq());
        if vx2.eq_ct(u) {
            // x is valid
        } else if vx2.eq_ct(u.neg()) {
            x = x.mul(Fe::SQRT_M1);
        } else {
            return Err("invalid Ed25519 point: coordinate not on curve".to_string());
        }

        if x.is_zero() && sign_bit == 1 {
            return Err("invalid Ed25519 point: negative zero x".to_string());
        }
        if (x.is_negative() as u8) != sign_bit {
            x = x.neg();
        }

        Ok(Self {
            x,
            y,
            z: Fe::ONE,
            t: x.mul(y),
        })
    }

    fn compress(self) -> [u8; 32] {
        let z_inv = self.z.invert();
        let x = self.x.mul(z_inv);
        let y = self.y.mul(z_inv);
        let mut out = y.to_bytes();
        if x.is_negative() {
            out[31] |= 0x80;
        }
        out
    }

    fn neg(self) -> Self {
        Self {
            x: self.x.neg(),
            y: self.y,
            z: self.z,
            t: self.t.neg(),
        }
    }

    fn add(self, rhs: Self) -> Self {
        let a = self.y.sub(self.x).mul(rhs.y.sub(rhs.x));
        let b = self.y.add(self.x).mul(rhs.y.add(rhs.x));
        let c = self.t.mul(Fe::EDWARDS_2D).mul(rhs.t);
        let d = self.z.mul(rhs.z);
        let d = d.add(d);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn double(self) -> Self {
        let a = self.x.sq();
        let b = self.y.sq();
        let c = self.z.sq();
        let c = c.add(c);
        let d = a.neg();
        let e = self.x.add(self.y).sq().sub(a).sub(b);
        let g = d.add(b);
        let f = g.sub(c);
        let h = d.sub(b);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn conditional_select(a: Self, b: Self, choice: u8) -> Self {
        Self {
            x: Fe::conditional_select(a.x, b.x, choice),
            y: Fe::conditional_select(a.y, b.y, choice),
            z: Fe::conditional_select(a.z, b.z, choice),
            t: Fe::conditional_select(a.t, b.t, choice),
        }
    }

    fn scalar_mul(self, scalar_le: &[u8; 32]) -> Self {
        let mut acc = Self::IDENTITY;
        let mut addend = self;
        for byte in scalar_le {
            for bit in 0..8 {
                let take = (*byte >> bit) & 1;
                let sum = acc.add(addend);
                acc = Self::conditional_select(acc, sum, take);
                addend = addend.double();
            }
        }
        acc
    }
}

/// Group order L = 2^252 + 27742317777372353535851937790883648493 (little-endian 64-bit limbs).
const ED25519_L_WORDS: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
];

fn words_ge(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] > b[i] {
            return true;
        }
        if a[i] < b[i] {
            return false;
        }
    }
    true
}

fn words_sub(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut borrow = 0u128;
    for i in 0..4 {
        let lhs = a[i] as u128;
        let rhs = (b[i] as u128) + borrow;
        if lhs >= rhs {
            out[i] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            out[i] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        }
    }
    out
}

fn is_canonical_scalar(s: &[u8; 32]) -> bool {
    let words = [
        u64::from_le_bytes(s[0..8].try_into().unwrap()),
        u64::from_le_bytes(s[8..16].try_into().unwrap()),
        u64::from_le_bytes(s[16..24].try_into().unwrap()),
        u64::from_le_bytes(s[24..32].try_into().unwrap()),
    ];
    !words_ge(&words, &ED25519_L_WORDS)
}

fn scalar_reduce_512(hash: &[u8; 64]) -> [u8; 32] {
    let mut acc = [0u64; 4];
    for byte in hash.iter().rev() {
        for bit in (0..8).rev() {
            let b = ((*byte >> bit) & 1) as u64;
            let c0 = acc[0] >> 63;
            let c1 = acc[1] >> 63;
            let c2 = acc[2] >> 63;
            acc[0] = (acc[0] << 1) | b;
            acc[1] = (acc[1] << 1) | c0;
            acc[2] = (acc[2] << 1) | c1;
            acc[3] = (acc[3] << 1) | c2;
            if words_ge(&acc, &ED25519_L_WORDS) {
                acc = words_sub(acc, ED25519_L_WORDS);
            }
        }
    }
    let mut out = [0u8; 32];
    out[0..8].copy_from_slice(&acc[0].to_le_bytes());
    out[8..16].copy_from_slice(&acc[1].to_le_bytes());
    out[16..24].copy_from_slice(&acc[2].to_le_bytes());
    out[24..32].copy_from_slice(&acc[3].to_le_bytes());
    out
}

/// Verify an RFC 8032 Ed25519 signature over `message` using a 32-byte compressed `public_key`.
pub fn ed25519_verify(
    public_key: &[u8; 32],
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), String> {
    let a_point = ExtPoint::decompress(public_key)
        .map_err(|e| format!("Ed25519 public key error: {e}"))?;

    let mut r_bytes = [0u8; 32];
    let mut s_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&signature[..32]);
    s_bytes.copy_from_slice(&signature[32..]);

    if !is_canonical_scalar(&s_bytes) {
        return Err("invalid Ed25519 signature: non-canonical scalar S".to_string());
    }
    let _r_point = ExtPoint::decompress(&r_bytes)
        .map_err(|e| format!("invalid Ed25519 signature R point: {e}"))?;

    let mut h = Sha512::new();
    h.update(r_bytes);
    h.update(public_key);
    h.update(message);
    let h_bytes: [u8; 64] = h.finalize().into();
    let k = scalar_reduce_512(&h_bytes);

    let sb = ExtPoint::basepoint().scalar_mul(&s_bytes);
    let neg_ka = a_point.neg().scalar_mul(&k);
    let check_r = sb.add(neg_ka).compress();

    if !constant_time_eq(&check_r, &r_bytes) {
        return Err(
            "invalid Ed25519 signature (tampered payload, bad signature, or wrong verifying key)"
                .to_string(),
        );
    }
    Ok(())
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
    if !hex.len().is_multiple_of(2) {
        return Err("odd hex string length".to_string());
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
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
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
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
    let (chunks, rem) = bytes.as_chunks::<4>();
    for chunk in chunks {
        let a = b64url_val(chunk[0])?;
        let b = b64url_val(chunk[1])?;
        let c = b64url_val(chunk[2])?;
        let d = b64url_val(chunk[3])?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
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

    #[test]
    fn key_policy_release_without_production_key_rejects_dev_key() {
        let err = resolve_verifying_key(None, false, false).unwrap_err();
        assert!(err.contains("no production licence key compiled in"), "{err}");
        let err = resolve_verifying_key(Some("  "), false, false).unwrap_err();
        assert!(err.contains("no production licence key compiled in"), "{err}");
    }

    #[test]
    fn key_policy_dev_key_allowed_in_debug_or_with_opt_in() {
        let dev = parse_verifying_key_hex(DEFAULT_DEV_PUBLIC_KEY_HEX).unwrap();
        assert_eq!(resolve_verifying_key(None, true, false).unwrap(), dev);
        assert_eq!(resolve_verifying_key(None, false, true).unwrap(), dev);
    }

    #[test]
    fn key_policy_production_key_wins_and_is_accepted_in_release() {
        let prod_hex = "11".repeat(32);
        let prod = parse_verifying_key_hex(&prod_hex).unwrap();
        assert_eq!(resolve_verifying_key(Some(&prod_hex), false, false).unwrap(), prod);
        assert_eq!(resolve_verifying_key(Some(&prod_hex), true, true).unwrap(), prod);
        assert!(resolve_verifying_key(Some("zz"), false, false).is_err());
    }

    #[test]
    fn manager_without_trusted_key_fails_closed() {
        let path = temp_license_path("failclosed");
        let m = LicenseManager::build(
            path,
            [0u8; 32],
            Some(NO_PRODUCTION_KEY_ERROR.to_string()),
            "m".to_string(),
            true,
        );
        let err = m.verify_lease_token("aeth_lic_v2.e30.AAAA", unix_now()).unwrap_err();
        assert!(err.contains("no production licence key compiled in"), "{err}");
    }

    fn temp_license_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        p.push(format!(
            "aether_lic_test_{}_{}_{}.json",
            name,
            std::process::id(),
            nanos
        ));
        let _ = fs::remove_file(&p);
        let _ = fs::remove_file(revocations_path_for(&p));
        p
    }

    // Test-only RFC 8032 §5.1.5 / §5.1.6 Ed25519 keygen & signing (never compiled into release/non-test builds).
    fn scalar_add_mul_mod_l(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
        // Compute (a * b + c) mod L using schoolbook 512-bit product + 512-bit reduction.
        let mut prod = [0u64; 8];
        let aw = [
            u64::from_le_bytes(a[0..8].try_into().unwrap()) as u128,
            u64::from_le_bytes(a[8..16].try_into().unwrap()) as u128,
            u64::from_le_bytes(a[16..24].try_into().unwrap()) as u128,
            u64::from_le_bytes(a[24..32].try_into().unwrap()) as u128,
        ];
        let bw = [
            u64::from_le_bytes(b[0..8].try_into().unwrap()) as u128,
            u64::from_le_bytes(b[8..16].try_into().unwrap()) as u128,
            u64::from_le_bytes(b[16..24].try_into().unwrap()) as u128,
            u64::from_le_bytes(b[24..32].try_into().unwrap()) as u128,
        ];
        for (i, &ai) in aw.iter().enumerate() {
            let mut carry = 0u128;
            for (j, &bj) in bw.iter().enumerate() {
                let cur = (prod[i + j] as u128) + ai * bj + carry;
                prod[i + j] = cur as u64;
                carry = cur >> 64;
            }
            prod[i + 4] = prod[i + 4].wrapping_add(carry as u64);
        }
        let cw = [
            u64::from_le_bytes(c[0..8].try_into().unwrap()) as u128,
            u64::from_le_bytes(c[8..16].try_into().unwrap()) as u128,
            u64::from_le_bytes(c[16..24].try_into().unwrap()) as u128,
            u64::from_le_bytes(c[24..32].try_into().unwrap()) as u128,
        ];
        let mut carry = 0u128;
        for i in 0..4 {
            let cur = (prod[i] as u128) + cw[i] + carry;
            prod[i] = cur as u64;
            carry = cur >> 64;
        }
        for limb in prod.iter_mut().skip(4) {
            let cur = (*limb as u128) + carry;
            *limb = cur as u64;
            carry = cur >> 64;
        }
        let mut buf = [0u8; 64];
        for (i, &w) in prod.iter().enumerate() {
            buf[i * 8..(i + 1) * 8].copy_from_slice(&w.to_le_bytes());
        }
        scalar_reduce_512(&buf)
    }

    fn test_ed25519_keypair(seed: &[u8; 32]) -> ([u8; 32], [u8; 32], [u8; 32]) {
        let h: [u8; 64] = Sha512::digest(seed).into();
        let mut s = [0u8; 32];
        s.copy_from_slice(&h[..32]);
        s[0] &= 248;
        s[31] &= 127;
        s[31] |= 64;
        let mut prefix = [0u8; 32];
        prefix.copy_from_slice(&h[32..]);
        let pk = ExtPoint::basepoint().scalar_mul(&s).compress();
        (s, prefix, pk)
    }

    fn test_ed25519_sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
        let (s, prefix, pk) = test_ed25519_keypair(seed);
        let mut r_hash = Sha512::new();
        r_hash.update(prefix);
        r_hash.update(msg);
        let r_digest: [u8; 64] = r_hash.finalize().into();
        let r = scalar_reduce_512(&r_digest);
        let r_point = ExtPoint::basepoint().scalar_mul(&r).compress();

        let mut k_hash = Sha512::new();
        k_hash.update(r_point);
        k_hash.update(pk);
        k_hash.update(msg);
        let k_digest: [u8; 64] = k_hash.finalize().into();
        let k = scalar_reduce_512(&k_digest);

        let sig_s = scalar_add_mul_mod_l(&k, &s, &r);
        let mut sig = [0u8; 64];
        sig[..32].copy_from_slice(&r_point);
        sig[32..].copy_from_slice(&sig_s);
        sig
    }

    fn test_mint_v2_lease(seed: &[u8; 32], lease: &LicenseLease) -> String {
        let payload_json = lease.to_json().to_string();
        let payload_b64 = b64url_encode(payload_json.as_bytes());
        let signing_input = format!("{LICENSE_PREFIX}.{payload_b64}");
        let sig = test_ed25519_sign(seed, signing_input.as_bytes());
        format!("{LICENSE_PREFIX}.{payload_b64}.{}", b64url_encode(&sig))
    }

    fn test_seed_a() -> ([u8; 32], [u8; 32]) {
        let seed: [u8; 32] = Sha256::digest(b"aether-test-only-seed-1").into();
        let (_, _, pk) = test_ed25519_keypair(&seed);
        (seed, pk)
    }

    #[test]
    fn rfc8032_test_vectors_1_2_3_verify_and_sign() {
        // RFC 8032 §7.1 Test Vector 1 (empty message)
        let sk1: [u8; 32] = hex_decode("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
            .unwrap()
            .try_into()
            .unwrap();
        let pk1: [u8; 32] = hex_decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
            .unwrap()
            .try_into()
            .unwrap();
        let sig1: [u8; 64] = hex_decode(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        )
        .unwrap()
        .try_into()
        .unwrap();
        assert_eq!(test_ed25519_keypair(&sk1).2, pk1);
        assert_eq!(test_ed25519_sign(&sk1, b""), sig1);
        ed25519_verify(&pk1, b"", &sig1).expect("RFC 8032 vector 1 must verify");

        // RFC 8032 §7.1 Test Vector 2 (1-byte message 0x72)
        let sk2: [u8; 32] = hex_decode("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
            .unwrap()
            .try_into()
            .unwrap();
        let pk2: [u8; 32] = hex_decode("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
            .unwrap()
            .try_into()
            .unwrap();
        let sig2: [u8; 64] = hex_decode(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
             085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        )
        .unwrap()
        .try_into()
        .unwrap();
        assert_eq!(test_ed25519_keypair(&sk2).2, pk2);
        assert_eq!(test_ed25519_sign(&sk2, &[0x72]), sig2);
        ed25519_verify(&pk2, &[0x72], &sig2).expect("RFC 8032 vector 2 must verify");

        // RFC 8032 §7.1 Test Vector 3 (2-byte message 0xaf82)
        let sk3: [u8; 32] = hex_decode("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7")
            .unwrap()
            .try_into()
            .unwrap();
        let pk3: [u8; 32] = hex_decode("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025")
            .unwrap()
            .try_into()
            .unwrap();
        let sig3: [u8; 64] = hex_decode(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
             18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        )
        .unwrap()
        .try_into()
        .unwrap();
        assert_eq!(test_ed25519_keypair(&sk3).2, pk3);
        assert_eq!(test_ed25519_sign(&sk3, &[0xaf, 0x82]), sig3);
        ed25519_verify(&pk3, &[0xaf, 0x82], &sig3).expect("RFC 8032 vector 3 must verify");

        // Tampered message must fail with Ed25519 signature error
        let err = ed25519_verify(&pk3, &[0xaf, 0x83], &sig3).unwrap_err();
        assert!(err.contains("Ed25519") && err.contains("signature"));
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
        let (seed, pk) = test_seed_a();
        let mut mgr = LicenseManager::new_with_config(
            path.clone(),
            pk,
            "0123456789abcdef".to_string(),
            true,
        );
        let now = unix_now();
        let lease = LicenseLease {
            version: 2,
            license_id: "lic_test_01".to_string(),
            customer_id: "cus_indie_01".to_string(),
            email: "dev@studio.example".to_string(),
            tier: LicenseTier::IndiePro,
            machine_id: Some("0123456789abcdef".to_string()),
            issued_at_unix: now.saturating_sub(60),
            expires_at_unix: now + 30 * SECONDS_PER_DAY,
            offline_grace_days: 14,
            seats: 1,
            features: vec!["watermark_free_shipping".to_string()],
        };
        let token = test_mint_v2_lease(&seed, &lease);
        assert!(token.starts_with("aeth_lic_v2."));

        let verified = mgr
            .verify_lease_token(&token, now)
            .expect("valid v2 lease must verify");
        assert_eq!(verified, lease);

        let status = mgr.activate(&token).expect("activate should succeed");
        assert_eq!(status["active"], true);
        assert_eq!(status["tier"], "indie_pro");
        assert_eq!(status["license_id"], "lic_test_01");
        assert_eq!(status["enforced"], true);
        assert_eq!(status["dev_mode"], false);
        assert!(status["features"].is_object());
        assert!(status["days_remaining"].as_u64().unwrap_or(0) >= 29);

        // Reload from disk with a fresh manager to verify persistence.
        let reloaded = LicenseManager::new_with_config(
            path.clone(),
            pk,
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
    fn rejects_v1_and_tampered_payload_or_signature() {
        let path = temp_license_path("tamper");
        let (seed, pk) = test_seed_a();
        let mgr = LicenseManager::new_with_config(
            path,
            pk,
            "aaaaaaaaaaaaaaaa".to_string(),
            true,
        );
        let now = 1_750_000_000;
        let lease = LicenseLease {
            version: 2,
            license_id: "lic_tamper_01".to_string(),
            customer_id: "cus_tamper".to_string(),
            email: "a@b.com".to_string(),
            tier: LicenseTier::IndiePro,
            machine_id: None,
            issued_at_unix: now - 10,
            expires_at_unix: now + 86_400,
            offline_grace_days: 14,
            seats: 1,
            features: vec!["watermark_free_shipping".to_string()],
        };
        let token = test_mint_v2_lease(&seed, &lease);
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);

        // Reject aeth_lic_v1 prefix explicitly.
        let v1_err = mgr
            .verify_lease_token(&format!("aeth_lic_v1.{}.{}", parts[1], "0".repeat(64)), now)
            .unwrap_err();
        assert_eq!(
            v1_err,
            "unsupported license prefix 'aeth_lic_v1', expected 'aeth_lic_v2'"
        );

        // Tamper payload: escalate tier to enterprise without re-signing.
        let mut fake = lease.clone();
        fake.tier = LicenseTier::Enterprise;
        let fake_b64 = b64url_encode(fake.to_json().to_string().as_bytes());
        let tampered_payload = format!("{}.{}.{}", parts[0], fake_b64, parts[2]);
        let err_payload = mgr.verify_lease_token(&tampered_payload, now).unwrap_err();
        assert!(err_payload.contains("Ed25519") && err_payload.contains("signature"));

        // Tamper signature bytes.
        let mut sig_bytes = b64url_decode(parts[2]).unwrap();
        sig_bytes[0] ^= 0xff;
        let tampered_sig = format!("{}.{}.{}", parts[0], parts[1], b64url_encode(&sig_bytes));
        let err_sig = mgr.verify_lease_token(&tampered_sig, now).unwrap_err();
        assert!(err_sig.contains("Ed25519") && err_sig.contains("signature"));
    }

    #[test]
    fn enforces_expiry_offline_grace_machine_binding_and_revocation() {
        let path = temp_license_path("revocation");
        let (seed, pk) = test_seed_a();
        let mut mgr = LicenseManager::new_with_config(
            path.clone(),
            pk,
            "bbbbbbbbbbbbbbbb".to_string(),
            true,
        );
        let issued = 1_750_000_000;
        let expires = issued + 30 * SECONDS_PER_DAY;
        let lease = LicenseLease {
            version: 2,
            license_id: "lic_rev_01".to_string(),
            customer_id: "cus_exp".to_string(),
            email: "exp@example.com".to_string(),
            tier: LicenseTier::Studio,
            machine_id: None,
            issued_at_unix: issued,
            expires_at_unix: expires,
            offline_grace_days: 14,
            seats: 5,
            features: vec!["encrypted_apak".to_string()],
        };
        let token = test_mint_v2_lease(&seed, &lease);

        assert!(mgr.verify_lease_token(&token, expires - 1).is_ok());
        assert!(mgr
            .verify_lease_token(&token, expires + 10 * SECONDS_PER_DAY)
            .is_ok());
        let past_grace = expires + 14 * SECONDS_PER_DAY + 1;
        let err = mgr
            .verify_lease_token(&token, past_grace)
            .expect_err("must reject past offline grace");
        assert!(err.contains("expired"));

        // Revocation survives deactivate and rejects token.
        mgr.revoke_license_id("lic_rev_01").unwrap();
        assert!(mgr.is_revoked("lic_rev_01"));
        assert_eq!(mgr.revoked_license_ids(), vec!["lic_rev_01".to_string()]);
        let rev_err = mgr.verify_lease_token(&token, issued + 10).unwrap_err();
        assert!(rev_err.contains("revoked"));
        mgr.deactivate().unwrap();
        let reloaded = LicenseManager::new_with_config(
            path,
            pk,
            "bbbbbbbbbbbbbbbb".to_string(),
            true,
        );
        assert!(reloaded.is_revoked("lic_rev_01"));
    }

    #[test]
    fn update_manifest_and_sha256_verification() {
        let (seed, pk) = test_seed_a();
        let payload = b"aether-binary-payload";
        let digest = sha256_hex(payload);
        verify_sha256_hex(payload, &digest).expect("sha256 must verify");
        assert!(verify_sha256_hex(b"tampered", &digest).is_err());

        let mut manifest = UpdateManifest {
            product: "Aether Studio".to_string(),
            version: "0.2.0".to_string(),
            channel: "stable".to_string(),
            platform: "windows-x64".to_string(),
            published_at_utc: "2026-12-03T00:00:00Z".to_string(),
            download_url: "https://aetherengine.dev/dl/studio.zip".to_string(),
            sha256: digest.clone(),
            bytes: payload.len() as u64,
            release_notes: "Release 0.2.0".to_string(),
            artifacts: vec![UpdateArtifact {
                name: "aether-studio.exe".to_string(),
                sha256: digest,
                bytes: payload.len() as u64,
                url: "https://aetherengine.dev/dl/aether-studio.exe".to_string(),
            }],
            signature_alg: "ed25519".to_string(),
            public_key_hex: hex_encode(&pk),
            signature: String::new(),
        };
        let sig = test_ed25519_sign(&seed, manifest.canonical_signing_message().as_bytes());
        manifest.signature = b64url_encode(&sig);

        let json_str = serde_json::to_string(&manifest).unwrap();
        let verified = verify_update_manifest_json(&json_str, &pk)
            .expect("valid signed UpdateManifest must verify");
        assert_eq!(verified.version, "0.2.0");

        let tampered_json = json_str.replace("0.2.0", "0.2.1");
        assert!(verify_update_manifest_json(&tampered_json, &pk).is_err());
    }

    #[test]
    fn tier_feature_gates_match_pricing_matrix() {
        assert_eq!(LicenseTier::Starter.monthly_price_usd(), Some(0));
        assert!(LicenseTier::Starter.has_feature("full_studio"));
        assert!(LicenseTier::Starter.has_feature("byok_ai_agents"));
        assert!(LicenseTier::Starter.has_feature("splash_watermark_on_export"));
        assert!(!LicenseTier::Starter.has_feature("watermark_free_shipping"));
        assert!(!LicenseTier::Starter.has_feature("path_tracer_4k_ultra"));
        assert!(!LicenseTier::Starter.has_feature("encrypted_apak"));

        assert_eq!(LicenseTier::IndiePro.monthly_price_usd(), Some(29));
        assert!(!LicenseTier::IndiePro.has_feature("splash_watermark_on_export"));
        assert!(LicenseTier::IndiePro.has_feature("watermark_free_shipping"));
        assert!(LicenseTier::IndiePro.has_feature("path_tracer_4k_ultra"));
        assert!(LicenseTier::IndiePro.has_feature("batch_project_migration"));
        assert!(LicenseTier::IndiePro.has_feature("offline_signed_lease"));
        assert!(!LicenseTier::IndiePro.has_feature("console_c_abi_targets"));
        assert!(!LicenseTier::IndiePro.has_feature("encrypted_apak"));

        assert_eq!(LicenseTier::Studio.monthly_price_usd(), Some(99));
        assert!(LicenseTier::Studio.has_feature("console_c_abi_targets"));
        assert!(LicenseTier::Studio.has_feature("encrypted_apak"));
        assert!(LicenseTier::Studio.has_feature("multi_seat_workspace"));
        assert!(!LicenseTier::Studio.has_feature("sso"));

        assert_eq!(LicenseTier::Enterprise.monthly_price_usd(), None);
        assert!(LicenseTier::Enterprise.has_feature("sso"));
        assert!(LicenseTier::Enterprise.has_feature("dedicated_sla"));
        assert!(LicenseTier::Enterprise.has_feature("custom_binary_builds"));
    }
}
