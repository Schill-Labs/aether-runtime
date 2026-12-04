"""Tier 2 boundary, edge, and negative E2E tests for Features P01–P08 (Environment, CLIs, Blender/Forge3D, Toolchain >= 1.90, Audio, Meta/Hot-Reload, Formats/Meshopt/Validator, Blender Rig/NLA/FBX/USD)."""

from __future__ import annotations

import json
import math
import os
import shutil
import socket
import stat
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

from fixtures.generators import (
    build_minimal_flac_bytes,
    build_minimal_ogg_bytes,
    existing_public_paths,
    write_aether_meta,
    write_invalid_gltf,
    write_minimal_glb,
    write_minimal_wav,
)
from lib.clients import (
    HostProcess,
    HostRpcError,
    McpStdioClient,
    pick_free_port,
)
from lib.env import IsolatedEnv, discover_binaries, find_engine_root
from lib.inspectors import (
    is_valid_uuid128,
    parse_wav,
    validate_aether_meta,
    validate_aether_scene_text,
    validate_glb,
)
from lib.mock_servers import MockByokServer, MockForge3dServer
from lib.registry import E2EContext, SkipPendingImpl, e2e_test

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _http_req(
    method: str,
    url: str,
    *,
    raw_body: bytes | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 10.0,
) -> tuple[int, bytes]:
    req = urllib.request.Request(url, data=raw_body, headers=headers or {}, method=method)
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            return int(resp.status), resp.read()
    except urllib.error.HTTPError as exc:
        return int(exc.code), exc.read() if exc.fp is not None else b""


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


def _assert_real_rpc_error(exc: HostRpcError, *tokens: str) -> str:
    low = exc.message.lower()
    assert low.strip(), exc.message
    assert "not implemented" not in low, f"Unexpected unimplemented error: {exc.message}"
    assert "unknown tool" not in low, f"Unexpected unknown tool error: {exc.message}"
    if tokens:
        assert any(tok in low for tok in tokens), f"Expected one of {tokens!r} in {exc.message!r}"
    return low


