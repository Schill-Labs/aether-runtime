"""Tier 2 boundary, edge, and negative E2E tests for Features F20–F23 (Migration, Shippable Runtime, Multiplayer/VR, SaaS Licensing & IP Protection)."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import math
import os
import shutil
import socket
import struct
import subprocess
import time
import urllib.parse
from pathlib import Path
from typing import Any

from fixtures.generators import (
    create_aetherport_bundle,
    create_unity_project_fixture,
    write_minimal_glb,
)
from lib.clients import (
    HostProcess,
    HostRpcError,
    PlayerProcess,
    SaasProcess,
)
from lib.inspectors import (
    audit_release_dir_no_leaks,
    inspect_pe_imports,
    is_encrypted_apak,
    parse_apak_v1,
    parse_license_token,
    scan_binary_for_secret,
    verify_apak_v1_checksums,
    verify_v1_hmac,
)
from lib.registry import E2EContext, e2e_test

_DEV_V1_SECRET = "aether-dev-signing-secret-change-in-prod"


def _all_numbers_finite(obj: Any) -> bool:
    if isinstance(obj, bool):
        return True
    if isinstance(obj, (int, float)):
        return math.isfinite(float(obj))
    if isinstance(obj, dict):
        return all(_all_numbers_finite(v) for v in obj.values())
    if isinstance(obj, (list, tuple)):
        return all(_all_numbers_finite(v) for v in obj)
    return True


def _assert_real_rpc_error(exc: HostRpcError, *expected_tokens: str) -> str:
    low = exc.message.lower()
    assert low.strip() != "", exc.message
    assert "not implemented" not in low, f"Unexpected unimplemented tool error: {exc.message}"
    assert "unknown tool" not in low, f"Unexpected unknown tool error: {exc.message}"
    if expected_tokens:
        assert any(tok in low for tok in expected_tokens), (
            f"Expected one of {expected_tokens!r} in error, got: {exc.message!r}"
        )
    return low


def _b64url_no_pad(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode("ascii").rstrip("=")


def _mint_v1_token(payload: dict[str, Any], secret: str = _DEV_V1_SECRET) -> str:
    payload_b64 = _b64url_no_pad(json.dumps(payload, separators=(",", ":")).encode("utf-8"))
    sig_hex = hmac.new(secret.encode("utf-8"), payload_b64.encode("ascii"), hashlib.sha256).hexdigest()
    return f"aeth_lic_v1.{payload_b64}.{sig_hex}"


# =============================================================================
# F20: Unity/Unreal .aetherport Exporters, AI Transpiler & Parity (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F20-01",
    tier=2,
    features=["F20"],
    title="Project porter rejects empty uploaded bundle and safely skips path traversal / absolute paths without reading outside",
    requires=("has_host",),
    milestone="M5",
)
def test_t2_f20_01_port_bundle_empty_and_path_traversal(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        # Place a sentinel outside iso.work that traversal attempts try to reference
        sentinel_secret = iso.root / "secret.txt"
        sentinel_secret.write_text("TOP_SECRET_SENTINEL_DO_NOT_READ", encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Empty files map -> HostRpcError via both tool and /api/port/upload
            try:
                host.client.call("native_port_project", {"action": "port_bundle", "files": {}})
                raise AssertionError("Expected HostRpcError for empty port_bundle")
            except HostRpcError as exc:
                assert "empty" in exc.message.lower(), exc.message

            try:
                host.client.port_upload({})
                raise AssertionError("Expected HostRpcError for empty /api/port/upload")
            except HostRpcError as exc:
                assert "empty" in exc.message.lower(), exc.message

            # Traversal & absolute paths paired with a valid Unity scene file
            valid_unity = (
                "%YAML 1.1\n--- !u!1 &10\nGameObject:\n  m_Name: SafeCrate\n"
                "--- !u!4 &11\nTransform:\n  m_GameObject: {fileID: 10}\n"
                "  m_LocalPosition: {x: 0, y: 1, z: 0}\n"
            )
            bundle_files = {
                "../secret.txt": "ignored",
                "..\\win_secret.txt": "ignored",
                "/abs/unix/secret.txt": "ignored",
                "C:\\abs\\win\\secret.txt": "ignored",
                "": "ignored",
                "Assets/Scenes/Main.unity": valid_unity,
            }
            res = host.client.port_upload(bundle_files, engine="unity", apply_to_scene=False)
            warnings_joined = "\n".join(res.get("warnings", []))
            assert "skipped unsafe or empty bundle path" in warnings_joined.lower(), res
            assert "TOP_SECRET_SENTINEL" not in json.dumps(res), res
            assert len(res.get("entities", [])) >= 1, res

            # Only unsafe keys -> ready_to_run must be False
            unsafe_only = host.client.call(
                "native_port_project",
                {
                    "action": "port_bundle",
                    "files": {"../escape.unity": valid_unity, "/etc/passwd": "x"},
                    "apply_to_scene": False,
                },
            )
            assert unsafe_only.get("ready_to_run") is False, unsafe_only
            assert any("skipped unsafe" in w.lower() for w in unsafe_only.get("warnings", [])), unsafe_only


@e2e_test(
    id="T2-F20-02",
    tier=2,
    features=["F20"],
    title="Asset import, pack import, and legacy single-file porter refuse proprietary/DRM binary packages (.uasset/.umap/.unitypackage/.pak/.dll/.exe)",
    requires=("has_host",),
    milestone="M5",
)
def test_t2_f20_02_drm_binary_refusal(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        drm_dir = iso.work / "drm_pack"
        drm_dir.mkdir(parents=True)
        drm_files = []
        for ext in (".uasset", ".umap", ".unitypackage", ".pak", ".dll", ".exe"):
            f = drm_dir / f"protected{ext}"
            f.write_bytes(b"DRM_BINARY_FIXTURE")
            drm_files.append(f)

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            for f in drm_files:
                try:
                    host.client.call("native_import_asset", {"path": str(f)})
                    raise AssertionError(f"Expected HostRpcError refusing {f.name}")
                except HostRpcError as exc:
                    assert "refused" in exc.message.lower(), (f.name, exc.message)

            # Pack directory containing .uasset must abort with refusal
            try:
                host.client.call("native_import_pack", {"path": str(drm_dir)})
                raise AssertionError("Expected HostRpcError refusing pack dir with DRM binary")
            except HostRpcError as exc:
                assert "refused" in exc.message.lower(), exc.message

            # Legacy native_port_game must refuse .uasset and .unitypackage
            for f in (drm_dir / "protected.uasset", drm_dir / "protected.unitypackage"):
                try:
                    host.client.call("native_port_game", {"path": str(f)})
                    raise AssertionError(f"Expected HostRpcError refusing {f.name} in native_port_game")
                except HostRpcError as exc:
                    assert "refused" in exc.message.lower(), exc.message


@e2e_test(
    id="T2-F20-03",
    tier=2,
    features=["F20"],
    title="Project porter port_dir warns and skips proprietary binary packages in mixed Unity folder without aborting valid scene migration",
    requires=("has_host",),
    milestone="M5",
)
def test_t2_f20_03_port_dir_mixed_binary_warns_without_aborting(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        unity_dir = create_unity_project_fixture(iso.work / "unity_mixed")
        packs_dir = unity_dir / "Assets" / "Packs"
        packs_dir.mkdir(parents=True, exist_ok=True)
        (packs_dir / "StorePack.unitypackage").write_bytes(b"FAKE_UNITYPACKAGE")
        (packs_dir / "ExtraProp.uasset").write_bytes(b"FAKE_UASSET")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unity_dir), "engine": "unity", "apply_to_scene": True},
            )
            assert res.get("ready_to_run") is True, res
            assert len(res.get("entities", [])) >= 1, res
            assert len(res.get("binary_packages_detected", [])) >= 2, res
            assert any(
                "skipped" in w.lower() or "companion" in w.lower() or "aetherexportunity" in w.lower()
                for w in res.get("warnings", [])
            ), res


@e2e_test(
    id="T2-F20-04",
    tier=2,
    features=["F20"],
    title="Project porter and legacy porter reject missing dir, missing path, unknown engine hint, unknown action, and unrecognizable inline source",
    requires=("has_host",),
    milestone="M5",
)
def test_t2_f20_04_porter_negative_inputs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        unity_dir = create_unity_project_fixture(iso.work / "unity_hint_check")
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            try:
                host.client.call(
                    "native_port_project",
                    {"action": "port_dir", "path": str(iso.work / "nonexistent_proj")},
                )
                raise AssertionError("Expected HostRpcError for missing project dir")
            except HostRpcError as exc:
                assert "does not exist" in exc.message.lower(), exc.message

            try:
                host.client.call("native_port_project", {"action": "port_dir"})
                raise AssertionError("Expected HostRpcError for port_dir missing path")
            except HostRpcError as exc:
                assert "requires 'path'" in exc.message.lower(), exc.message

            try:
                host.client.call(
                    "native_port_project",
                    {"action": "port_dir", "path": str(unity_dir), "engine": "cryengine_99"},
                )
                raise AssertionError("Expected HostRpcError for unknown engine hint")
            except HostRpcError as exc:
                assert "unsupported project engine hint" in exc.message.lower(), exc.message

            try:
                host.client.call("native_port_project", {"action": "bogus_port_action"})
                raise AssertionError("Expected HostRpcError for unknown native_port_project action")
            except HostRpcError as exc:
                assert "unknown native_port_project action" in exc.message.lower(), exc.message

            try:
                host.client.call("native_port_game", {})
                raise AssertionError("Expected HostRpcError for native_port_game missing path/source")
            except HostRpcError as exc:
                assert "requires either 'path' or 'source'" in exc.message.lower(), exc.message

            try:
                host.client.call("native_port_game", {"source": "completely unrecognizable random text"})
                raise AssertionError("Expected HostRpcError for unrecognizable inline source")
            except HostRpcError as exc:
                assert "could not detect source engine format" in exc.message.lower(), exc.message


@e2e_test(
    id="T2-F20-05",
    tier=2,
    features=["F20"],
    title="Aetherport bundle rejects corrupt zip / missing or invalid manifest.json and falls back cleanly on transpiler syntax error",
    requires=("has_aetherport",),
    milestone="M5",
)
def test_t2_f20_05_aetherport_corrupt_bundle_and_transpiler_fallback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        corrupt_zip = iso.work / "corrupt.aetherport"
        corrupt_zip.write_bytes(b"PK_CORRUPT_NOT_A_ZIP")

        missing_manifest_dir = create_aetherport_bundle(iso.work / "missing_manifest.aetherport", engine="unity")
        (missing_manifest_dir / "manifest.json").unlink()

        bad_manifest_dir = create_aetherport_bundle(iso.work / "bad_manifest.aetherport", engine="unity")
        (bad_manifest_dir / "manifest.json").write_text("{broken json", encoding="utf-8")

        bad_script_dir = create_aetherport_bundle(iso.work / "bad_script.aetherport", engine="unity")
        (bad_script_dir / "scripts" / "Broken.cs").write_text(
            "public class Broken { void Update( { @@@ syntax error ;;; }",
            encoding="utf-8",
        )

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            for bad_bundle in (corrupt_zip, missing_manifest_dir, bad_manifest_dir):
                try:
                    host.client.call(
                        "native_port_project",
                        {"action": "port_aetherport", "path": str(bad_bundle)},
                    )
                    raise AssertionError(f"Expected HostRpcError for invalid .aetherport bundle {bad_bundle.name}")
                except HostRpcError as exc:
                    _assert_real_rpc_error(
                        exc,
                        "zip",
                        "corrupt",
                        "manifest",
                        "json",
                        "missing",
                        "invalid",
                        "aetherport",
                    )

            res = host.client.call(
                "native_port_project",
                {"action": "port_aetherport", "path": str(bad_script_dir), "apply_to_scene": False},
            )
            assert isinstance(res, dict), res
            assert _all_numbers_finite(res), res
            entities = res.get("entities", [])
            counts = res.get("counts", {}) if isinstance(res.get("counts"), dict) else {}
            assert len(entities) >= 1 or int(counts.get("entities", 0)) >= 1, res
            warnings = res.get("warnings", [])
            warnings_text = (
                "\n".join(str(w) for w in warnings).lower()
                if isinstance(warnings, list)
                else str(warnings).lower()
            )
            diag_text = json.dumps(
                res.get("diagnostics", res.get("transpiler_diagnostics", "")),
                default=str,
            ).lower()
            assert (
                res.get("ready_to_run") is True
                or "fallback" in diag_text
                or "syntax" in diag_text
                or "broken.cs" in warnings_text
                or (isinstance(warnings, list) and len(warnings) >= 1)
            ), res


# =============================================================================
# F21: Shippable Runtime (aether-player.exe) & Encrypted .apak (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F21-01",
    tier=2,
    features=["F21"],
    title="APAK reader rejects truncated <16B buffer, invalid magic, unsupported version, out-of-bounds table_offset, and truncated TOC",
    requires=("has_host",),
    milestone="M2,M4",
)
def test_t2_f21_01_apak_corrupt_header_and_toc_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_dir = iso.cook_out / "apak_bounds"
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 16},
            )
            assert cook_res.get("ok") is True, cook_res
            apak_path = cook_dir / "game.apak"
            valid_bytes = apak_path.read_bytes()
            bundle = parse_apak_v1(apak_path)
            assert bundle.header.entry_count >= 5

        # 1) Truncated < 16 bytes
        trunc_10 = iso.work / "trunc10.apak"
        trunc_10.write_bytes(valid_bytes[:10])
        for fn in (parse_apak_v1, is_encrypted_apak):
            try:
                fn(trunc_10)
                raise AssertionError(f"Expected ValueError on <16B buffer in {fn.__name__}")
            except ValueError:
                pass

        # 2) Bad magic
        bad_magic = iso.work / "bad_magic.apak"
        bm = bytearray(valid_bytes)
        bm[:4] = b"NOPE"
        bad_magic.write_bytes(bytes(bm))
        for fn in (parse_apak_v1, is_encrypted_apak):
            try:
                fn(bad_magic)
                raise AssertionError(f"Expected ValueError on bad magic in {fn.__name__}")
            except ValueError:
                pass

        # 3) Unsupported version (99)
        bad_ver = iso.work / "bad_ver.apak"
        bv = bytearray(valid_bytes)
        struct.pack_into("<I", bv, 4, 99)
        bad_ver.write_bytes(bytes(bv))
        assert is_encrypted_apak(bad_ver) is True
        try:
            parse_apak_v1(bad_ver)
            raise AssertionError("Expected ValueError on version=99 in parse_apak_v1")
        except ValueError:
            pass

        # 4) table_offset > file_len and table_offset < 16
        for bad_off in (len(valid_bytes) + 100, 8):
            bad_tbl = iso.work / f"bad_tbl_{bad_off}.apak"
            bt = bytearray(valid_bytes)
            struct.pack_into("<I", bt, 12, bad_off)
            bad_tbl.write_bytes(bytes(bt))
            try:
                parse_apak_v1(bad_tbl)
                raise AssertionError(f"Expected ValueError on table_offset={bad_off}")
            except ValueError:
                pass

        # 5) Truncated TOC
        trunc_toc = iso.work / "trunc_toc.apak"
        trunc_toc.write_bytes(valid_bytes[:-4])
        try:
            parse_apak_v1(trunc_toc)
            raise AssertionError("Expected ValueError on truncated TOC")
        except ValueError:
            pass


@e2e_test(
    id="T2-F21-02",
    tier=2,
    features=["F21"],
    title="APAK FNV-1a verification catches 1-byte payload tamper and 1-byte TOC checksum tamper on cooked game.apak",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f21_02_apak_checksum_tamper_detection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_dir = iso.cook_out / "apak_tamper"
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 16},
            )
            assert cook_res.get("ok") is True, cook_res
            apak_path = cook_dir / "game.apak"

        ok_clean, errs_clean = verify_apak_v1_checksums(apak_path)
        assert ok_clean and not errs_clean, errs_clean

        raw = apak_path.read_bytes()
        bundle = parse_apak_v1(apak_path)
        first_entry = bundle.entries[0]

        # Tamper 1 payload byte inside first entry
        tamper_payload = iso.work / "tamper_payload.apak"
        tp = bytearray(raw)
        tp[first_entry.offset] ^= 0x5A
        tamper_payload.write_bytes(bytes(tp))
        ok_p, errs_p = verify_apak_v1_checksums(tamper_payload)
        assert not ok_p and any("checksum mismatch" in e.lower() for e in errs_p), (ok_p, errs_p)

        # Tamper last byte of file (inside final entry's checksum field)
        tamper_toc = iso.work / "tamper_toc.apak"
        tt = bytearray(raw)
        tt[-1] ^= 0x01
        tamper_toc.write_bytes(bytes(tt))
        ok_t, errs_t = verify_apak_v1_checksums(tamper_toc)
        assert not ok_t and any("checksum mismatch" in e.lower() for e in errs_t), (ok_t, errs_t)


@e2e_test(
    id="T2-F21-03",
    tier=2,
    features=["F21"],
    title="Encrypted .apak (ChaCha20-Poly1305) rejects wrong 32-byte key and AEAD auth-tag tamper in aether-player.exe",
    requires=("has_encrypted_apak", "has_player"),
    milestone="M2,M4",
)
def test_t2_f21_03_encrypted_apak_wrong_key_and_aead_tamper(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        good_key = "11" * 32
        wrong_key = "22" * 32
        cook_dir = iso.cook_out / "enc_pkg"

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_res = host.client.call(
                "native_cook_and_package",
                {
                    "output_dir": str(cook_dir),
                    "target": "windows",
                    "texture_dim": 16,
                    "encrypt": True,
                    "title_key": good_key,
                },
            )
            assert cook_res.get("ok") is True, cook_res

        apak_path = cook_dir / "game.apak"
        assert apak_path.is_file() and is_encrypted_apak(apak_path) is True

        # Wrong 32-byte key must fail cleanly
        rc_wk, out_wk, err_wk = PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=("--pak", str(apak_path), "--key-hex", wrong_key, "--smoke-frames", "1"),
        ).wait()
        assert rc_wk != 0, f"Expected non-zero exit for wrong key:\n{out_wk}\n{err_wk}"

        # AEAD ciphertext/tag tamper with valid key must fail authentication
        tampered = iso.work / "tampered_enc.apak"
        raw = bytearray(apak_path.read_bytes())
        raw[-1] ^= 0xFF
        tampered.write_bytes(bytes(raw))
        rc_tamper, out_t, err_t = PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=("--pak", str(tampered), "--key-hex", good_key, "--smoke-frames", "1"),
        ).wait()
        assert rc_tamper != 0, f"Expected non-zero exit for AEAD tamper:\n{out_t}\n{err_t}"
        combined_player = f"{out_wk}\n{err_wk}\n{out_t}\n{err_t}".lower()
        assert "panic" not in combined_player, combined_player
        assert "unknown flag" not in combined_player, combined_player


@e2e_test(
    id="T2-F21-04",
    tier=2,
    features=["F21"],
    title="aether-player.exe rejects missing --pak, nonexistent .apak path, and malformed --key-hex (short/odd/non-hex)",
    requires=("has_player",),
    milestone="M4",
)
def test_t2_f21_04_player_cli_negative_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        dummy_pak = iso.work / "dummy.apak"
        dummy_pak.write_bytes(b"APAK" + b"\x00" * 32)

        bad_invocations = [
            (),
            ("--pak", str(iso.work / "missing.apak")),
            ("--pak", str(dummy_pak), "--key-hex", "abcd"),
            ("--pak", str(dummy_pak), "--key-hex", "123"),
            ("--pak", str(dummy_pak), "--key-hex", "zz" * 32),
        ]
        for argv in bad_invocations:
            rc, out, err = PlayerProcess(ctx.binaries.aether_player, iso, args=argv).wait()
            assert rc != 0, f"Expected non-zero exit for aether-player {argv!r}\nSTDOUT:{out}\nSTDERR:{err}"


@e2e_test(
    id="T2-F21-05",
    tier=2,
    features=["F21"],
    title="aether-player.exe ships zero editor UI, zero AI authoring tools, and zero private signing keys in PE/binary",
    requires=("has_player",),
    milestone="M4",
)
def test_t2_f21_05_player_zero_editor_and_zero_source_audit(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_player is not None
    pe = inspect_pe_imports(ctx.binaries.aether_player)
    assert pe.is_pe32_plus is True

    forbidden_markers = [
        "aether-host",
        "aether-agent",
        "AETHER_LICENSE_PRIVATE_KEY",
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "native_ai_agent_chat",
        "native_blueprint_graph",
    ]
    hits = scan_binary_for_secret(ctx.binaries.aether_player, forbidden_markers)
    assert hits == [], f"Forbidden editor/agent/key markers found in aether-player.exe: {hits}"


# =============================================================================
# F22: Real UDP/QUIC Multiplayer & Live OpenXR VR (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F22-01",
    tier=2,
    features=["F22"],
    title="VR configure rejects unknown headset preset and clamps IPD [50mm, 80mm] while reporting OpenXR 1.1 status",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f22_01_vr_configure_preset_and_ipd_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            try:
                host.client.call("native_vr_configure", {"preset": "virtual_boy_1995"})
                raise AssertionError("Expected HostRpcError for unknown VR headset preset")
            except HostRpcError as exc:
                assert "unknown vr headset preset" in exc.message.lower(), exc.message

            low = host.client.call("native_vr_configure", {"preset": "meta_quest_3", "ipd_mm": 10.0})
            assert low.get("ok") is True, low
            assert abs(float(low["ipd_mm"]) - 50.0) < 0.05, low
            assert low["openxr"]["api_version"] == "1.1", low

            high = host.client.call("native_vr_configure", {"ipd_mm": 120.0})
            assert high.get("ok") is True, high
            assert abs(float(high["ipd_mm"]) - 80.0) < 0.05, high


@e2e_test(
    id="T2-F22-02",
    tier=2,
    features=["F22"],
    title="VR step clamps trigger/grip and survives dt_s=0.0; VR stereo render falls back cleanly on unknown mode",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f22_02_vr_step_and_stereo_mode_fallback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            step_res = host.client.call(
                "native_vr_step",
                {
                    "dt_s": 0.0,
                    "trigger": -2.0,
                    "grip": 5.0,
                    "gaze_ndc": [0.0, 0.0],
                    "locomotion_speed": 100.0,
                },
            )
            assert step_res.get("ok") is True and step_res.get("hand_joints") == 26, step_res
            assert all(isinstance(v, (int, float)) for v in step_res["predicted_head_pos"]), step_res

            stereo_res = host.client.call(
                "native_vr_render_stereo",
                {"mode": "bogus_anaglyph_mode", "show_fovea_ring": True},
            )
            assert stereo_res.get("ok") is True, stereo_res
            assert stereo_res["output_extent"][0] >= stereo_res["eye_extent"][0], stereo_res
            assert stereo_res["stereo_mean_abs_diff"] >= 0.0, stereo_res


@e2e_test(
    id="T2-F22-03",
    tier=2,
    features=["F22"],
    title="Netcode sim clamps ticks [1, 120], filters remote entities at interest_radius=0.0, and keeps delta/rewind finite",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f22_03_netcode_sim_tick_and_interest_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Lower tick clamp: ticks=0 -> 1 tick; interest_radius=0.0 excludes remote entity #2 at [6, 0, -4]
            r0 = host.client.call(
                "native_netcode_sim",
                {"ticks": 0, "move_x": 0.0, "move_z": 0.0, "interest_radius": 0.0},
            )
            assert r0.get("ok") is True and r0["current_tick"] == 1, r0
            assert 2 not in r0["relevant_entities"] and 1 in r0["relevant_entities"], r0

            # Upper tick clamp: ticks=999 -> +120 ticks -> current_tick == 121; interest_radius=50 includes both
            r_max = host.client.call(
                "native_netcode_sim",
                {"ticks": 999, "move_x": 1.0, "move_z": 0.0, "interest_radius": 50.0},
            )
            assert r_max.get("ok") is True and r_max["current_tick"] == 121, r_max
            assert set(r_max["relevant_entities"]) >= {1, 2}, r_max
            assert len(r_max["local_pos"]) == 3 and len(r_max["reconstructed_pos"]) == 3, r_max


@e2e_test(
    id="T2-F22-04",
    tier=2,
    features=["F22"],
    title="Real UDP/QUIC dedicated server rejects invalid bind addr and drops malformed/oversized UDP datagrams without panic",
    requires=("has_player",),
    milestone="M1,M4",
)
def test_t2_f22_04_udp_quic_invalid_addr_and_malformed_packets(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        # Invalid bind address must exit non-zero cleanly without panic
        rc_bad, out_bad, err_bad = PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=("--dedicated-server", "999.999.999.999:0"),
        ).wait()
        assert rc_bad != 0, f"Expected non-zero exit for invalid bind addr:\n{out_bad}\n{err_bad}"
        assert "panic" not in f"{out_bad}\n{err_bad}".lower(), (rc_bad, out_bad, err_bad)

        # Send malformed/truncated/oversized UDP packets to an ephemeral dedicated server port
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
        sock.close()

        proc = PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=("--dedicated-server", f"127.0.0.1:{port}", "--smoke-frames", "10"),
        )
        proc.start()
        try:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
                sender.sendto(b"\x00\xff", ("127.0.0.1", port))
                sender.sendto(b"GARBAGE_NET_PACKET_" * 200, ("127.0.0.1", port))
            rc, out, err = proc.wait()
            assert rc == 0, f"Dedicated server failed after malformed UDP datagrams (rc={rc}):\n{out}\n{err}"
            assert "panic" not in f"{out}\n{err}".lower(), (rc, out, err)
        finally:
            proc.close()


@e2e_test(
    id="T2-F22-05",
    tier=2,
    features=["F22"],
    title="OpenXR missing/corrupt loader DLL falls back cleanly and zero/odd viewport dimensions render stereo without crash",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f22_05_openxr_missing_dll_fallback_and_odd_swapchain_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        missing_dll = iso.work / "missing_openxr_loader.dll"
        corrupt_dll = iso.work / "corrupt_openxr_loader.dll"
        corrupt_dll.write_bytes(b"NOT_A_VALID_PE_DLL_BYTES")

        # 1) Missing AETHER_OPENXR_LOADER + width=0, height=0 boundary clamp
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=0,
            height=0,
            env_overrides={"AETHER_OPENXR_LOADER": str(missing_dll)},
            log_prefix="host_vr_zero",
        ) as host_zero:
            assert host_zero.client is not None
            cfg = host_zero.client.call("native_vr_configure", {"preset": "meta_quest_3"})
            assert cfg.get("ok") is True and cfg["openxr"]["api_version"] == "1.1", cfg
            if not cfg["openxr"]["loader_dll_found"] or not cfg["openxr"].get("active_runtime_json"):
                assert cfg["openxr"]["simulation_fallback"] is True, cfg

            step = host_zero.client.call("native_vr_step", {"dt_s": 1.0 / 90.0})
            assert step.get("ok") is True and step.get("hand_joints") == 26, step
            try:
                stereo = host_zero.client.call("native_vr_render_stereo", {"mode": "sbs"})
                assert stereo.get("ok") is True and stereo["output_extent"][0] >= 1 and stereo["output_extent"][1] >= 1, stereo
            except HostRpcError as exc:
                # 1x1 clamped viewport is below VrStereoCompositor's 16x16 min eye size; host must return clean error & stay healthy
                assert "mismatch" in exc.message.lower() or "size" in exc.message.lower(), exc.message
                assert host_zero.client.health().get("protocol") is not None

        # 2) Corrupt AETHER_OPENXR_LOADER + odd viewport dimensions (129x128)
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=129,
            height=128,
            env_overrides={"AETHER_OPENXR_LOADER": str(corrupt_dll)},
            log_prefix="host_vr_odd",
        ) as host_odd:
            assert host_odd.client is not None
            cfg2 = host_odd.client.call("native_vr_configure", {"preset": "valve_index"})
            assert cfg2.get("ok") is True and cfg2["openxr"]["api_version"] == "1.1", cfg2
            stereo2 = host_odd.client.call("native_vr_render_stereo", {"mode": "hmd_optics"})
            assert stereo2.get("ok") is True and stereo2["eye_extent"] == [129, 128], stereo2


# =============================================================================
# F23: Asymmetric Ed25519 Licensing, Multi-Tier SaaS & IP Protection (6 tests)
# =============================================================================


@e2e_test(
    id="T2-F23-01",
    tier=2,
    features=["F23"],
    title="SaaS denies unauthenticated/canceled/past_due requests (401), invalid JSON (400), and tier escalation (403 tier_not_entitled)",
    requires=("has_saas",),
    milestone="M6",
)
def test_t2_f23_01_saas_auth_json_and_tier_escalation_denials(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas:
            assert saas.client is not None

            # 1) Unauthenticated & bogus bearer token denied with 401 subscription_required
            for bad_key in ("", "aeth_bogus_invalid_key"):
                st_ent, b_ent = saas.client.entitlement(api_key=bad_key)
                assert st_ent == 401 and b_ent.get("error") == "subscription_required", (st_ent, b_ent)
                st_por, b_por = saas.client.portal(api_key=bad_key)
                assert st_por == 401 and b_por.get("error") == "subscription_required", (st_por, b_por)
                st_lea, b_lea = saas.client.license_lease(api_key=bad_key)
                assert st_lea == 401 and b_lea.get("error") == "subscription_required", (st_lea, b_lea)
                st_onb, b_onb = saas.client.onboarding(api_key=bad_key, name="x")
                assert st_onb == 401 and b_onb.get("error") == "subscription_required", (st_onb, b_onb)
                st_agt, b_agt = saas.client.get_agent_tools(api_key=bad_key)
                assert st_agt == 401 and b_agt.get("error") == "subscription_required", (st_agt, b_agt)

            # 2) Invalid JSON & missing session_id return 400
            for path in ("/api/checkout", "/api/session/claim"):
                st_bad, b_bad = saas.client._req(
                    "POST",
                    path,
                    raw_body=b"{not-json",
                    headers={"Content-Type": "application/json"},
                    bearer_key="",
                )
                assert st_bad == 400 and b_bad.get("error") == "invalid_json", (path, st_bad, b_bad)

            st_miss_sid, b_miss_sid = saas.client._req("POST", "/api/session/claim", json_body={}, bearer_key="")
            assert st_miss_sid == 400 and b_miss_sid.get("error") == "session_id_required", (st_miss_sid, b_miss_sid)

            # 3) Starter & Indie Pro accounts denied tier escalation on /api/license/lease (403 tier_not_entitled)
            st_co_s, co_s = saas.client.checkout(tier="starter", email="starter@aether.local")
            assert st_co_s == 200, co_s
            starter_key = urllib.parse.parse_qs(urllib.parse.urlparse(co_s["url"]).query)["key"][0]
            st_es1, starter_ent = saas.client.entitlement(starter_key)
            assert st_es1 == 200 and starter_ent["tier"] == "starter", starter_ent

            for target_tier in ("indie_pro", "studio", "enterprise"):
                st_esc, b_esc = saas.client.license_lease(api_key=starter_key, tier=target_tier)
                assert st_esc == 403 and b_esc.get("error") == "tier_not_entitled", (target_tier, st_esc, b_esc)

            st_co_i, co_i = saas.client.checkout(tier="indie_pro", email="indie@aether.local")
            assert st_co_i == 200, co_i
            indie_key = urllib.parse.parse_qs(urllib.parse.urlparse(co_i["url"]).query)["key"][0]
            st_ei, indie_ent = saas.client.entitlement(indie_key)
            assert st_ei == 200 and indie_ent["tier"] == "indie_pro", indie_ent
            st_esc2, b_esc2 = saas.client.license_lease(api_key=indie_key, tier="studio")
            assert st_esc2 == 403 and b_esc2.get("error") == "tier_not_entitled", (st_esc2, b_esc2)

            # 4) Invalid JSON on authenticated /api/license/lease and /api/onboarding
            for auth_path in ("/api/license/lease", "/api/onboarding"):
                st_ij, b_ij = saas.client._req(
                    "POST",
                    auth_path,
                    raw_body=b"{bad",
                    headers={"Content-Type": "application/json"},
                    bearer_key=indie_key,
                )
                assert st_ij == 400 and b_ij.get("error") == "invalid_json", (auth_path, st_ij, b_ij)

            # 5) past_due via invoice.payment_failed & canceled via customer.subscription.deleted revoke access (401)
            st_pf, _ = saas.client.webhook(
                {
                    "id": "evt_pf_1",
                    "type": "invoice.payment_failed",
                    "data": {"object": {"customer": indie_ent["customerId"]}},
                }
            )
            assert st_pf == 200
            st_after_pf, b_after_pf = saas.client.entitlement(indie_key)
            assert st_after_pf == 401 and b_after_pf.get("error") == "subscription_required", (st_after_pf, b_after_pf)

            st_del, _ = saas.client.webhook(
                {
                    "id": "evt_del_1",
                    "type": "customer.subscription.deleted",
                    "data": {"object": {"id": "sub_del_1", "customer": starter_ent["customerId"], "status": "canceled"}},
                }
            )
            assert st_del == 200
            st_after_del, b_after_del = saas.client.license_lease(api_key=starter_key)
            assert st_after_del == 401 and b_after_del.get("error") == "subscription_required", (st_after_del, b_after_del)


@e2e_test(
    id="T2-F23-02",
    tier=2,
    features=["F23"],
    title="SaaS verify and Host native_license reject malformed, bad-prefix, non-hex, tampered, expired, and machine-mismatched tokens",
    requires=("has_saas", "has_host"),
    milestone="M6",
)
def test_t2_f23_02_license_token_negative_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas:
            assert saas.client is not None
            st_co, co = saas.client.checkout(tier="studio", email="lic@aether.local")
            assert st_co == 200
            api_key = urllib.parse.parse_qs(urllib.parse.urlparse(co["url"]).query)["key"][0]

            st_l, lease_resp = saas.client.license_lease(
                api_key=api_key,
                tier="studio",
                machine_id="machine-alpha-01",
                ttl_days=1,
                offline_grace_days=1,
            )
            assert st_l == 200 and lease_resp["ok"] is True
            valid_tok = lease_resp["token"]
            assert valid_tok.startswith("aeth_lic_v2.")
            parsed = parse_license_token(valid_tok)
            assert parsed.version == 2 and len(parsed.signature_bytes) == 64

            # Preserve verify_v1_hmac inspector test coverage on a synthetically constructed v1 token
            syn_v1_tok = _mint_v1_token(
                {
                    "customer_id": "cus_syn_v1",
                    "tier": "studio",
                    "issued_at_unix": 1700000000,
                    "expires_at_unix": 1700086400,
                }
            )
            assert verify_v1_hmac(syn_v1_tok, _DEV_V1_SECRET) is True
            assert verify_v1_hmac(syn_v1_tok, "wrong-secret") is False

            parts = valid_tok.split(".")
            tampered_payload = ("A" if parts[1][0] != "A" else "B") + parts[1][1:]
            tampered_sig = ("A" if parts[2][0] != "A" else "B") + parts[2][1:]

            bad_tokens = [
                "",
                "only.two",
                "a.b.c.d",
                f"aeth_lic_v9.{parts[1]}.{parts[2]}",
                syn_v1_tok,
                f"aeth_lic_v2.{parts[1]}.{'!' * 86}",
                f"aeth_lic_v2.{tampered_payload}.{parts[2]}",
                f"aeth_lic_v2.{parts[1]}.{tampered_sig}",
            ]

            for tok in bad_tokens:
                st_v, b_v = saas.client.license_verify(tok)
                assert st_v == 400 and b_v.get("valid") is False and b_v.get("error"), (tok, st_v, b_v)

            # Machine ID mismatch and expired-past-grace on SaaS verify
            st_mm, b_mm = saas.client.license_verify(valid_tok, machine_id="machine-beta-99")
            assert st_mm == 400 and b_mm.get("valid") is False and "machine_id mismatch" in b_mm.get("error", ""), b_mm

            hard_deadline = int(parsed.payload["expires_at_unix"]) + int(parsed.payload["offline_grace_days"]) * 86400
            st_exp, b_exp = saas.client.license_verify(valid_tok, now_unix=hard_deadline + 10)
            assert st_exp == 400 and b_exp.get("valid") is False and "expired" in b_exp.get("error", ""), b_exp

            # Expired Ed25519 v2 token minted via saas/entitlements.mjs so Host wall-clock rejects it
            entitlements_uri = (ctx.engine_root / "saas" / "entitlements.mjs").resolve().as_uri()
            mint_js = (
                f"import {{ mintLicenseLease }} from {json.dumps(entitlements_uri)}; "
                "const r = mintLicenseLease({ customerId: 'cus_exp_test', email: 'exp@aether.local', "
                "tier: 'studio', ttlDays: 1, offlineGraceDays: 1, nowUnix: 1700000000 }); "
                "process.stdout.write(r.token);"
            )
            mint_proc = subprocess.run(
                [str(ctx.binaries.node), "--input-type=module", "-e", mint_js],
                cwd=str(ctx.engine_root),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=15.0,
                check=True,
            )
            expired_tok = mint_proc.stdout.strip()
            assert expired_tok.startswith("aeth_lic_v2."), expired_tok
            st_e2, b_e2 = saas.client.license_verify(expired_tok)
            assert st_e2 == 400 and "expired" in b_e2.get("error", ""), b_e2

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            for tok in [*bad_tokens, valid_tok, expired_tok]:
                try:
                    host.client.call("native_license", {"action": "activate", "lease_token": tok})
                    raise AssertionError(f"Expected HostRpcError for invalid/mismatched/expired token {tok!r}")
                except HostRpcError as exc:
                    assert exc.message, exc

            try:
                host.client.call("native_license", {"action": "activate"})
                raise AssertionError("Expected HostRpcError when activate omits lease_token")
            except HostRpcError as exc:
                assert "requires 'lease_token'" in exc.message.lower(), exc.message

            try:
                host.client.call("native_license", {"action": "bogus_license_action"})
                raise AssertionError("Expected HostRpcError for unknown native_license action")
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "invalid enum value", "unknown native_license action")


@e2e_test(
    id="T2-F23-03",
    tier=2,
    features=["F23"],
    title="SaaS Stripe webhook verification rejects missing signature, malformed signature, wrong/tampered signature, and >300s replay",
    requires=("has_saas",),
    milestone="M6",
)
def test_t2_f23_03_stripe_webhook_signature_and_replay_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        wh_secret = "whsec_tier2_strict_test_secret"
        event = {
            "id": "evt_t2_001",
            "type": "checkout.session.completed",
            "data": {"object": {"id": "cs_t2_001", "customer": "cus_t2_001"}},
        }
        with SaasProcess(
            ctx.binaries.node,
            ctx.binaries.saas_server,
            iso,
            env_overrides={"STRIPE_WEBHOOK_SECRET": wh_secret},
        ) as saas:
            assert saas.client is not None

            # 1) Missing Stripe-Signature header
            st1, b1 = saas.client.webhook(event)
            assert st1 == 400 and b1.get("error") == "webhook_invalid", (st1, b1)
            assert "missing" in b1.get("message", "").lower(), b1

            # 2) Malformed Stripe-Signature header (missing v1=)
            st2, b2 = saas.client.webhook(event, signature="t=1700000000")
            assert st2 == 400 and b2.get("error") == "webhook_invalid", (st2, b2)
            assert "malformed" in b2.get("message", "").lower(), b2

            # 3) Wrong signature
            st3, b3 = saas.client.webhook(event, signature=f"t={int(time.time())},v1={'0' * 64}")
            assert st3 == 400 and b3.get("error") == "webhook_invalid", (st3, b3)
            assert "invalid signature" in b3.get("message", "").lower(), b3

            # 4) Replay timestamp older than 300s (valid HMAC for stale timestamp)
            stale_ts = int(time.time()) - 600
            st4, b4 = saas.client.webhook(event, webhook_secret=wh_secret, timestamp=stale_ts)
            assert st4 == 400 and b4.get("error") == "webhook_invalid", (st4, b4)
            assert "timestamp too old" in b4.get("message", "").lower(), b4


@e2e_test(
    id="T2-F23-04",
    tier=2,
    features=["F23"],
    title="Shipped native binaries contain zero private signing keys or PEM private key blocks",
    requires=("has_host",),
    milestone="M6",
)
def test_t2_f23_04_binary_private_key_absence_scan(ctx: E2EContext) -> None:
    targets = [p for p in (ctx.binaries.aether_host, ctx.binaries.aether_studio, ctx.binaries.aether_player) if p and p.is_file()]
    assert targets, "Expected at least aether-host.exe to scan"

    forbidden_patterns = [
        "AETHER_LICENSE_PRIVATE_KEY",
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
    ]
    if ctx.caps.has_lic_v2:
        forbidden_patterns.append(_DEV_V1_SECRET)

    for exe in targets:
        hits = scan_binary_for_secret(exe, forbidden_patterns)
        assert hits == [], f"Private key / secret marker leaked in {exe.name}: {hits}"


@e2e_test(
    id="T2-F23-05",
    tier=2,
    features=["F23"],
    title="Ed25519 aeth_lic_v2 rejects bad signature, tampered payload, expired/mismatched token and enforces Starter feature gates",
    requires=("has_lic_v2",),
    milestone="M6",
)
def test_t2_f23_05_ed25519_v2_and_starter_feature_gate(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        payload_obj = {
            "version": 2,
            "license_id": "lic_v2_neg",
            "customer_id": "cus_v2_neg",
            "tier": "enterprise",
            "machine_id": "wrong-machine-id-000",
            "issued_at_unix": 1700000000,
            "expires_at_unix": 1700086400,
            "offline_grace_days": 1,
            "features": ["encrypted_apak", "path_tracer_4k_ultra"],
        }
        payload_b64 = _b64url_no_pad(json.dumps(payload_obj, separators=(",", ":")).encode("utf-8"))
        zero_sig_b64 = _b64url_no_pad(b"\x00" * 64)
        bad_sig_v2 = f"aeth_lic_v2.{payload_b64}.{zero_sig_b64}"
        tampered_payload_v2 = f"aeth_lic_v2.{payload_b64[:-1]}A.{zero_sig_b64}"

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"AETHER_LICENSE_ENFORCE": "1"},
        ) as host:
            assert host.client is not None

            for tok in (bad_sig_v2, tampered_payload_v2):
                try:
                    host.client.call("native_license", {"action": "activate", "lease_token": tok})
                    raise AssertionError(f"Expected HostRpcError rejecting invalid aeth_lic_v2 {tok[:32]}...")
                except HostRpcError as exc:
                    assert "unsupported license prefix" not in exc.message.lower(), exc.message
                    _assert_real_rpc_error(
                        exc,
                        "signature",
                        "invalid",
                        "tamper",
                        "expired",
                        "machine",
                        "decode",
                        "ed25519",
                        "verify",
                        "license",
                        "base64",
                        "token",
                    )

            # Starter enforcement: status must show enforced=True, tier=starter, paid gates=False
            status = host.client.call("native_license", {"action": "status"})
            assert status.get("enforced") is True and status.get("tier") == "starter", status
            assert status["features"]["encrypted_apak"] is False, status
            assert status["features"]["path_tracer_4k_ultra"] is False, status

            if ctx.caps.has_encrypted_apak:
                try:
                    host.client.call(
                        "native_cook_and_package",
                        {
                            "output_dir": str(iso.cook_out / "starter_denied"),
                            "target": "windows",
                            "texture_dim": 16,
                            "encrypt": True,
                            "title_key": "aa" * 32,
                        },
                    )
                    raise AssertionError("Expected HostRpcError denying encrypted .apak in enforced Starter tier")
                except HostRpcError as exc:
                    assert "unsupported license prefix" not in exc.message.lower(), exc.message
                    _assert_real_rpc_error(
                        exc,
                        "license",
                        "tier",
                        "starter",
                        "entitl",
                        "encrypted",
                        "feature",
                        "denied",
                        "upgrade",
                        "apak",
                        "pro",
                        "studio",
                        "enterprise",
                    )


@e2e_test(
    id="T2-F23-06",
    tier=2,
    features=["F23"],
    title="package-proprietary-release.ps1 -SkipBuild stages clean allowlisted release and audit_release_dir_no_leaks catches injected leaks",
    requires=("has_powershell", "has_host"),
    milestone="M6",
)
def test_t2_f23_06_packager_clean_and_leak_injection_audit(ctx: E2EContext) -> None:
    packager = ctx.engine_root / "scripts" / "package-proprietary-release.ps1"
    assert packager.is_file(), f"Missing packager script: {packager}"
    assert ctx.binaries.aether_host is not None

    with ctx.new_isolated_env() as iso:
        stage_dir = iso.work / "release_stage"
        target_root = ctx.binaries.cargo_target_dir or ctx.binaries.aether_host.parent.parent
        env = iso.build_env({"CARGO_TARGET_DIR": str(target_root)})

        proc = subprocess.run(
            [
                str(ctx.binaries.powershell),
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(packager),
                "-SkipBuild",
                "-OutputDir",
                str(stage_dir),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=60.0,
            check=False,
        )
        assert proc.returncode == 0, f"Packager failed (rc={proc.returncode}):\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"

        clean_ok, clean_findings = audit_release_dir_no_leaks(stage_dir)
        assert clean_ok and not clean_findings, f"Clean staged release failed audit: {clean_findings}"

        # Copy to second temp dir and verify audit catches every injected leak class
        mut_dir = iso.work / "release_mutated"
        shutil.copytree(stage_dir, mut_dir)
        manifest_path = mut_dir / "RELEASE_MANIFEST.json"
        orig_manifest_text = manifest_path.read_text(encoding="utf-8-sig")
        orig_manifest = json.loads(orig_manifest_text)

        # 1) Inject .rs source file
        leak_rs = mut_dir / "leak.rs"
        leak_rs.write_text("fn secret() {}\n", encoding="utf-8")
        ok_rs, f_rs = audit_release_dir_no_leaks(mut_dir)
        assert not ok_rs and any(".rs" in f for f in f_rs), f_rs
        leak_rs.unlink()

        # 2) Inject .pdb debug symbols
        leak_pdb = mut_dir / "aether-host.pdb"
        leak_pdb.write_bytes(b"PDB_SYMBOLS")
        ok_pdb, f_pdb = audit_release_dir_no_leaks(mut_dir)
        assert not ok_pdb and any(".pdb" in f for f in f_pdb), f_pdb
        leak_pdb.unlink()

        # 3) Inject path traversal in RELEASE_MANIFEST.json
        outside_file = iso.work / "outside_secret.txt"
        outside_bytes = b"outside"
        outside_file.write_bytes(outside_bytes)
        trav_manifest = dict(orig_manifest)
        trav_manifest["files"] = [
            *orig_manifest["files"],
            {
                "file": "../outside_secret.txt",
                "bytes": len(outside_bytes),
                "sha256": hashlib.sha256(outside_bytes).hexdigest(),
            },
        ]
        manifest_path.write_text(json.dumps(trav_manifest), encoding="utf-8")
        ok_trav, f_trav = audit_release_dir_no_leaks(mut_dir)
        assert not ok_trav and any("traversal" in f.lower() for f in f_trav), f_trav

        # 4) Inject wrong sha256 in RELEASE_MANIFEST.json
        bad_hash_manifest = json.loads(orig_manifest_text)
        bad_hash_manifest["files"][0]["sha256"] = "0" * 64
        manifest_path.write_text(json.dumps(bad_hash_manifest), encoding="utf-8")
        ok_sha, f_sha = audit_release_dir_no_leaks(mut_dir)
        assert not ok_sha and any("sha256 mismatch" in f.lower() for f in f_sha), f_sha
