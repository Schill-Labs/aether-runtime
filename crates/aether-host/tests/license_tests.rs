use aether_host::license::{
    b64url_encode, compute_machine_id, embedded_verifying_key, sha256_hex, unix_now,
    verify_sha256_hex, verify_update_manifest_json, LicenseManager, LicenseTier,
};
use aether_host::{AppConfig, HostCore};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aether_m61_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir);
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn saas_entitlements_mjs_url() -> String {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let saas_path = manifest_dir
        .join("..")
        .join("..")
        .join("saas")
        .join("entitlements.mjs");
    let canonical = fs::canonicalize(&saas_path).unwrap_or(saas_path);
    let mut s = canonical.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    }
    format!("file:///{}", s.trim_start_matches('/'))
}

fn node_mint_token_and_manifest(tier: &str, machine_id: Option<&str>, ttl_days: u32) -> (String, String) {
    let module_url = saas_entitlements_mjs_url();
    let machine_json = match machine_id {
        Some(m) => serde_json::to_string(m).unwrap(),
        None => "null".to_string(),
    };
    let script = format!(
        r#"
import {{ mintLicenseLease, signUpdateManifest }} from '{module_url}';
import {{ createHash }} from 'node:crypto';
const minted = mintLicenseLease({{
  customerId: 'cus_cross_01',
  email: 'cross@aether.local',
  tier: {tier_json},
  machineId: {machine_json},
  ttlDays: {ttl_days},
}});
const payloadSha = createHash('sha256').update('aether-studio-binary').digest('hex');
const manifest = signUpdateManifest({{
  product: 'Aether Studio',
  version: '0.3.0',
  channel: 'stable',
  platform: 'windows-x64',
  published_at_utc: '2026-12-03T12:00:00Z',
  download_url: 'https://aetherengine.dev/downloads/aether-studio-0.3.0-windows-x64.zip',
  sha256: payloadSha,
  bytes: 123456,
  release_notes: 'Cross-language Ed25519 manifest',
  artifacts: [{{
    name: 'aether-studio.exe',
    sha256: payloadSha,
    bytes: 123456,
    url: 'https://aetherengine.dev/downloads/aether-studio.exe',
  }}],
}});
console.log(JSON.stringify({{ token: minted.token, manifest }}));
"#,
        tier_json = serde_json::to_string(tier).unwrap(),
    );

    let output = Command::new("node")
        .arg("--input-type=module")
        .arg("-e")
        .arg(script)
        .env_remove("AETHER_LICENSE_PRIVATE_KEY")
        .env("AETHER_SAAS_DEV_MODE", "1")
        .output()
        .expect("node must be available for cross-language Ed25519 check");
    assert!(
        output.status.success(),
        "node script failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let parsed: Value = serde_json::from_str(stdout.trim()).expect("valid JSON from node");
    let token = parsed["token"].as_str().unwrap().to_string();
    let manifest = serde_json::to_string(&parsed["manifest"]).unwrap();
    (token, manifest)
}

fn open_enforced_host(tmp: &TempDirGuard) -> HostCore {
    let cfg = AppConfig {
        width: 64,
        height: 64,
        backend: wgpu::Backends::all(),
        ray_traced_shadows: false,
        taa: true,
    };
    let mut host = HostCore::open_offline_with_paths(
        cfg,
        tmp.path().join("vault.json"),
        tmp.path().join("cache"),
    )
    .expect("open offline HostCore");
    *host.license_mut() =
        LicenseManager::new_with_path(tmp.path().join("license.json")).with_enforced(true);
    host
}

#[test]
fn cross_language_node_token_and_update_manifest_verify_in_rust() {
    let tmp = TempDirGuard::new("cross_lang");
    let machine = compute_machine_id();
    let (studio_token, manifest_json) =
        node_mint_token_and_manifest("studio", Some(&machine), 30);
    assert!(studio_token.starts_with("aeth_lic_v2."));

    let mut mgr =
        LicenseManager::new_with_path(tmp.path().join("license.json")).with_enforced(true);
    let status = mgr
        .activate(&studio_token)
        .expect("Node-minted aeth_lic_v2 Studio token must activate in Rust");
    assert_eq!(status["active"], true);
    assert_eq!(status["tier"], "studio");
    assert_eq!(status["royalty_percent"], 0);
    assert!(status["features"].is_object());
    assert_eq!(status["features"]["encrypted_apak"], true);
    assert_eq!(status["features"]["console_c_abi_targets"], true);
    assert!(mgr.can_use_feature("encrypted_apak"));
    assert!(mgr.can_use_feature("console_c_abi_targets"));

    // Verify signed UpdateManifest produced by Node saas/entitlements.mjs
    let manifest = verify_update_manifest_json(&manifest_json, &embedded_verifying_key())
        .expect("Node-signed UpdateManifest must verify in Rust");
    assert_eq!(manifest.version, "0.3.0");
    assert_eq!(manifest.signature_alg, "ed25519");
    let expected_sha = sha256_hex(b"aether-studio-binary");
    verify_sha256_hex(b"aether-studio-binary", &manifest.sha256).expect("sha256 matches");
    assert_eq!(manifest.sha256, expected_sha);

    // Tampered manifest must fail Ed25519 check
    let tampered_manifest = manifest_json.replace("0.3.0", "0.3.1");
    let err = verify_update_manifest_json(&tampered_manifest, &embedded_verifying_key())
        .expect_err("tampered manifest must fail");
    assert!(err.contains("Ed25519") && err.contains("signature"));
}

#[test]
fn rejects_v1_tampered_wrong_key_machine_mismatch_and_revocation() {
    let tmp = TempDirGuard::new("rejects");
    let machine = compute_machine_id();
    let (indie_token, _) = node_mint_token_and_manifest("indie_pro", Some(&machine), 30);

    let mut mgr =
        LicenseManager::new_with_path(tmp.path().join("license.json")).with_enforced(true);

    // 1. Reject v1
    let parts: Vec<&str> = indie_token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let v1_tok = format!("aeth_lic_v1.{}.{}", parts[1], "a".repeat(64));
    let v1_err = mgr.verify_lease_token(&v1_tok, unix_now()).unwrap_err();
    assert_eq!(
        v1_err,
        "unsupported license prefix 'aeth_lic_v1', expected 'aeth_lic_v2'"
    );

    // 2. Reject tampered payload
    let fake_payload = b64url_encode(b"{\"version\":2,\"license_id\":\"lic_x\",\"customer_id\":\"c\",\"tier\":\"enterprise\",\"issued_at_unix\":1,\"expires_at_unix\":9999999999}");
    let tamper_tok = format!("aeth_lic_v2.{fake_payload}.{}", parts[2]);
    let tamper_err = mgr.verify_lease_token(&tamper_tok, unix_now()).unwrap_err();
    assert!(tamper_err.contains("Ed25519") && tamper_err.contains("signature"));

    // 3. Reject wrong verifying key
    let wrong_pk_mgr = mgr.clone().with_verifying_key([0x11u8; 32]);
    let wrong_err = wrong_pk_mgr
        .verify_lease_token(&indie_token, unix_now())
        .unwrap_err();
    assert!(wrong_err.contains("Ed25519"));

    // 4. Reject machine mismatch
    let (wrong_machine_tok, _) =
        node_mint_token_and_manifest("studio", Some("ffffffffffffffff"), 30);
    let mach_err = mgr
        .verify_lease_token(&wrong_machine_tok, unix_now())
        .unwrap_err();
    assert!(mach_err.contains("machine_id mismatch"));

    // 5. Activate valid token, then verify expiry + offline grace + revocation
    let st = mgr.activate(&indie_token).unwrap();
    let lease_id = st["license_id"].as_str().unwrap().to_string();
    let expires_at = st["expires_at_unix"].as_u64().unwrap();
    assert_eq!(mgr.effective_tier_at(expires_at + 5 * 86_400), LicenseTier::IndiePro);
    assert_eq!(mgr.effective_tier_at(expires_at + 15 * 86_400), LicenseTier::Starter);

    mgr.revoke_license_id(&lease_id).unwrap();
    assert!(mgr.is_revoked(&lease_id));
    assert_eq!(mgr.effective_tier(), LicenseTier::Starter);
    let rev_err = mgr.verify_lease_token(&indie_token, unix_now()).unwrap_err();
    assert!(rev_err.contains("revoked"));
}

#[test]
fn enforced_host_gates_cook_platform_ultra_render_and_port_project() {
    let tmp = TempDirGuard::new("host_gates");
    let mut host = open_enforced_host(&tmp);
    assert_eq!(host.license().effective_tier(), LicenseTier::Starter);

    // 1. Starter: unencrypted PC cook succeeds and marks splash_watermark = true
    let starter_out = tmp.path().join("cook_starter");
    let starter_cook = host
        .call_tool(
            "native_cook_and_package",
            json!({
                "output_dir": starter_out.to_string_lossy(),
                "target": "pc_dx12_ultra",
                "texture_dim": 16
            }),
        )
        .expect("Starter unencrypted PC cook should succeed");
    assert_eq!(starter_cook["splash_watermark"], true);
    let disk_manifest: Value = serde_json::from_str(
        &fs::read_to_string(starter_out.join("aether_manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(disk_manifest["splash_watermark"], true);

    // 2. Starter: encrypted .apak rejected (with encrypt: true and with explicit key)
    let enc_err = host
        .call_tool(
            "native_cook_and_package",
            json!({
                "output_dir": tmp.path().join("cook_enc_denied").to_string_lossy(),
                "encrypt": true,
                "key_hex": "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
                "texture_dim": 16
            }),
        )
        .unwrap_err();
    assert!(
        enc_err.contains("license")
            && enc_err.contains("tier")
            && enc_err.contains("encrypted_apak")
            && (enc_err.contains("studio") || enc_err.contains("Studio"))
    );

    // 3. Starter: console platform targets rejected in set_platform_target and cook_and_package
    let plat_err = host
        .call_tool("native_set_platform_target", json!({ "target": "ps5" }))
        .unwrap_err();
    assert!(plat_err.contains("console_c_abi_targets"));
    let cook_console_err = host
        .call_tool(
            "native_cook_and_package",
            json!({
                "output_dir": tmp.path().join("cook_ps5_denied").to_string_lossy(),
                "target": "xbox_series_x",
                "texture_dim": 16
            }),
        )
        .unwrap_err();
    assert!(cook_console_err.contains("console_c_abi_targets"));

    // 4. Starter: 4K Path Tracer / Ultra Cinema Post rejected
    let ultra_err = host
        .call_tool(
            "native_ultra_render_config",
            json!({ "path_tracer": true }),
        )
        .unwrap_err();
    assert!(ultra_err.contains("path_tracer_4k_ultra"));

    // 5. Starter: port_dir rejected, but companion_script and port_bundle allowed
    let port_dir_err = host
        .call_tool(
            "native_port_project",
            json!({ "action": "port_dir", "path": tmp.path().to_string_lossy() }),
        )
        .unwrap_err();
    assert!(port_dir_err.contains("batch_project_migration"));

    let companion = host
        .call_tool(
            "native_port_project",
            json!({ "action": "companion_script", "engine": "unity" }),
        )
        .expect("companion_script allowed on Starter");
    assert_eq!(companion["ok"], true);

    let port_bundle = host
        .call_tool(
            "native_port_project",
            json!({
                "action": "port_bundle",
                "engine": "unity",
                "apply_to_scene": false,
                "files": {
                    "Scenes/Sample.unity": "%YAML 1.1\n--- !u!1 &1000\nGameObject:\n  m_Name: StarterCube\n--- !u!4 &1001\nTransform:\n  m_GameObject: {fileID: 1000}\n  m_LocalPosition: {x: 0, y: 1, z: 0}\n  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n  m_LocalScale: {x: 1, y: 1, z: 1}\n"
                }
            }),
        )
        .expect("single-scene port_bundle allowed on Starter");
    assert_eq!(port_bundle["ok"], true);

    // 6. Activate Indie Pro -> watermark-free + path tracer + port_dir unlocked; encrypted_apak & ps5 still gated
    let (indie_tok, _) = node_mint_token_and_manifest("indie_pro", None, 30);
    host.license_mut().activate(&indie_tok).unwrap();

    let indie_out = tmp.path().join("cook_indie");
    let indie_cook = host
        .call_tool(
            "native_cook_and_package",
            json!({
                "output_dir": indie_out.to_string_lossy(),
                "target": "pc_dx12_ultra",
                "texture_dim": 16
            }),
        )
        .expect("Indie Pro cook succeeds");
    assert_eq!(indie_cook["splash_watermark"], false);

    let ultra_ok = host
        .call_tool(
            "native_ultra_render_config",
            json!({ "path_tracer": true, "cinema_post": true }),
        )
        .expect("Indie Pro unlocks 4K Path Tracer");
    assert_eq!(ultra_ok["path_tracer"], true);

    let port_src = tmp.path().join("unity_proj");
    fs::create_dir_all(port_src.join("Scenes")).unwrap();
    fs::write(
        port_src.join("Scenes/Level.unity"),
        "%YAML 1.1\n--- !u!1 &2000\nGameObject:\n  m_Name: Hero\n--- !u!4 &2001\nTransform:\n  m_GameObject: {fileID: 2000}\n  m_LocalPosition: {x: 0, y: 0, z: 0}\n  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n  m_LocalScale: {x: 1, y: 1, z: 1}\n",
    )
    .unwrap();
    let port_dir_ok = host
        .call_tool(
            "native_port_project",
            json!({
                "action": "port_dir",
                "engine": "unity",
                "path": port_src.to_string_lossy(),
                "apply_to_scene": false
            }),
        )
        .expect("Indie Pro unlocks batch port_dir");
    assert_eq!(port_dir_ok["ok"], true);

    assert!(host
        .call_tool("native_set_platform_target", json!({ "target": "ps5" }))
        .is_err());

    // 7. Activate Studio -> console targets + encrypted .apak unlocked
    let (studio_tok, _) = node_mint_token_and_manifest("studio", None, 30);
    host.license_mut().activate(&studio_tok).unwrap();

    let ps5_ok = host
        .call_tool("native_set_platform_target", json!({ "target": "ps5" }))
        .expect("Studio unlocks console C-ABI targets");
    assert!(ps5_ok["target"].as_str().unwrap().contains("PlayStation"));

    let studio_out = tmp.path().join("cook_studio_enc");
    let studio_cook = host
        .call_tool(
            "native_cook_and_package",
            json!({
                "output_dir": studio_out.to_string_lossy(),
                "target": "ps5",
                "encrypt": true,
                "key_hex": "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
                "texture_dim": 16
            }),
        )
        .expect("Studio unlocks encrypted .apak + console target");
    assert_eq!(studio_cook["encrypted"], true);
    assert_eq!(studio_cook["splash_watermark"], false);
}