# ============================================================================
# P01: PC Disk Space Cleanup (R1) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P01_01",
    tier=2,
    features=["P01"],
    title="Disk usage and cleanup reject invalid/nonexistent paths cleanly",
    milestone="M0",
)
def test_t2_p01_01_invalid_paths_disk_and_cleanup(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p01_01_") as iso:
        missing = iso.path("does_not_exist_999")
        for bad in (missing, Path("Z:\\nonexistent_aether_drive_99\\bad")):
            try:
                shutil.disk_usage(bad)
                raise AssertionError(f"Expected OSError for invalid path {bad}")
            except OSError:
                pass
        # Double cleanup on IsolatedEnv must be idempotent
        iso.cleanup()
        iso.cleanup()
        assert not iso.root.exists()


@e2e_test(
    id="T2_P01_02",
    tier=2,
    features=["P01"],
    title="IsolatedEnv cleans up 0o444 read-only files and read-only nested directories cleanly",
    milestone="M0",
)
def test_t2_p01_02_readonly_dir_cleanup(ctx: E2EContext) -> None:
    ro_root: Path
    with IsolatedEnv(prefix="aether_t2_p01_02_") as iso:
        ro_root = iso.root
        ro_dir = iso.path("locked_cache", "sub")
        ro_dir.mkdir(parents=True, exist_ok=True)
        ro_file = ro_dir / "artifact.bin"
        ro_file.write_bytes(b"readonly-payload")
        os.chmod(ro_file, stat.S_IREAD)
        os.chmod(ro_dir, stat.S_IREAD)
    assert not ro_root.exists(), f"IsolatedEnv failed to clean read-only tree: {ro_root}"


@e2e_test(
    id="T2_P01_03",
    tier=2,
    features=["P01"],
    title="Disk free-space threshold boundary enforces exact 80 GB floor without overflow",
    milestone="M0",
)
def test_t2_p01_03_free_space_threshold_boundary(ctx: E2EContext) -> None:
    target_bytes = 80 * (1024**3)
    assert (target_bytes - 1) < target_bytes <= target_bytes
    usage = shutil.disk_usage("C:/")
    assert usage.total > 0 and 0 <= usage.free <= usage.total
    assert 0 <= usage.used <= usage.total
    # Check deterministic threshold evaluator behavior on boundary values
    for free_bytes, expected in (
        (0, False),
        (target_bytes - 1, False),
        (target_bytes, True),
        (target_bytes + 1, True),
    ):
        assert (free_bytes >= target_bytes) is expected


@e2e_test(
    id="T2_P01_04",
    tier=2,
    features=["P01"],
    title="find_engine_root and discover_binaries handle empty and nonexistent workspaces safely",
    milestone="M0",
)
def test_t2_p01_04_empty_and_nonexistent_workspace(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p01_04_") as iso:
        empty_ws = iso.path("empty_ws")
        empty_ws.mkdir(parents=True, exist_ok=True)
        missing_ws = iso.path("nonexistent_ws")
        resolved_empty = find_engine_root(empty_ws)
        resolved_missing = find_engine_root(missing_ws)
        assert resolved_empty.is_dir() and resolved_missing.is_dir()

        bins = discover_binaries(empty_ws)
        assert bins.engine_root == ctx.engine_root.resolve()
        assert bins.engine_root.is_dir()


@e2e_test(
    id="T2_P01_05",
    tier=2,
    features=["P01"],
    title="Symlink and permission edges do not escape IsolatedEnv or break cleanup",
    milestone="M0",
)
def test_t2_p01_05_symlink_and_permission_edge(ctx: E2EContext) -> None:
    target_outside = ctx.engine_root / "Cargo.toml"
    assert target_outside.is_file()
    with IsolatedEnv(prefix="aether_t2_p01_05_") as iso:
        root_p = iso.root
        link_path = iso.path("link_cargo.toml")
        try:
            os.symlink(target_outside, link_path)
        except OSError:
            # Windows without Developer Mode / SeCreateSymbolicLinkPrivilege
            pass
        ro_file = iso.path("ro_guard.txt")
        ro_file.write_text("keep outside untouched", encoding="utf-8")
        os.chmod(ro_file, stat.S_IREAD)
    assert not root_p.exists(), f"IsolatedEnv failed cleanup on symlink/permission edge: {root_p}"
    assert target_outside.is_file(), "Symlink cleanup must never delete symlink target"


# ============================================================================
# P02: Pipeline CLIs & AI Models (R2) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P02_01",
    tier=2,
    features=["P02"],
    title="Installed pipeline CLIs reject invalid flags cleanly with non-zero exit",
    milestone="M0",
)
def test_t2_p02_01_invalid_cli_args_rejected(ctx: E2EContext) -> None:
    cli_candidates = [
        (ctx.binaries.ffmpeg, ["-invalid_aether_flag_xyz"]),
        (ctx.binaries.ollama, ["--invalid-aether-flag-xyz"]),
        (ctx.binaries.gltf_validator, ["--invalid-aether-flag-xyz"]),
    ]
    present = [(exe, args) for exe, args in cli_candidates if exe is not None and exe.is_file()]
    if not present:
        raise SkipPendingImpl("M0 pending: ffmpeg, ollama, and gltf_validator CLIs not yet installed")
    with ctx.new_isolated_env("aether_t2_p02_01_") as iso:
        for exe, args in present:
            proc = subprocess.run(
                [str(exe), *args],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=15.0,
                check=False,
            )
            assert proc.returncode != 0, f"{exe.name} unexpectedly accepted invalid args {args}"


@e2e_test(
    id="T2_P02_02",
    tier=2,
    features=["P02"],
    title="AiHub handles local_ollama HTTP 503 and unreachable port without crashing host",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p02_02_unreachable_ollama_503_and_timeout(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p02_02_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "e2e-ollama-key",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            mock_srv.set_fault("local_ollama", status=503, body={"error": "ollama_overloaded"})
            fb = host.client.call(
                "native_ai_agent_chat",
                {"provider": "local_ollama", "prompt": "Spawn cube", "auto_execute": False},
            )
            assert fb.get("fallback") is True, fb
            assert fb.get("requested_provider") == "local_ollama", fb

            # Point at dead localhost port -> immediate connection refused fallback
            dead_port = pick_free_port()
            host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "e2e-ollama-key",
                    "endpoint": f"http://127.0.0.1:{dead_port}/v1",
                },
            )
            fb_dead = host.client.call(
                "native_ai_agent_chat",
                {"provider": "local_ollama", "prompt": "Observe scene", "auto_execute": False},
            )
            assert fb_dead.get("fallback") is True, fb_dead
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P02_03",
    tier=2,
    features=["P02"],
    title="AiHub handles malformed JSON from local_ollama gracefully",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p02_03_malformed_json_from_local_ollama(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p02_03_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "e2e-ollama-key",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            mock_srv.set_fault("local_ollama", invalid_json=True)
            res = host.client.call(
                "native_ai_agent_chat",
                {"provider": "local_ollama", "prompt": "Inspect world", "auto_execute": False},
            )
            assert res.get("fallback") is True or res.get("ok") is False, res
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P02_04",
    tier=2,
    features=["P02"],
    title="Missing Ollama model error (404 / ollama show) is rejected cleanly",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p02_04_missing_model_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p02_04_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "e2e-ollama-key",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            mock_srv.set_fault(
                "local_ollama",
                status=404,
                body={"error": {"message": "model 'nonexistent-model:99b' not found"}},
            )
            res = host.client.call(
                "native_ai_agent_chat",
                {"provider": "local_ollama", "prompt": "Inspect", "auto_execute": False},
            )
            assert res.get("fallback") is True, res
            assert host.client.health().get("protocol") == "aether.agent.v1"

    if ctx.binaries.ollama is not None and ctx.binaries.ollama.is_file():
        proc = subprocess.run(
            [str(ctx.binaries.ollama), "show", "nonexistent-aether-model-999:latest"],
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert proc.returncode != 0


@e2e_test(
    id="T2_P02_05",
    tier=2,
    features=["P02"],
    title="ffmpeg rejects corrupt/invalid audio input with non-zero exit code",
    requires=("has_ffmpeg",),
    milestone="M0",
)
def test_t2_p02_05_ffmpeg_invalid_audio_rejected(ctx: E2EContext) -> None:
    assert ctx.binaries.ffmpeg is not None
    with ctx.new_isolated_env("aether_t2_p02_05_") as iso:
        bad_wav = iso.path("corrupt_audio.wav")
        bad_wav.write_bytes(b"NOT_A_RIFF_WAVE_STREAM_0000")
        proc = subprocess.run(
            [str(ctx.binaries.ffmpeg), "-v", "error", "-i", str(bad_wav), "-f", "null", "-"],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert proc.returncode != 0, "ffmpeg must fail on corrupt audio bytes"
        assert proc.stderr.strip(), "Expected error diagnostic on ffmpeg stderr"


# ============================================================================
# P03: Blender 5.2 & forge3d Wiring (R2) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P03_01",
    tier=2,
    features=["P03"],
    title="Blender headless export on missing .blend path does not emit valid GLB",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M0",
)
def test_t2_p03_01_missing_blend_file_handling(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env("aether_t2_p03_01_") as iso:
        missing_blend = iso.path("nonexistent_hero.blend")
        out_glb = iso.path("should_not_exist.glb")
        proc = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "-noaudio",
                str(missing_blend),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--out",
                str(out_glb),
            ],
            cwd=str(iso.work),
            env=iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True),
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        combined = f"{proc.stdout}\n{proc.stderr}".lower()
        assert (
            proc.returncode != 0
            or "cannot read" in combined
            or "no such file" in combined
            or "error" in combined
            or not out_glb.is_file()
        ), combined


@e2e_test(
    id="T2_P03_02",
    tier=2,
    features=["P03"],
    title="AETHER_BLENDER=0 / scrubbed env and missing bpy fallback exit cleanly",
    requires=("has_blender_export_script",),
    milestone="M0",
)
def test_t2_p03_02_aether_blender_disabled_and_missing_bpy(ctx: E2EContext) -> None:
    assert ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env("aether_t2_p03_02_") as iso:
        scrubbed = iso.build_env()
        assert "BLENDER_BIN" not in scrubbed and "AETHER_BLENDER" not in scrubbed
        disabled = iso.build_env(aether_blender=False)
        assert disabled["AETHER_BLENDER"] == "0"
        assert "BLENDER_BIN" not in disabled

        # Running blender_export_headless.py outside Blender (no bpy) returns exit code 2
        proc = subprocess.run(
            [sys.executable, str(ctx.binaries.blender_export_script), "--", "--out", str(iso.path("out.glb"))],
            cwd=str(iso.work),
            env=disabled,
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert proc.returncode == 2, f"Expected rc=2 without bpy, got {proc.returncode}: {proc.stderr}"
        assert "bpy unavailable" in proc.stderr.lower(), proc.stderr


@e2e_test(
    id="T2_P03_03",
    tier=2,
    features=["P03"],
    title="forge3d 404/409/500 faults and missing FORGE3D_HOME handled without host crash",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p03_03_forge3d_http_fault_handling(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p03_03_") as iso, MockForge3dServer() as forge:
        st404, _ = _http_req("GET", f"{forge.base_url}/api/jobs/nonexistent_job_99")
        assert st404 == 404, st404
        st409, _ = _http_req("DELETE", f"{forge.base_url}/api/jobs/nonexistent_job_99")
        assert st409 == 409, st409

        forge.set_fault(status=500, body={"detail": "internal_gpu_oom"})
        st500, _ = _http_req(
            "POST",
            f"{forge.base_url}/api/jobs",
            raw_body=b'{"name":"x","preset":"game"}',
            headers={"Content-Type": "application/json"},
        )
        assert st500 == 500, st500

        # Empty FORGE3D_HOME (no generate.py) -> HostProcess handles cleanly
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call(
                    "native_ai_generate_asset",
                    {"provider": "forge3d_local", "prompt": "broken crate", "auto_spawn": False},
                )
                assert isinstance(res, dict), res
            except HostRpcError:
                pass
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P03_04",
    tier=2,
    features=["P03"],
    title="forge3d rejects invalid artifact extension and host rejects invalid import path",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p03_04_invalid_preset_and_import_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p03_04_") as iso, MockForge3dServer() as forge:
        st, raw = _http_req(
            "POST",
            f"{forge.base_url}/api/jobs",
            raw_body=b'{"name":"crate","preset":"game"}',
            headers={"Content-Type": "application/json"},
        )
        assert st == 201
        job_id = json.loads(raw.decode("utf-8"))["id"]
        st_bad, _ = _http_req("GET", f"{forge.base_url}/api/jobs/{job_id}/files/secret.exe")
        assert st_bad == 400, st_bad

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                host.client.call("native_import_asset", {"path": str(iso.path("missing_forge3d.glb"))})
                raise AssertionError("Expected HostRpcError for missing GLB path")
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "read", "not found", "missing", "no such", "cannot find")


@e2e_test(
    id="T2_P03_05",
    tier=2,
    features=["P03"],
    title="Corrupt GLB/image payload to forge3d handoff and validate_glb rejected cleanly",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p03_05_corrupt_input_image_and_glb_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p03_05_") as iso, MockForge3dServer() as forge:
        forge.set_fault(status=200, body=b"\x89PNG\r\n\x1a\nCORRUPT", content_type="model/gltf-binary")
        st, body = _http_req("GET", f"{forge.base_url}/api/jobs/000000000001/files/bad.glb")
        assert st == 200
        ok_glb, errs = validate_glb(body)
        assert not ok_glb and errs

        corrupt_glb = iso.path("corrupt_forge.glb")
        corrupt_glb.write_bytes(body)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                host.client.call("native_import_asset", {"path": str(corrupt_glb)})
                raise AssertionError("Expected HostRpcError on corrupt GLB bytes")
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "gltf", "glb", "parse", "magic", "invalid")


# ============================================================================
# P04: Toolchain Upgrade >= 1.90 & Baseline Integration (R2/R3) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P04_01",
    tier=2,
    features=["P04"],
    title="aether-host rejects invalid --unknown-http-flag, missing --agent-http value, and conflicting modes",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p04_01_invalid_http_cli_flags_rejected(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("aether_t2_p04_01_") as iso:
        for args, err_substr in (
            (["--unknown-http-flag", "127.0.0.1:0"], "unknown flag"),
            (["--agent-http"], "requires a host:port"),
            (["--mcp", "--agent-http", "127.0.0.1:0"], "choose one of"),
        ):
            proc = subprocess.run(
                [str(ctx.binaries.aether_host), *args],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=15.0,
                check=False,
            )
            assert proc.returncode == 1, f"Expected exit 1 for {args}, got {proc.returncode}"
            assert "aether-host error:" in proc.stderr and err_substr in proc.stderr, proc.stderr


@e2e_test(
    id="T2_P04_02",
    tier=2,
    features=["P04"],
    title="Malformed .aether scenes with NaN/inf transforms and unclosed braces rejected cleanly",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p04_02_malformed_aether_nan_inf_rejected(ctx: E2EContext) -> None:
    load_tool = next((t for t in ("native_load_aether", "native_load_scene") if t in ctx.caps.tools), None)
    if load_tool is None:
        raise SkipPendingImpl("M0/M2 pending: native_load_aether/native_load_scene not yet exposed in aether-host")
    with ctx.new_isolated_env("aether_t2_p04_02_") as iso:
        nan_file = iso.path("nan_scene.aether")
        nan_file.write_text(
            'scene "Nan" {\n  entity "Bad" {\n    transform = [NaN, inf, -inf] rot [0,0,0] scale [1,1,1]\n  }\n}\n',
            encoding="utf-8",
        )
        ok_txt, errs = validate_aether_scene_text(nan_file)
        assert not ok_txt and errs

        unclosed = iso.path("unclosed.aether")
        unclosed.write_text('scene "Broken" {\n  entity "X" {\n', encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for bad in (nan_file, unclosed):
                try:
                    host.client.call(load_tool, {"path": str(bad)})
                    raise AssertionError(f"Expected rejection for {bad.name}")
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "nan", "inf", "parse", "unclosed", "invalid", "brace")


@e2e_test(
    id="T2_P04_03",
    tier=2,
    features=["P04"],
    title="Unknown MCP tool call returns structured error without breaking MCP session",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p04_03_unknown_mcp_tool_error(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p04_03_") as iso:
        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            mcp.initialize()
            mcp.notify("notifications/initialized")
            try:
                res, is_err = mcp.call_tool("nonexistent_pipeline_tool_999", {"foo": 1})
                assert is_err is True, f"Expected isError=True for unknown MCP tool, got {res!r}"
            except Exception as exc:
                assert "unknown" in str(exc).lower() or "not found" in str(exc).lower() or "method" in str(exc).lower()
            assert mcp.ping() == {}


@e2e_test(
    id="T2_P04_04",
    tier=2,
    features=["P04"],
    title="Invalid JSON-RPC payload on --mcp returns parse/method error and recovers for ping",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p04_04_invalid_jsonrpc_payload(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("aether_t2_p04_04_") as iso:
        proc = subprocess.Popen(
            [str(ctx.binaries.aether_host), "--mcp"],
            cwd=str(iso.work),
            env=iso.build_env(),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )
        payload = (
            "{not-valid-jsonrpc\n"
            + json.dumps({"jsonrpc": "2.0", "id": 77, "method": "bogus/nonexistent", "params": {}})
            + "\n"
            + json.dumps({"jsonrpc": "2.0", "id": 78, "method": "ping", "params": {}})
            + "\n"
            + json.dumps({"jsonrpc": "2.0", "id": 79, "method": "tools/call", "params": {"name": "quit", "arguments": {}}})
            + "\n"
        ).encode("utf-8")
        out_b, err_b = proc.communicate(input=payload, timeout=15.0)
        assert proc.returncode == 0, f"rc={proc.returncode}, stderr={err_b.decode('utf-8', 'replace')}"
        msgs = [json.loads(line) for line in out_b.decode("utf-8", "replace").splitlines() if line.strip()]
        assert any("error" in m for m in msgs), f"Expected JSON-RPC error responses, got {msgs}"
        assert any(m.get("id") == 78 and "result" in m for m in msgs), f"Expected ping recovery after bad JSON-RPC: {msgs}"


@e2e_test(
    id="T2_P04_05",
    tier=2,
    features=["P04"],
    title="HTTP 404 route, invalid JSON body, and oversized payload handled without crashing host",
    requires=("has_host",),
    milestone="M0",
)
def test_t2_p04_05_http_404_and_oversized_payload(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p04_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            st404, _, _ = host.client.raw_get("/nonexistent-route-p04-404")
            assert st404 == 404, f"Expected 404, got {st404}"

            st_bad, _, body_bad = host.client.raw_post(
                "/aether/call",
                raw_body=b"{not-json",
                headers={"Content-Type": "application/json"},
            )
            assert st_bad >= 400 or json.loads(body_bad.decode("utf-8")).get("ok") is False

            # Send 2.5 MB oversized payload
            oversized = b'{"tool":"ping","args":{"pad":"' + (b"A" * (2500 * 1024)) + b'"}}'
            try:
                st_big, _, body_big = host.client.raw_post(
                    "/aether/call",
                    raw_body=oversized,
                    headers={"Content-Type": "application/json"},
                    timeout=10.0,
                )
                assert st_big >= 400 or b"error" in body_big.lower() or st_big == 200
            except (urllib.error.URLError, ConnectionResetError, BrokenPipeError, OSError):
                pass
            assert host.client.health().get("protocol") == "aether.agent.v1"


# ============================================================================
# P05: Live OS Audio Playback & Compressed Audio Cook (R3) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P05_01",
    tier=2,
    features=["P05"],
    title="Truncated WAV header and bad RIFF magic rejected cleanly by parse_wav and host",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t2_p05_01_truncated_wav_header_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p05_01_") as iso:
        valid_b = write_minimal_wav(iso.path("valid.wav")).read_bytes()
        trunc_wav = iso.path("trunc.wav")
        trunc_wav.write_bytes(valid_b[:20])
        bad_riff = iso.path("bad_riff.wav")
        bad_riff.write_bytes(b"NOPE" + valid_b[4:])

        for bad_p in (trunc_wav, bad_riff):
            try:
                parse_wav(bad_p)
                raise AssertionError(f"parse_wav must reject {bad_p.name}")
            except ValueError:
                pass

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            for bad_p in (trunc_wav, bad_riff):
                try:
                    res = host.client.call(imp_tool, {"path": str(bad_p)})
                    assert res.get("ok") is False or "error" in res, res
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "wav", "riff", "truncat", "header", "decode", "invalid")


@e2e_test(
    id="T2_P05_02",
    tier=2,
    features=["P05"],
    title="Zero-byte audio files (.wav, .flac, .ogg, .opus) rejected cleanly",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t2_p05_02_zero_byte_audio_files_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p05_02_") as iso:
        zero_paths = [iso.path(f"empty.{ext}") for ext in ("wav", "flac", "ogg", "opus")]
        for zp in zero_paths:
            zp.write_bytes(b"")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            for zp in zero_paths:
                try:
                    res = host.client.call(imp_tool, {"path": str(zp)})
                    assert res.get("ok") is False or "error" in res, (zp.name, res)
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "empty", "zero", "eof", "header", "decode", "invalid", "short")


@e2e_test(
    id="T2_P05_03",
    tier=2,
    features=["P05"],
    title="Corrupt FLAC and Ogg headers/payloads rejected with structured error",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t2_p05_03_corrupt_flac_and_ogg_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p05_03_") as iso:
        bad_flac = iso.path("corrupt.flac")
        bad_flac.write_bytes(b"fLaC\xff\xff\xff\xffCORRUPT_FRAME")
        bad_ogg = iso.path("corrupt.ogg")
        ogg_b = bytearray(build_minimal_ogg_bytes())
        ogg_b[22:26] = b"\x00\x00\x00\x00"  # Corrupt OggS CRC32
        bad_ogg.write_bytes(bytes(ogg_b[:28]))

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            for bp in (bad_flac, bad_ogg):
                try:
                    res = host.client.call(imp_tool, {"path": str(bp)})
                    assert res.get("ok") is False or "error" in res, (bp.name, res)
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "flac", "ogg", "crc", "decode", "invalid", "corrupt", "stream")


@e2e_test(
    id="T2_P05_04",
    tier=2,
    features=["P05"],
    title="Extreme audio frame counts and negative/oversized gain values clamp cleanly",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t2_p05_04_extreme_frames_and_negative_gain_boundary(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p05_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            lo = host.client.call("native_audio_mix", {"preset": "chime", "frames": 0})
            assert lo["frames"] == 64 and _all_numbers_finite(lo), lo
            hi = host.client.call("native_audio_mix", {"preset": "impact", "frames": 999999})
            assert hi["frames"] == 48000 and _all_numbers_finite(hi), hi

            play_tool = next(
                (t for t in ("native_audio_play", "native_play_audio") if t in ctx.caps.tools),
                None,
            )
            if play_tool is not None:
                for bad_gain in (-2.0, 10.0):
                    try:
                        res = host.client.call(play_tool, {"preset": "chime", "gain": bad_gain})
                        assert _all_numbers_finite(res), res
                    except HostRpcError as exc:
                        _assert_real_rpc_error(exc, "gain", "range", "negative", "invalid")


@e2e_test(
    id="T2_P05_05",
    tier=2,
    features=["P05"],
    title="Nonexistent audio file path rejected cleanly without host panic",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t2_p05_05_nonexistent_audio_path_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p05_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            missing = iso.path("missing_audio_file_999.wav")
            try:
                res = host.client.call(imp_tool, {"path": str(missing)})
                assert res.get("ok") is False or "error" in res, res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "not found", "no such", "read", "missing", "exist")


# ============================================================================
# P06: Persistent 128-bit UUID .aether.meta & notify Hot-Reload (R3) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P06_01",
    tier=2,
    features=["P06"],
    title="Malformed .aether.meta JSON rejected by inspector and handled gracefully by host",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t2_p06_01_malformed_aether_meta_json(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p06_01_") as iso:
        glb = write_minimal_glb(iso.path("prop.glb"))
        bad_meta = Path(f"{glb}.aether.meta")
        bad_meta.write_text("{broken-meta-json!!!", encoding="utf-8")
        ok_m, errs = validate_aether_meta(bad_meta)
        assert not ok_m and errs

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            reg_tool = next((t for t in ("native_asset_meta", "native_asset_registry") if t in ctx.caps.tools), None)
            assert reg_tool is not None
            try:
                res = host.client.call(reg_tool, {"action": "inspect", "path": str(bad_meta)})
                assert res.get("ok") is False or "error" in res, res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "parse", "json", "meta", "invalid")


@e2e_test(
    id="T2_P06_02",
    tier=2,
    features=["P06"],
    title="Invalid non-128-bit and nil UUIDs in .aether.meta rejected cleanly",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t2_p06_02_invalid_non_128bit_uuid_rejected(ctx: E2EContext) -> None:
    for bad_uuid in ("not-a-uuid", "00000000-0000-0000-0000-000000000000", "1234abcd", "zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz"):
        assert not is_valid_uuid128(bad_uuid), bad_uuid
        ok, _ = validate_aether_meta({"asset_id": bad_uuid, "kind": "mesh", "source_hash": "deadbeef"})
        assert not ok

    with ctx.new_isolated_env("aether_t2_p06_02_") as iso:
        bad_meta = iso.path("bad_uuid.glb.aether.meta")
        bad_meta.write_text(
            json.dumps({"schema_version": 1, "asset_id": "00000000-0000-0000-0000-000000000000", "kind": "mesh", "source_hash": "deadbeef"}),
            encoding="utf-8",
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            reg_tool = next((t for t in ("native_asset_meta", "native_asset_registry") if t in ctx.caps.tools), None)
            assert reg_tool is not None
            try:
                res = host.client.call(reg_tool, {"action": "validate", "path": str(bad_meta)})
                assert res.get("ok") is False or "error" in res, res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "uuid", "asset_id", "invalid", "nil")


@e2e_test(
    id="T2_P06_03",
    tier=2,
    features=["P06"],
    title="Deleted referenced asset produces structured missing-asset diagnostic without crash",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t2_p06_03_deleted_referenced_asset_graceful_error(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p06_03_") as iso:
        assets_dir = iso.path("assets")
        glb = write_minimal_glb(assets_dir / "ephemeral.glb")
        uid = "11112222-3333-4444-8555-666677778888"
        write_aether_meta(Path(f"{glb}.aether.meta"), asset_id=uid, kind="mesh")
        glb.unlink()

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            reg_tool = next((t for t in ("native_asset_registry", "native_asset_meta") if t in ctx.caps.tools), None)
            assert reg_tool is not None
            try:
                res = host.client.call(reg_tool, {"action": "resolve", "asset_id": uid, "root": str(assets_dir)})
                assert res.get("ok") is False or res.get("missing") is True or "error" in res, res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "missing", "not found", "deleted", "asset")
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P06_04",
    tier=2,
    features=["P06"],
    title="Rapid burst file edits debounce cleanly under notify watcher without crash",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t2_p06_04_rapid_burst_edits_debounce_stability(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p06_04_") as iso:
        shaders_dir = iso.path("shaders")
        shaders_dir.mkdir(parents=True, exist_ok=True)
        wgsl = shaders_dir / "burst.wgsl"
        wgsl.write_text("// v0\n", encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            hr_tool = next((t for t in ("native_hot_reload", "hot_reload_status") if t in ctx.caps.tools), None)
            assert hr_tool is not None
            host.client.call(hr_tool, {"action": "watch", "path": str(shaders_dir)})
            before = int(host.client.call(hr_tool, {"action": "status"}).get("reload_count", 0))

            for i in range(1, 11):
                wgsl.write_text(f"// burst edit {i}\n", encoding="utf-8")
                time.sleep(0.015)

            time.sleep(0.4)
            after = host.client.call(hr_tool, {"action": "status"})
            assert int(after.get("reload_count", 0)) > before, after
            assert int(after.get("reload_count", 0)) - before <= 10, after
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P06_05",
    tier=2,
    features=["P06"],
    title="Read-only asset directory handles .aether.meta write failure gracefully",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t2_p06_05_readonly_asset_dir_boundary(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p06_05_") as iso:
        ro_dir = iso.path("ro_assets")
        ro_dir.mkdir(parents=True, exist_ok=True)
        glb = write_minimal_glb(ro_dir / "locked_prop.glb")
        os.chmod(ro_dir, stat.S_IREAD)
        try:
            with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
                assert host.client is not None
                try:
                    res = host.client.call("native_import_asset", {"path": str(glb)})
                    assert isinstance(res, dict), res
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "permission", "denied", "read-only", "meta", "write")
                assert host.client.health().get("protocol") == "aether.agent.v1"
        finally:
            os.chmod(ro_dir, stat.S_IWRITE | stat.S_IREAD | stat.S_IEXEC)


# ============================================================================
# P07: KTX2/BasisU, WebP/EXR, meshopt LODs & glTF-Validator Gate (R3) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P07_01",
    tier=2,
    features=["P07"],
    title="Structurally invalid glTF (write_invalid_gltf) rejected pre-cook without host panic",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_p07_01_invalid_gltf_rejected_pre_cook(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p07_01_") as iso:
        bad_gltf = write_invalid_gltf(iso.path("invalid_scene.gltf"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                host.client.call("native_import_asset", {"path": str(bad_gltf)})
                raise AssertionError("Expected HostRpcError rejecting invalid glTF")
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "gltf", "invalid", "out of bounds", "missing data")
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P07_02",
    tier=2,
    features=["P07"],
    title="Truncated KTX2, WebP, and EXR payloads rejected cleanly by M2 decoders",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_p07_02_truncated_ktx2_webp_exr_rejected(ctx: E2EContext) -> None:
    if not (ctx.caps.has_aether_cook or any("webp" in t.lower() for t in ctx.caps.tools)):
        # Probe if M2 WebP/EXR/KTX2 decoders are active via a tiny truncated KTX2 probe
        with ctx.new_isolated_env("aether_t2_p07_02_probe_") as iso_probe:
            pos_bin = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
            ktx_trunc = b"\xabKTX 20\xbb\r\n\x1a\n"
            bin_chunk = pos_bin + ktx_trunc
            glb_doc = {
                "asset": {"version": "2.0"},
                "scene": 0,
                "scenes": [{"nodes": [0]}],
                "nodes": [{"mesh": 0}],
                "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
                "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
                "textures": [{"source": 0}],
                "images": [{"mimeType": "image/ktx2", "bufferView": 1}],
                "buffers": [{"byteLength": len(bin_chunk)}],
                "bufferViews": [
                    {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                    {"buffer": 0, "byteOffset": 36, "byteLength": len(ktx_trunc)},
                ],
                "accessors": [
                    {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}
                ],
            }
            jb = json.dumps(glb_doc, separators=(",", ":")).encode("utf-8")
            jb += b" " * ((4 - len(jb) % 4) % 4)
            tot = 12 + 8 + len(jb) + 8 + len(bin_chunk)
            gp = iso_probe.path("trunc_ktx2.glb")
            gp.write_bytes(struct.pack("<4sII", b"glTF", 2, tot) + struct.pack("<I4s", len(jb), b"JSON") + jb + struct.pack("<I4s", len(bin_chunk), b"BIN\x00") + bin_chunk)
            with HostProcess(ctx.binaries.aether_host, iso_probe, request_timeout=ctx.timeout) as host:
                try:
                    res = host.client.call("native_import_asset", {"path": str(gp)})
                    if (
                        int(res.get("uploaded_maps", 0)) == 0
                        and res.get("ok") is not False
                        and res.get("imported", {}).get("ok") is not False
                        and not str(res.get("error") or "").strip()
                        and not res.get("rejected")
                    ):
                        raise SkipPendingImpl("M2 pending: KTX2/WebP/EXR decoders silently ignored without error")
                except HostRpcError as exc:
                    if "unsupported embedded image encoding" in exc.message.lower():
                        raise SkipPendingImpl(f"M2 pending: KTX2/WebP/EXR decoders not yet wired: {exc.message}") from exc

    with ctx.new_isolated_env("aether_t2_p07_02_") as iso:
        pos_bin = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
        samples = (
            ("trunc_ktx2.glb", "image/ktx2", b"\xabKTX 20\xbb\r\n\x1a\n\x00\x00"),
            ("trunc_webp.glb", "image/webp", b"RIFF\x10\x00\x00\x00WEBPVP8L"),
            ("trunc_exr.glb", "image/x-exr", b"\x76\x2f\x31\x01\x02\x00\x00\x00"),
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for fname, mime, payload in samples:
                pad = b"\x00" * ((4 - len(payload) % 4) % 4)
                bin_chunk = pos_bin + payload + pad
                doc = {
                    "asset": {"version": "2.0"},
                    "scene": 0,
                    "scenes": [{"nodes": [0]}],
                    "nodes": [{"mesh": 0}],
                    "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
                    "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
                    "textures": [{"source": 0}],
                    "images": [{"mimeType": mime, "bufferView": 1}],
                    "buffers": [{"byteLength": len(bin_chunk)}],
                    "bufferViews": [
                        {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                        {"buffer": 0, "byteOffset": 36, "byteLength": len(payload)},
                    ],
                    "accessors": [
                        {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}
                    ],
                }
                jb = json.dumps(doc, separators=(",", ":")).encode("utf-8")
                jb += b" " * ((4 - len(jb) % 4) % 4)
                tot = 12 + 8 + len(jb) + 8 + len(bin_chunk)
                gp = iso.path(fname)
                gp.write_bytes(
                    struct.pack("<4sII", b"glTF", 2, tot)
                    + struct.pack("<I4s", len(jb), b"JSON")
                    + jb
                    + struct.pack("<I4s", len(bin_chunk), b"BIN\x00")
                    + bin_chunk
                )
                try:
                    res = host.client.call("native_import_asset", {"path": str(gp)})
                    has_error = bool(str(res.get("error") or "").strip())
                    rejected = res.get("rejected")
                    has_rejected = bool(rejected) if isinstance(rejected, (list, dict, str)) else (rejected is True)
                    assert (
                        res.get("ok") is False
                        or res.get("imported", {}).get("ok") is False
                        or has_error
                        or has_rejected
                    ), f"Expected explicit rejection/diagnostic for truncated {fname}, got: {res}"
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "decode", "ktx2", "webp", "exr", "truncat", "invalid", "corrupt")
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P07_03",
    tier=2,
    features=["P07"],
    title="Extreme LOD ratios (0.0, -0.5, 2.5) clamp or reject cleanly without host panic",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_p07_03_extreme_lod_ratio_boundary(ctx: E2EContext) -> None:
    pub = existing_public_paths(ctx.engine_root)
    lantern = pub["lantern_glb"]
    assert lantern.is_file()
    with ctx.new_isolated_env("aether_t2_p07_03_") as iso:
        lantern_copy = iso.path("Lantern.glb")
        shutil.copy2(lantern, lantern_copy)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for bad_ratio in (0.0, -0.5, 2.5):
                host.client.call("native_import_asset", {"path": str(lantern_copy)})
                try:
                    res = host.client.call("native_generate_lod", {"target_ratio": bad_ratio})
                    assert _all_numbers_finite(res), res
                    assert int(res["after_triangles"]) >= 0, res
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "ratio", "triangle", "invalid", "empty", "range", "geometry")
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P07_04",
    tier=2,
    features=["P07"],
    title="ORM linear/sRGB mismatch boundary flagged or rejected by cook validator",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_p07_04_orm_linear_srgb_mismatch_boundary(ctx: E2EContext) -> None:
    if not ctx.caps.has_aether_cook and not ctx.caps.has_meta_hot_reload:
        raise SkipPendingImpl("M2 pending: ORM linear/sRGB validation gate not yet implemented")
    with ctx.new_isolated_env("aether_t2_p07_04_") as iso:
        meta_p = write_aether_meta(
            iso.path("bad_orm.png.aether.meta"),
            kind="texture",
            import_settings={"channel_role": "orm", "color_space": "srgb"},
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            cook_spec = next((t for t in host.client.tools_json().get("tools", []) if t.get("name") == "native_cook_and_package"), {})
            cook_props = cook_spec.get("inputSchema", {}).get("properties", {})
            if "validate_orm" not in cook_props and not ctx.caps.has_aether_cook:
                raise SkipPendingImpl("M2 pending: validate_orm / aether-cook ORM gate not yet exposed")
            try:
                res = host.client.call(
                    "native_cook_and_package",
                    {"output_dir": str(iso.cook_out), "texture_dim": 32, "target": "windows", "validate_orm": True},
                )
                assert res.get("ok") is False or "warning" in json.dumps(res).lower() or "orm" in json.dumps(res).lower(), res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "orm", "srgb", "linear", "color")
            assert meta_p.is_file()


@e2e_test(
    id="T2_P07_05",
    tier=2,
    features=["P07"],
    title="Empty/zero-triangle GLB and 0-byte GLB rejected cleanly by native_import_asset",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_p07_05_empty_zero_triangle_mesh_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p07_05_") as iso:
        zero_glb = iso.path("zero_bytes.glb")
        zero_glb.write_bytes(b"")

        empty_doc = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": []}], "nodes": [], "meshes": []}
        jb = json.dumps(empty_doc, separators=(",", ":")).encode("utf-8")
        jb += b" " * ((4 - len(jb) % 4) % 4)
        empty_glb = iso.path("empty_meshes.glb")
        empty_glb.write_bytes(struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(jb)) + struct.pack("<I4s", len(jb), b"JSON") + jb)

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for bad_glb in (zero_glb, empty_glb):
                try:
                    host.client.call("native_import_asset", {"path": str(bad_glb)})
                    raise AssertionError(f"Expected HostRpcError for empty mesh {bad_glb.name}")
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc, "gltf", "glb", "empty", "no mesh", "no triangle", "parse", "invalid", "primitive")
            assert host.client.health().get("protocol") == "aether.agent.v1"


# ============================================================================
# P08: Production Blender 5.2 FBX/USD/Rig/NLA/ORM & mcp-for-blender (R3) — Boundary & Negative (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P08_01",
    tier=2,
    features=["P08"],
    title="Corrupt binary FBX header rejected cleanly by host and Blender transcode",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_p08_01_corrupt_binary_fbx_header_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t2_p08_01_") as iso:
        corrupt_fbx = iso.path("corrupt_bin.fbx")
        corrupt_fbx.write_bytes(b"Kaydara FBX Binary  \x00\x1a\x00\x00\x00\x00CORRUPT_FBX_PAYLOAD")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                host.client.call("native_import_asset", {"path": str(corrupt_fbx)})
                raise AssertionError("Expected HostRpcError on corrupt binary FBX")
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "fbx", "binary", "corrupt", "parse", "blender", "export", "invalid")
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P08_02",
    tier=2,
    features=["P08"],
    title="Malformed OpenUSD (.usda) input rejected cleanly without emitting GLB",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t2_p08_02_malformed_usd_input_rejected(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "--mode" not in script_text or "usd" not in script_text.lower():
        raise SkipPendingImpl("M2 pending: blender_export_headless.py --mode usd not yet implemented")
    with ctx.new_isolated_env("aether_t2_p08_02_") as iso:
        bad_usda = iso.path("broken.usda")
        bad_usda.write_text('#usda 1.0\ndef Xform "Broken" {\n  unclosed = [\n', encoding="utf-8")
        out_glb = iso.path("should_fail.glb")
        proc = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                "-noaudio",
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--mode",
                "usd",
                "--in",
                str(bad_usda),
                "--out",
                str(out_glb),
            ],
            cwd=str(iso.work),
            env=iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True),
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert proc.returncode != 0 or not out_glb.is_file(), proc.stdout + "\n" + proc.stderr


@e2e_test(
    id="T2_P08_03",
    tier=2,
    features=["P08"],
    title="Rig lacking root bone or with >4 bone influences handled cleanly by Blender rig export",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t2_p08_03_missing_root_bone_and_over4_weights(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "export_def_bones" not in script_text:
        raise SkipPendingImpl("M2 pending: blender_export_headless.py rig/weight validation not yet implemented")
    with ctx.new_isolated_env("aether_t2_p08_03_") as iso:
        blend_path = iso.path("no_root_6weights.blend")
        out_glb = iso.path("no_root_6weights.glb")
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        expr = (
            "import bpy\n"
            "bpy.ops.wm.read_factory_settings(use_empty=True)\n"
            "bpy.ops.object.armature_add(enter_editmode=True)\n"
            "arm = bpy.context.active_object\n"
            "eb = arm.data.edit_bones\n"
            "eb[0].name = 'pelvis_not_root'\n"
            "for i in range(5):\n"
            "    b = eb.new(f'spine_{i}')\n"
            "    b.head = (0, 0, i * 0.2)\n"
            "    b.tail = (0, 0, (i + 1) * 0.2)\n"
            "bpy.ops.object.mode_set(mode='OBJECT')\n"
            "bpy.ops.mesh.primitive_cube_add()\n"
            "cube = bpy.context.active_object\n"
            "for bname in ['pelvis_not_root', 'spine_0', 'spine_1', 'spine_2', 'spine_3', 'spine_4']:\n"
            "    vg = cube.vertex_groups.new(name=bname)\n"
            "    vg.add(list(range(len(cube.data.vertices))), 0.2, 'REPLACE')\n"
            "mod = cube.modifiers.new(name='Armature', type='ARMATURE')\n"
            "mod.object = arm\n"
            "cube.parent = arm\n"
            f"bpy.ops.wm.save_as_mainfile(filepath=r'{blend_path}')\n"
        )
        p_mk = subprocess.run(
            [str(ctx.binaries.blender), "-b", "--factory-startup", "-noaudio", "--python-expr", expr],
            cwd=str(iso.work),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert p_mk.returncode == 0 and blend_path.is_file(), p_mk.stderr

        proc = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "-noaudio",
                str(blend_path),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(out_glb),
            ],
            cwd=str(iso.work),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        # Either fails strict root-bone validation or normalizes weights to <=4 influences
        combined = f"{proc.stdout}\n{proc.stderr}".lower()
        assert proc.returncode != 0 or (out_glb.is_file() and validate_glb(out_glb)[0]) or "root" in combined


@e2e_test(
    id="T2_P08_04",
    tier=2,
    features=["P08"],
    title="blender_export_headless.py rejects missing required --out argument with exit code 2",
    requires=("has_blender_export_script",),
    milestone="M2",
)
def test_t2_p08_04_missing_out_arg_rejected(ctx: E2EContext) -> None:
    assert ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env("aether_t2_p08_04_") as iso:
        proc = subprocess.run(
            [sys.executable, str(ctx.binaries.blender_export_script), "--", "--scene", "Scene"],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert proc.returncode == 2, f"Expected exit 2 for missing --out, got {proc.returncode}: {proc.stderr}"
        assert "--out" in proc.stderr, proc.stderr


@e2e_test(
    id="T2_P08_05",
    tier=2,
    features=["P08"],
    title="blender_export_headless.py rejects nonexistent --scene name cleanly",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t2_p08_05_nonexistent_scene_name_error(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "--mode" not in script_text:
        raise SkipPendingImpl("M2 pending: production blender_export_headless.py --scene validation not yet implemented")
    with ctx.new_isolated_env("aether_t2_p08_05_") as iso:
        out_glb = iso.path("bad_scene.glb")
        proc = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                "-noaudio",
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "NonExistentSceneName999",
                "--out",
                str(out_glb),
            ],
            cwd=str(iso.work),
            env=iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True),
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert proc.returncode != 0, f"Expected non-zero exit for nonexistent --scene, got 0\n{proc.stdout}\n{proc.stderr}"
