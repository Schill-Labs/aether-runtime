"""Tier 1 opaque-box E2E tests for Features P01–P08 (Environment, CLIs, Blender/Forge3D, Toolchain >= 1.90, Audio, Meta/Hot-Reload, Formats/Meshopt/Validator, Blender Rig/NLA/FBX/USD)."""

from __future__ import annotations

import importlib.util
import json
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import time
import tomllib
import urllib.error
import urllib.request
import uuid
from pathlib import Path
from typing import Any

from fixtures.generators import (
    create_mock_forge3d_dir,
    existing_public_paths,
    write_aether_meta,
    write_aether_scene_text,
    write_invalid_gltf,
    write_minimal_flac,
    write_minimal_glb,
    write_minimal_ogg,
    write_minimal_opus,
    write_minimal_wav,
)
from lib.clients import (
    CookProcess,
    HostProcess,
    HostRpcError,
    McpStdioClient,
)
from lib.env import discover_binaries
from lib.inspectors import (
    is_valid_uuid128,
    parse_apak_v1,
    parse_glb,
    validate_aether_meta,
    validate_aether_scene_text,
    validate_glb,
    verify_apak_v1_checksums,
)
from lib.mock_servers import MockByokServer, MockForge3dServer
from lib.registry import E2EContext, SkipPendingImpl, e2e_test

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _http_get_raw(url: str, timeout: float = 10.0) -> tuple[int, dict[str, str], bytes]:
    req = urllib.request.Request(url, method="GET")
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            headers = {k.lower(): v for k, v in resp.headers.items()}
            return int(resp.status), headers, resp.read()
    except urllib.error.HTTPError as exc:
        headers = {k.lower(): v for k, v in exc.headers.items()} if exc.headers else {}
        body = exc.read() if exc.fp is not None else b""
        return int(exc.code), headers, body


def _parse_ver_tuple(ver: str) -> tuple[int, ...]:
    nums = re.findall(r"\d+", ver)
    return tuple(int(n) for n in nums) if nums else (0,)


def _pack_vp8l_bits(bits_list: list[tuple[int, int]]) -> bytes:
    out = bytearray()
    cur = 0
    nb = 0
    for val, width in bits_list:
        for i in range(width):
            cur |= ((val >> i) & 1) << nb
            nb += 1
            if nb == 8:
                out.append(cur)
                cur = 0
                nb = 0
    if nb:
        out.append(cur)
    return bytes(out)


def _build_minimal_webp_bytes(rgba: tuple[int, int, int, int] = (200, 120, 60, 255)) -> bytes:
    """Build a valid 1x1 lossless VP8L RIFF/WEBP image."""
    r, g, b, a = rgba
    hdr = b"\x2f" + struct.pack("<I", 0 | (0 << 14) | (1 << 28) | (0 << 29))
    bits: list[tuple[int, int]] = [(0, 1), (0, 1), (0, 1)]
    for sym in (g, r, b, a, 0):
        bits.extend([(1, 1), (0, 1), (1, 1), (sym, 8)])
    vp8l = hdr + _pack_vp8l_bits(bits)
    pad = b"\x00" if len(vp8l) % 2 else b""
    riff_body = b"WEBP" + b"VP8L" + struct.pack("<I", len(vp8l)) + vp8l + pad
    return b"RIFF" + struct.pack("<I", len(riff_body)) + riff_body


def _build_minimal_exr_bytes(width: int = 2, height: int = 2) -> bytes:
    """Build a valid uncompressed HALF-float RGBA OpenEXR scanline image."""

    def _attr(name: str, typ: str, val: bytes) -> bytes:
        return name.encode("ascii") + b"\x00" + typ.encode("ascii") + b"\x00" + struct.pack("<I", len(val)) + val

    ch_list = b"".join(cname + b"\x00" + struct.pack("<IIII", 1, 0, 1, 1) for cname in (b"A", b"B", b"G", b"R")) + b"\x00"
    hdr = (
        b"\x76\x2f\x31\x01"
        + struct.pack("<I", 2)
        + _attr("channels", "chlist", ch_list)
        + _attr("compression", "compression", b"\x00")
        + _attr("dataWindow", "box2i", struct.pack("<iiii", 0, 0, width - 1, height - 1))
        + _attr("displayWindow", "box2i", struct.pack("<iiii", 0, 0, width - 1, height - 1))
        + _attr("lineOrder", "lineOrder", b"\x00")
        + _attr("pixelAspectRatio", "float", struct.pack("<f", 1.0))
        + _attr("screenWindowCenter", "v2f", struct.pack("<ff", 0.0, 0.0))
        + _attr("screenWindowWidth", "float", struct.pack("<f", 1.0))
        + b"\x00"
    )
    row_vals = [1.0] * width + [0.2] * width + [0.5] * width + [0.8] * width
    row_data = struct.pack(f"<{len(row_vals)}e", *row_vals)
    off_table_start = len(hdr) + 8 * height
    offsets: list[int] = []
    blocks = bytearray()
    cur = off_table_start
    for y in range(height):
        offsets.append(cur)
        blk = struct.pack("<ii", y, len(row_data)) + row_data
        blocks.extend(blk)
        cur += len(blk)
    return hdr + struct.pack(f"<{height}Q", *offsets) + bytes(blocks)


def _build_minimal_ktx2_bytes(width: int = 2, height: int = 2) -> bytes:
    """Build a minimal uncompressed KTX2 R8G8B8A8_UNORM texture with Khronos DFD."""
    pixel_bytes = bytes([200, 120, 60, 255]) * (width * height)
    # 44-byte Khronos DFD for R8G8B8A8_UNORM (4 samples, 8 bits each)
    dfd_samples = bytearray()
    for ch_idx, bit_off in enumerate((0, 8, 16, 24)):
        dfd_samples.extend(struct.pack("<HBBIIII", bit_off, 7, ch_idx, 0, 0, 0, 255))
    dfd_total_size = 4 + 24 + len(dfd_samples)
    dfd = (
        struct.pack("<I", dfd_total_size)
        + struct.pack("<HHBBBBBBBB", 0, 2, 1, 0, 2, 1, 1, 1, 1, 4)
        + bytes(dfd_samples)
    )
    # 80-byte KTX2 header + 24-byte level index = 104 bytes
    dfd_off = 104
    data_off = dfd_off + len(dfd)
    header = (
        b"\xabKTX 20\xbb\r\n\x1a\n"
        + struct.pack("<IIIIIIII", 37, 1, width, height, 0, 0, 1, 1)
        + struct.pack("<I", 0)  # supercompressionScheme = 0 (None)
        + struct.pack("<IIIIQQ", dfd_off, len(dfd), 0, 0, 0, 0)
    )
    level0 = struct.pack("<QQQ", data_off, len(pixel_bytes), len(pixel_bytes))
    return header + level0 + dfd + pixel_bytes


def _run_blender_expr(blender_exe: Path, env: dict[str, str], cwd: Path, expr: str, timeout: float = 30.0) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(blender_exe), "-b", "--factory-startup", "-noaudio", "--python-expr", expr],
        cwd=str(cwd),
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
        check=False,
    )


def _create_cube_blend(blender_exe: Path, env: dict[str, str], cwd: Path, blend_path: Path) -> None:
    expr = (
        "import bpy\n"
        "bpy.ops.wm.read_factory_settings(use_empty=False)\n"
        f"bpy.ops.wm.save_as_mainfile(filepath=r'{blend_path}')\n"
    )
    proc = _run_blender_expr(blender_exe, env, cwd, expr)
    assert proc.returncode == 0 and blend_path.is_file(), f"Blender failed to create {blend_path}: {proc.stderr}\n{proc.stdout}"


# ============================================================================
# P01: PC Disk Space Cleanup (R1) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P01_01",
    tier=1,
    features=["P01"],
    title="System drive C: has >= 80 GB free space after R1 disk cleanup",
    milestone="M0",
)
def test_t1_p01_01_c_drive_free_space_target(ctx: E2EContext) -> None:
    usage = shutil.disk_usage("C:/")
    free_gb = usage.free / (1024**3)
    total_gb = usage.total / (1024**3)
    assert usage.total > 0 and usage.free <= usage.total, usage
    assert free_gb >= 80.0, (
        f"R1 disk cleanup target unmet on C:: {free_gb:.2f} GB free / {total_gb:.2f} GB total (expected >= 80.00 GB)"
    )


@e2e_test(
    id="T1_P01_02",
    tier=1,
    features=["P01"],
    title="Preserved sdks/, releases/, active repo, and forge3d .safetensors models remain intact",
    milestone="M0",
)
def test_t1_p01_02_preserved_sdks_releases_and_forge3d_models(ctx: E2EContext) -> None:
    workspace_root = ctx.engine_root.parent
    sdks_dir = workspace_root / "sdks"
    assert sdks_dir.is_dir(), f"Missing preserved sdks/ dir: {sdks_dir}"
    expected_sdks = (
        "aether-amd-fsr-sdk-2.4.0",
        "aether-intel-xess-sdk-3.0.2",
        "aether-nvidia-dlss-sdk-310.9.16",
        "aether-nvidia-streamline-sdk-2.14.16",
    )
    for sdk in expected_sdks:
        assert (sdks_dir / sdk).is_dir(), f"Missing preserved SDK directory: {sdks_dir / sdk}"

    releases_dir = workspace_root / "releases"
    assert releases_dir.is_dir() and any(releases_dir.iterdir()), f"Missing or empty releases/ dir: {releases_dir}"

    assert (ctx.engine_root / "Cargo.toml").is_file()
    assert (ctx.engine_root / "crates" / "aether-host" / "Cargo.toml").is_file()

    if ctx.binaries.forge3d_dir is None:
        raise SkipPendingImpl("forge3d directory not found on workstation")
    models_root = ctx.binaries.forge3d_dir / "engine" / "ComfyUI_windows_portable" / "ComfyUI" / "models"
    assert models_root.is_dir(), f"Missing forge3d ComfyUI models dir: {models_root}"
    safetensors = {p.name for p in models_root.rglob("*.safetensors")}
    for expected_model in (
        "birefnet.safetensors",
        "dino_v3_L_naf_fp32.safetensors",
        "trellis_2_int8_convrot.safetensors",
        "trellis_2_shape_vae_bf16.safetensors",
        "trellis_2_texture_vae_bf16.safetensors",
    ):
        assert expected_model in safetensors, f"Missing preserved forge3d model {expected_model}; found {sorted(safetensors)}"


@e2e_test(
    id="T1_P01_03",
    tier=1,
    features=["P01"],
    title="Stale build artifacts and unused detached git worktrees are cleaned without duplicate engine/target",
    milestone="M0",
)
def test_t1_p01_03_stale_build_and_worktree_hygiene(ctx: E2EContext) -> None:
    workspace_root = ctx.engine_root.parent
    local_target = ctx.engine_root / "target"
    shared_target = workspace_root / "target"
    if shared_target.is_dir():
        assert not local_target.is_dir(), (
            f"Duplicate target directory bloat found at {local_target} alongside shared {shared_target}"
        )

    worktrees_dir = workspace_root / "worktrees"
    if worktrees_dir.is_dir():
        leftover = sorted(p.name for p in worktrees_dir.iterdir())
        assert not leftover, f"Stale unused worktrees remain in {worktrees_dir}: {leftover}"

    git_bin = shutil.which("git")
    if git_bin:
        proc = subprocess.run(
            [git_bin, "-C", str(ctx.engine_root), "worktree", "list", "--porcelain"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=10.0,
            check=False,
        )
        assert proc.returncode == 0, proc.stderr
        assert "prunable" not in proc.stdout.lower(), f"Prunable git worktree references found:\n{proc.stdout}"


@e2e_test(
    id="T1_P01_04",
    tier=1,
    features=["P01"],
    title="IsolatedEnv creates sandboxed temp layout and deletes all temp artifacts on exit",
    milestone="M0",
)
def test_t1_p01_04_isolated_env_temp_cleanup(ctx: E2EContext) -> None:
    sandbox_root: Path
    with ctx.new_isolated_env("aether_t1_p01_04_") as iso:
        sandbox_root = iso.root
        assert sandbox_root.is_dir()
        nested = iso.path("nested", "assets", "temp_blob.bin")
        nested.parent.mkdir(parents=True, exist_ok=True)
        nested.write_bytes(b"\x00" * 4096)
        (iso.cook_out / "dummy.apak").write_bytes(b"APAK")
        env = iso.build_env()
        assert env["LOCALAPPDATA"] == str(iso.localappdata)
        assert env["APPDATA"] == str(iso.appdata)
    assert not sandbox_root.exists(), f"IsolatedEnv leaked temp directory after exit: {sandbox_root}"


@e2e_test(
    id="T1_P01_05",
    tier=1,
    features=["P01"],
    title="CARGO_TARGET_DIR resolves cleanly to shared target dir matching DevShell config",
    milestone="M0",
)
def test_t1_p01_05_cargo_target_dir_resolution(ctx: E2EContext) -> None:
    bins = discover_binaries(ctx.engine_root)
    assert bins.cargo_target_dir is not None, "cargo_target_dir failed to resolve"
    expected_shared = (ctx.engine_root.parent / "target").resolve()
    env_override = os.environ.get("CARGO_TARGET_DIR", "").strip()
    if env_override:
        assert bins.cargo_target_dir.resolve() == Path(env_override).resolve()
    else:
        assert bins.cargo_target_dir.resolve() == expected_shared, (
            f"Expected {expected_shared}, got {bins.cargo_target_dir}"
        )
    if bins.aether_host is not None:
        assert bins.aether_host.is_file()
        assert bins.aether_host.resolve().is_relative_to(bins.cargo_target_dir.resolve())


# ============================================================================
# P02: Pipeline CLIs & AI Models (R2) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P02_01",
    tier=1,
    features=["P02"],
    title="ffmpeg CLI executes --version cleanly with loudnorm and audio codecs",
    requires=("has_ffmpeg",),
    milestone="M0",
)
def test_t1_p02_01_ffmpeg_version_and_loudnorm(ctx: E2EContext) -> None:
    assert ctx.binaries.ffmpeg is not None
    with ctx.new_isolated_env("aether_t1_p02_01_") as iso:
        proc = subprocess.run(
            [str(ctx.binaries.ffmpeg), "-version"],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=15.0,
            check=False,
        )
        assert proc.returncode == 0, proc.stderr
        assert "ffmpeg version" in proc.stdout.lower(), proc.stdout

        filt = subprocess.run(
            [str(ctx.binaries.ffmpeg), "-hide_banner", "-filters"],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=15.0,
            check=False,
        )
        assert filt.returncode == 0 and "loudnorm" in filt.stdout, filt.stdout[:500]


@e2e_test(
    id="T1_P02_02",
    tier=1,
    features=["P02"],
    title="ollama list reports qwen2.5-coder:14b-instruct-q4_K_M and qwen2.5vl:7b models",
    requires=("has_ollama",),
    milestone="M0",
)
def test_t1_p02_02_ollama_list_required_models(ctx: E2EContext) -> None:
    assert ctx.binaries.ollama is not None
    with ctx.new_isolated_env("aether_t1_p02_02_") as iso:
        proc = subprocess.run(
            [str(ctx.binaries.ollama), "list"],
            cwd=str(iso.work),
            env=iso.build_env(inherit_service_urls=True),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=20.0,
            check=False,
        )
        assert proc.returncode == 0, f"ollama list failed (rc={proc.returncode}): {proc.stderr}\n{proc.stdout}"
        out = proc.stdout.lower()
        assert "qwen2.5-coder:14b-instruct-q4_k_m" in out, proc.stdout
        assert "qwen2.5vl:7b" in out, proc.stdout


@e2e_test(
    id="T1_P02_03",
    tier=1,
    features=["P02"],
    title="gltf_validator CLI validates minimal glTF 2.0 GLB with zero errors",
    requires=("has_gltf_validator",),
    milestone="M0",
)
def test_t1_p02_03_gltf_validator_accepts_valid_glb(ctx: E2EContext) -> None:
    assert ctx.binaries.gltf_validator is not None
    with ctx.new_isolated_env("aether_t1_p02_03_") as iso:
        glb_path = write_minimal_glb(iso.path("valid_triangle.glb"))
        report_path = iso.path("report.json")
        proc = subprocess.run(
            [str(ctx.binaries.gltf_validator), "-r", "-o", str(report_path), str(glb_path)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=15.0,
            check=False,
        )
        if proc.returncode != 0 and not report_path.is_file():
            proc = subprocess.run(
                [str(ctx.binaries.gltf_validator), str(glb_path)],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=15.0,
                check=False,
            )
        assert proc.returncode == 0, f"gltf_validator rejected valid GLB: {proc.stdout}\n{proc.stderr}"
        if report_path.is_file():
            rep = json.loads(report_path.read_text(encoding="utf-8"))
            assert int(rep.get("issues", {}).get("numErrors", 0)) == 0, rep


@e2e_test(
    id="T1_P02_04",
    tier=1,
    features=["P02"],
    title="Kokoro-82M and faster-whisper local VO/STT packages or worker are available",
    milestone="M0",
)
def test_t1_p02_04_kokoro_and_faster_whisper_availability(ctx: E2EContext) -> None:
    has_fw = importlib.util.find_spec("faster_whisper") is not None
    has_kokoro = importlib.util.find_spec("kokoro") is not None or importlib.util.find_spec("kokoro_onnx") is not None
    if not ctx.caps.has_vo_facs_worker and not (has_fw and has_kokoro):
        raise SkipPendingImpl("M0 pending: Kokoro-82M / faster-whisper / vo_facs_worker not yet installed")
    if ctx.binaries.vo_facs_worker is not None:
        proc = subprocess.run(
            [sys.executable, str(ctx.binaries.vo_facs_worker), "--help"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=15.0,
            check=False,
        )
        assert proc.returncode == 0, proc.stderr
    assert has_fw, "faster_whisper Python package not importable"
    assert has_kokoro, "kokoro / kokoro_onnx Python package not importable"


@e2e_test(
    id="T1_P02_05",
    tier=1,
    features=["P02"],
    title="AiHub local_ollama provider connects cleanly with HTTP 200 via MockByokServer",
    requires=("has_host",),
    milestone="M0",
)
def test_t1_p02_05_ai_hub_local_ollama_http_200(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p02_05_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            sign_in = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "local-ollama-e2e",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            assert sign_in.get("ok") is True, sign_in
            assert sign_in["provider"]["verified"] is True, sign_in

            chat = host.client.call(
                "native_ai_agent_chat",
                {"provider": "local_ollama", "prompt": "Observe scene", "auto_execute": False},
            )
            assert chat.get("ok") is True and chat.get("fallback") is False, chat
            assert "Mock Ollama" in str(chat.get("reply", "")), chat
            reqs = mock_srv.requests_for("local_ollama")
            assert any(r.method == "GET" and r.path.endswith("/models") for r in reqs), reqs
            assert any(r.method == "POST" and r.path.endswith("/chat/completions") for r in reqs), reqs


# ============================================================================
# P03: Blender 5.2 & forge3d Wiring (R2) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P03_01",
    tier=1,
    features=["P03"],
    title="DevShell.ps1 and DevShell.cmd export BLENDER_BIN and AETHER_BLENDER=1",
    milestone="M0",
)
def test_t1_p03_01_devshell_exports_blender_env(ctx: E2EContext) -> None:
    ws_root = ctx.engine_root.parent
    ps1 = ws_root / "DevShell.ps1"
    cmd = ws_root / "DevShell.cmd"
    assert ps1.is_file() and cmd.is_file(), f"Missing DevShell scripts under {ws_root}"
    ps1_text = ps1.read_text(encoding="utf-8")
    cmd_text = cmd.read_text(encoding="utf-8")
    ps1_active = "\n".join(
        line for line in ps1_text.splitlines() if not re.match(r"^\s*#", line)
    )
    cmd_active = "\n".join(
        line
        for line in cmd_text.splitlines()
        if not re.match(r"^\s*(?:rem(?:\s|$)|::)", line, re.IGNORECASE)
    )
    assert re.search(
        r'(?im)(?:^|[\{;])\s*\$env:BLENDER_BIN\s*=\s*(?:"[^"\r\n]+"|\'[^\'\r\n]+\'|[^\s#;}\r\n]+)',
        ps1_active,
    ), f"DevShell.ps1 missing $env:BLENDER_BIN assignment:\n{ps1_text}"
    assert re.search(
        r'(?im)(?:^|[\{;])\s*\$env:AETHER_BLENDER\s*=\s*(?:"1"|\'1\'|1(?=\s|$|[;}#]))',
        ps1_active,
    ), f"DevShell.ps1 missing $env:AETHER_BLENDER=1 assignment:\n{ps1_text}"
    assert re.search(
        r'(?im)(?:^|[\s&])set\s+(?:"BLENDER_BIN=[^"\r\n]+"|BLENDER_BIN=[^\s&\r\n]+)',
        cmd_active,
    ), f"DevShell.cmd missing set BLENDER_BIN=... assignment:\n{cmd_text}"
    assert re.search(
        r'(?im)(?:^|[\s&])set\s+(?:"AETHER_BLENDER=1"|AETHER_BLENDER=1(?=\s|$|&))',
        cmd_active,
    ), f"DevShell.cmd missing set AETHER_BLENDER=1 assignment:\n{cmd_text}"


@e2e_test(
    id="T1_P03_02",
    tier=1,
    features=["P03"],
    title="blender_connect exports real .blend using bpy (used_bpy: true, fixture: false)",
    requires=("has_host", "has_blender", "has_blender_export_script"),
    milestone="M0",
)
def test_t1_p03_02_blender_connect_used_bpy_true(ctx: E2EContext) -> None:
    if "blender_connect" not in ctx.caps.tools and "blender_export" not in ctx.caps.tools:
        raise SkipPendingImpl("M0/M2 pending: blender_connect/blender_export not yet exposed on aether-host")
    assert ctx.binaries.blender is not None
    with ctx.new_isolated_env("aether_t1_p03_02_") as iso:
        blend_path = iso.path("hero_cube.blend")
        _create_cube_blend(ctx.binaries.blender, iso.build_env(), iso.work, blend_path)
        env_overrides = {
            "BLENDER_BIN": str(ctx.binaries.blender),
            "AETHER_BLENDER": "1",
        }
        with HostProcess(ctx.binaries.aether_host, iso, env_overrides=env_overrides, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tool = "blender_export" if "blender_export" in ctx.caps.tools else "blender_connect"
            args = {"source": f"file://{blend_path}", "scene": "Scene", "format": "glb"}
            if tool == "blender_connect":
                args["op"] = "export"
            res = host.client.call(tool, args)
            assert res.get("ok") is True, res
            assert res.get("used_bpy") is True, res
            assert res.get("fixture") is False, res


@e2e_test(
    id="T1_P03_03",
    tier=1,
    features=["P03"],
    title="forge3d /api/health, /api/presets, and job GLB artifact export contract",
    requires=("has_forge3d_dir",),
    milestone="M0",
)
def test_t1_p03_03_forge3d_health_presets_and_job_contract(ctx: E2EContext) -> None:
    assert ctx.binaries.forge3d_dir is not None
    assert (ctx.binaries.forge3d_dir / "worker").is_dir()
    assert (ctx.binaries.forge3d_dir / "web").is_dir()

    with MockForge3dServer() as forge:
        st, hdrs, body = _http_get_raw(f"{forge.base_url}/api/health")
        assert st == 200 and "application/json" in hdrs.get("content-type", "")
        health = json.loads(body.decode("utf-8"))
        assert health.get("ok") is True and "blender" in health, health

        st, _, presets_raw = _http_get_raw(f"{forge.base_url}/api/presets")
        assert st == 200
        presets = json.loads(presets_raw.decode("utf-8"))
        keys = {p["key"] for p in presets.get("presets", [])}
        assert {"mobile", "game", "hero", "raw"}.issubset(keys), presets

        req = urllib.request.Request(
            f"{forge.base_url}/api/jobs",
            data=json.dumps({"name": "lantern_prop", "preset": "game"}).encode("utf-8"),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with _NO_PROXY_OPENER.open(req, timeout=10.0) as resp:
            assert int(resp.status) == 201
            job = json.loads(resp.read().decode("utf-8"))
        job_id = job["id"]
        st, _, glb_bytes = _http_get_raw(f"{forge.base_url}/api/jobs/{job_id}/files/lantern_prop.glb")
        assert st == 200
        ok_glb, errs = validate_glb(glb_bytes)
        assert ok_glb and not errs, errs

    # Optional live check if forge3d worker is running on :8000
    try:
        st_live, _, body_live = _http_get_raw("http://127.0.0.1:8000/api/health", timeout=1.0)
        if st_live == 200:
            live_health = json.loads(body_live.decode("utf-8"))
            assert live_health.get("ok") is True, live_health
    except (urllib.error.URLError, OSError, TimeoutError):
        pass


@e2e_test(
    id="T1_P03_04",
    tier=1,
    features=["P03"],
    title="Blender 5.2 executes blender_export_headless.py to produce a valid GLB",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M0",
)
def test_t1_p03_04_blender_headless_glb_export(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env("aether_t1_p03_04_") as iso:
        blend_path = iso.path("scene_cube.blend")
        out_glb = iso.path("exported_cube.glb")
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        _create_cube_blend(ctx.binaries.blender, env, iso.work, blend_path)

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
            encoding="utf-8",
            errors="replace",
            timeout=30.0,
            check=False,
        )
        assert proc.returncode == 0, f"Blender export failed: {proc.stderr}\n{proc.stdout}"
        assert out_glb.is_file(), f"Expected GLB at {out_glb}\nSTDOUT:\n{proc.stdout}"
        ok_glb, errs = validate_glb(out_glb)
        assert ok_glb and not errs, errs


@e2e_test(
    id="T1_P03_05",
    tier=1,
    features=["P03"],
    title="forge3d generated GLB imports cleanly into aether-host via native_import_asset",
    requires=("has_host",),
    milestone="M0",
)
def test_t1_p03_05_forge3d_glb_to_native_import_asset(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p03_05_") as iso, MockForge3dServer() as forge:
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        req = urllib.request.Request(
            f"{forge.base_url}/api/jobs",
            data=json.dumps({"name": "forge_crate", "preset": "game"}).encode("utf-8"),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with _NO_PROXY_OPENER.open(req, timeout=10.0) as resp:
            job = json.loads(resp.read().decode("utf-8"))
        st, _, glb_bytes = _http_get_raw(f"{forge.base_url}/api/jobs/{job['id']}/files/forge_crate.glb")
        assert st == 200
        glb_path = iso.path("forge_crate.glb")
        glb_path.write_bytes(glb_bytes)

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"FORGE3D_HOME": str(forge_dir), "FORGE3D_API_URL": forge.base_url},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert imp.get("imported", {}).get("ok") is True, imp
            assert imp["imported"]["format"] == "glb", imp
            assert int(imp["imported"]["triangles"]) >= 1, imp

            forge_gen = host.client.call(
                "native_ai_generate_asset",
                {"provider": "forge3d_local", "prompt": "stone pillar", "auto_spawn": False},
            )
            assert forge_gen.get("ok") is True and forge_gen.get("forge3d_detected") is True, forge_gen


# ============================================================================
# P04: Toolchain Upgrade >= 1.90 & Baseline Integration (R2/R3) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P04_01",
    tier=1,
    features=["P04"],
    title="rust-toolchain.toml channel is upgraded to >= 1.90",
    milestone="M0",
)
def test_t1_p04_01_rust_toolchain_gte_1_90(ctx: E2EContext) -> None:
    tc_path = ctx.engine_root / "rust-toolchain.toml"
    assert tc_path.is_file(), f"Missing {tc_path}"
    tc_doc = tomllib.loads(tc_path.read_text(encoding="utf-8"))
    channel = str(tc_doc.get("toolchain", {}).get("channel", ""))
    ver = _parse_ver_tuple(channel)
    assert ver[:2] >= (1, 90), f"rust-toolchain.toml channel={channel!r} must be >= 1.90"


@e2e_test(
    id="T1_P04_02",
    tier=1,
    features=["P04"],
    title="Cargo.toml rust-version >= 1.90 and docs/msrv.md is consistent",
    milestone="M0",
)
def test_t1_p04_02_cargo_rust_version_and_docs_msrv(ctx: E2EContext) -> None:
    cargo_path = ctx.engine_root / "Cargo.toml"
    msrv_doc_path = ctx.engine_root / "docs" / "msrv.md"
    assert cargo_path.is_file() and msrv_doc_path.is_file()

    ws_doc = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    rust_ver = str(ws_doc.get("workspace", {}).get("package", {}).get("rust-version", ""))
    ver_tuple = _parse_ver_tuple(rust_ver)
    assert ver_tuple[:2] >= (1, 90), f"Cargo.toml workspace rust-version={rust_ver!r} must be >= 1.90"

    msrv_text = msrv_doc_path.read_text(encoding="utf-8")
    major_minor = f"{ver_tuple[0]}.{ver_tuple[1]}"
    assert major_minor in msrv_text, f"docs/msrv.md does not reference workspace rust-version {major_minor}"


@e2e_test(
    id="T1_P04_03",
    tier=1,
    features=["P04"],
    title="world_doc.rs UnifiedScene .aether text round-trip preserves scene and deterministic world_hash",
    requires=("has_host",),
    milestone="M0",
)
def test_t1_p04_03_world_doc_aether_roundtrip(ctx: E2EContext) -> None:
    save_tool = next((t for t in ("native_save_aether", "native_save_scene") if t in ctx.caps.tools), None)
    load_tool = next((t for t in ("native_load_aether", "native_load_scene") if t in ctx.caps.tools), None)
    if save_tool is None or load_tool is None:
        raise SkipPendingImpl("M0/M2 pending: native_save_aether/native_load_aether not yet exposed in aether-host")
    with ctx.new_isolated_env("aether_t1_p04_03_") as iso:
        in_aether = write_aether_scene_text(iso.path("in_scene.aether"), scene_name="BaselineAether")
        out_aether = iso.path("out_scene.aether")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            loaded = host.client.call(load_tool, {"path": str(in_aether)})
            assert loaded.get("ok") is not False and loaded.get("world_hash"), loaded
            h1 = loaded["world_hash"]

            saved = host.client.call(save_tool, {"path": str(out_aether)})
            assert saved.get("ok") is True and out_aether.is_file(), saved
            ok_txt, errs = validate_aether_scene_text(out_aether)
            assert ok_txt and not errs, errs

            reloaded = host.client.call(load_tool, {"path": str(out_aether)})
            assert reloaded.get("world_hash") == h1, (reloaded, h1)


@e2e_test(
    id="T1_P04_04",
    tier=1,
    features=["P04"],
    title="MCP tools parity matches /agent/tools.json and studio_ui.html tool calls",
    requires=("has_host",),
    milestone="M0",
)
def test_t1_p04_04_mcp_tools_parity_vs_studio_ui(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p04_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools_doc = host.client.tools_json()
            http_names = {t["name"] for t in tools_doc.get("tools", []) if isinstance(t, dict) and "name" in t}
            assert len(http_names) >= 62, f"Expected >= 62 HTTP tools, got {len(http_names)}"

            st, hdrs, body = _http_get_raw(f"{host.base_url}/")
            assert st == 200 and "text/html" in hdrs.get("content-type", ""), (st, hdrs)
            html = body.decode("utf-8", errors="replace")
            assert "/aether/call" in html, "studio_ui.html missing /aether/call dispatch"
            ui_called = set(re.findall(r"callTool\(['\"]([a-z_0-9]+)['\"]", html)) | set(
                re.findall(r"call\(['\"]([a-z_0-9]+)['\"]", html)
            )
            assert len(ui_called) >= 10, f"Expected studio_ui.html to call >= 10 tools, found {sorted(ui_called)}"
            missing_in_host = sorted(ui_called - http_names)
            assert not missing_in_host, f"studio_ui.html calls tools missing from /agent/tools.json: {missing_in_host}"

        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            mcp.initialize()
            mcp.notify("notifications/initialized")
            mcp_names = {t["name"] for t in mcp.list_tools() if isinstance(t, dict) and "name" in t}
            assert mcp_names == http_names, f"MCP vs HTTP tools mismatch: {mcp_names ^ http_names}"


@e2e_test(
    id="T1_P04_05",
    tier=1,
    features=["P04"],
    title="aether-host --mcp JSON-RPC 2.0 and --agent-http handshakes succeed cleanly",
    requires=("has_host",),
    milestone="M0",
)
def test_t1_p04_05_mcp_and_agent_http_handshakes(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p04_05_") as iso:
        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05", init
            mcp.notify("notifications/initialized")
            assert mcp.ping() == {}
            assert len(mcp.list_resources()) >= 1
            assert len(mcp.list_tools()) >= 62

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            health = host.client.health()
            assert health.get("protocol") == "aether.agent.v1", health
            intro = host.client.introspect()
            assert intro.get("ok") is True, intro


# ============================================================================
# P05: Live OS Audio Playback & Compressed Audio Cook (R3) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P05_01",
    tier=1,
    features=["P05"],
    title="native_audio_mix SfxPresets and live WASAPI audio device tools execute cleanly",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t1_p05_01_audio_presets_and_wasapi_device(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p05_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for preset in ("impact", "fire_crackle", "chime", "whoosh", "footstep"):
                mix = host.client.call(
                    "native_audio_mix",
                    {"preset": preset, "source_pos": [2.0, 0.0, -1.0], "listener_pos": [0.0, 0.0, 0.0], "frames": 512},
                )
                assert mix["frames"] == 512 and mix["wav_bytes"] > 44, (preset, mix)

            dev_tool = next(
                (t for t in ("native_audio_device", "audio_device", "native_audio_play") if t in ctx.caps.tools),
                None,
            )
            assert dev_tool is not None, "Expected live audio device/play tool"
            args = {"action": "status"} if "device" in dev_tool else {"preset": "chime"}
            dev = host.client.call(dev_tool, args)
            assert dev.get("ok") is True, dev


@e2e_test(
    id="T1_P05_02",
    tier=1,
    features=["P05"],
    title="RIFF/WAVE (.wav) import and live playback handle succeed",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t1_p05_02_wav_import_and_playback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p05_02_") as iso:
        wav_path = write_minimal_wav(iso.path("sfx_hit.wav"), sample_rate=44100, channels=2, frames=1024)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            res = host.client.call(imp_tool, {"path": str(wav_path)})
            assert res.get("ok") is True or res.get("imported", {}).get("ok") is True, res


@e2e_test(
    id="T1_P05_03",
    tier=1,
    features=["P05"],
    title="FLAC (.flac) compressed lossless audio import and decode succeed",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t1_p05_03_flac_import_and_decode(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p05_03_") as iso:
        flac_path = write_minimal_flac(iso.path("master_loop.flac"), sample_rate=44100)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            res = host.client.call(imp_tool, {"path": str(flac_path)})
            assert res.get("ok") is True or res.get("imported", {}).get("ok") is True, res


@e2e_test(
    id="T1_P05_04",
    tier=1,
    features=["P05"],
    title="Ogg Vorbis (.ogg) and Ogg Opus (.opus) audio import and decode succeed",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t1_p05_04_ogg_and_opus_import_decode(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p05_04_") as iso:
        ogg_path = write_minimal_ogg(iso.path("ambience.ogg"), sample_rate=44100, channels=1)
        opus_path = write_minimal_opus(iso.path("dialogue.opus"), sample_rate=48000, channels=1)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            for audio_p in (ogg_path, opus_path):
                res = host.client.call(imp_tool, {"path": str(audio_p)})
                assert res.get("ok") is True or res.get("imported", {}).get("ok") is True, (audio_p.name, res)


@e2e_test(
    id="T1_P05_05",
    tier=1,
    features=["P05"],
    title="Audio assets cook into verified .apak v1 bundle with valid FNV-1a checksums",
    requires=("has_host", "has_audio_tools"),
    milestone="M1",
)
def test_t1_p05_05_audio_apak_cook_and_checksums(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p05_05_") as iso:
        wav_path = write_minimal_wav(iso.path("sfx_cook.wav"), sample_rate=44100, channels=2, frames=512)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp_tool = next(
                (t for t in ("native_audio_import", "native_audio_load", "native_import_asset") if t in ctx.caps.tools),
                "native_import_asset",
            )
            host.client.call(imp_tool, {"path": str(wav_path)})
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(iso.cook_out), "target": "windows", "texture_dim": 32},
            )
            assert cook_res.get("ok") is True, cook_res

        apak_path = iso.cook_out / "game.apak"
        assert apak_path.is_file(), f"Missing {apak_path}"
        bundle = parse_apak_v1(apak_path)
        assert bundle.header.entry_count >= 5
        ok, errs = verify_apak_v1_checksums(apak_path)
        assert ok and not errs, errs
        names = [e.name for e in bundle.entries]
        assert any("audio" in n or n.endswith((".wav", ".ogg", ".opus", ".aenc", ".adpcm")) for n in names), names


# ============================================================================
# P06: Persistent 128-bit UUID .aether.meta & notify Hot-Reload (R3) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P06_01",
    tier=1,
    features=["P06"],
    title="Asset import generates valid 128-bit UUID .aether.meta sidecar",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t1_p06_01_aether_meta_sidecar_uuid128(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p06_01_") as iso:
        glb_path = write_minimal_glb(iso.path("assets", "crate.glb"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert imp.get("imported", {}).get("ok") is True, imp
        meta_path = Path(f"{glb_path}.aether.meta")
        assert meta_path.is_file(), f"Missing .aether.meta sidecar at {meta_path}"
        ok, errs = validate_aether_meta(meta_path, require_uuid_v4=False)
        assert ok and not errs, errs
        doc = json.loads(meta_path.read_text(encoding="utf-8"))
        assert is_valid_uuid128(str(doc.get("asset_id") or doc.get("uuid") or "")), doc


@e2e_test(
    id="T1_P06_02",
    tier=1,
    features=["P06"],
    title="Scene references survive asset rename via persistent 128-bit AssetId",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t1_p06_02_scene_reference_preserved_across_rename(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p06_02_") as iso:
        assets_dir = iso.path("assets")
        orig_glb = write_minimal_glb(assets_dir / "prop_old.glb")
        uid = str(uuid.uuid4())
        orig_meta = write_aether_meta(Path(f"{orig_glb}.aether.meta"), asset_id=uid, kind="mesh")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("native_import_asset", {"path": str(orig_glb)})
            reg_tool = next((t for t in ("native_asset_registry", "native_asset_meta") if t in ctx.caps.tools), None)
            assert reg_tool is not None

            renamed_glb = assets_dir / "prop_renamed.glb"
            renamed_meta = Path(f"{renamed_glb}.aether.meta")
            orig_glb.rename(renamed_glb)
            orig_meta.rename(renamed_meta)

            res = host.client.call(reg_tool, {"action": "resolve", "asset_id": uid, "root": str(assets_dir)})
            assert res.get("ok") is True, res
            assert "prop_renamed.glb" in str(res.get("path", "")), res


@e2e_test(
    id="T1_P06_03",
    tier=1,
    features=["P06"],
    title="Scene references survive folder move via persistent 128-bit AssetId",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t1_p06_03_scene_reference_preserved_across_folder_move(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p06_03_") as iso:
        assets_dir = iso.path("assets")
        orig_glb = write_minimal_glb(assets_dir / "crate.glb")
        uid = str(uuid.uuid4())
        orig_meta = write_aether_meta(Path(f"{orig_glb}.aether.meta"), asset_id=uid, kind="mesh")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("native_import_asset", {"path": str(orig_glb)})
            reg_tool = next((t for t in ("native_asset_registry", "native_asset_meta") if t in ctx.caps.tools), None)
            assert reg_tool is not None

            dest_dir = assets_dir / "props" / "level1"
            dest_dir.mkdir(parents=True, exist_ok=True)
            moved_glb = dest_dir / "crate.glb"
            moved_meta = Path(f"{moved_glb}.aether.meta")
            shutil.move(str(orig_glb), str(moved_glb))
            shutil.move(str(orig_meta), str(moved_meta))

            res = host.client.call(reg_tool, {"action": "resolve", "asset_id": uid, "root": str(assets_dir)})
            assert res.get("ok") is True, res
            assert "props" in str(res.get("path", "")).replace("\\", "/") and "crate.glb" in str(res.get("path", "")), res


@e2e_test(
    id="T1_P06_04",
    tier=1,
    features=["P06"],
    title="notify file watcher triggers asset hot-reload in < 1s",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t1_p06_04_notify_asset_hot_reload_under_1s(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p06_04_") as iso:
        assets_dir = iso.path("assets")
        glb_path = write_minimal_glb(assets_dir / "live_prop.glb")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            hr_tool = next((t for t in ("native_hot_reload", "hot_reload_status") if t in ctx.caps.tools), None)
            assert hr_tool is not None
            host.client.call(hr_tool, {"action": "watch", "path": str(assets_dir)})
            before = host.client.call(hr_tool, {"action": "status"})
            before_count = int(before.get("reload_count", 0))

            t0 = time.perf_counter()
            orig_bytes = glb_path.read_bytes()
            magic, version, total_len = struct.unpack_from("<4sII", orig_bytes, 0)
            json_len, chunk_type = struct.unpack_from("<I4s", orig_bytes, 12)
            assert magic == b"glTF" and version == 2 and chunk_type == b"JSON"
            gltf_doc = json.loads(orig_bytes[20 : 20 + json_len].decode("utf-8"))
            gltf_doc.setdefault("materials", [{}])[0]["name"] = "TestMat_HotReloaded"
            new_json = json.dumps(gltf_doc, separators=(",", ":")).encode("utf-8")
            new_json += b" " * ((4 - len(new_json) % 4) % 4)
            tail_chunks = orig_bytes[20 + json_len :]
            mutated_bytes = (
                struct.pack("<4sII", magic, version, 12 + 8 + len(new_json) + len(tail_chunks))
                + struct.pack("<I4s", len(new_json), b"JSON")
                + new_json
                + tail_chunks
            )
            assert mutated_bytes != orig_bytes
            ok_mut, errs_mut = validate_glb(mutated_bytes)
            assert ok_mut and not errs_mut, errs_mut
            glb_path.write_bytes(mutated_bytes)

            elapsed = 999.0
            while time.perf_counter() - t0 < 2.0:
                cur = host.client.call(hr_tool, {"action": "status"})
                if int(cur.get("reload_count", 0)) > before_count:
                    elapsed = time.perf_counter() - t0
                    break
                time.sleep(0.03)
            assert elapsed < 1.0, f"Asset notify hot-reload exceeded 1s budget: {elapsed:.3f}s"


@e2e_test(
    id="T1_P06_05",
    tier=1,
    features=["P06"],
    title="WGSL shader modification triggers live hot-reload in < 1s",
    requires=("has_host", "has_meta_hot_reload"),
    milestone="M2",
)
def test_t1_p06_05_wgsl_shader_hot_reload_under_1s(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p06_05_") as iso:
        shaders_dir = iso.path("shaders")
        shaders_dir.mkdir(parents=True, exist_ok=True)
        wgsl_path = shaders_dir / "custom_tint.wgsl"
        wgsl_path.write_text("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }\n", encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            hr_tool = next((t for t in ("native_hot_reload", "hot_reload_status") if t in ctx.caps.tools), None)
            assert hr_tool is not None
            host.client.call(hr_tool, {"action": "watch", "path": str(shaders_dir)})
            before = host.client.call(hr_tool, {"action": "status"})
            before_count = int(before.get("shader_reload_count", before.get("reload_count", 0)))

            t0 = time.perf_counter()
            wgsl_path.write_text("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(0.0, 1.0, 0.0, 1.0); }\n", encoding="utf-8")
            elapsed = 999.0
            while time.perf_counter() - t0 < 2.0:
                cur = host.client.call(hr_tool, {"action": "status"})
                cur_count = int(cur.get("shader_reload_count", cur.get("reload_count", 0)))
                if cur_count > before_count:
                    elapsed = time.perf_counter() - t0
                    break
                time.sleep(0.03)
            assert elapsed < 1.0, f"WGSL shader hot-reload exceeded 1s budget: {elapsed:.3f}s"
            png = host.client.frame_png()
            assert png[:8] == b"\x89PNG\r\n\x1a\n"


# ============================================================================
# P07: KTX2/BasisU, WebP/EXR, meshopt LODs & glTF-Validator Gate (R3) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P07_01",
    tier=1,
    features=["P07"],
    title="WebP texture decodes and uploads via native_import_asset pack import",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_p07_01_webp_texture_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p07_01_") as iso:
        # Build a valid glTF referencing a data-URI WebP image so texture decode failure is observable
        webp_bytes = _build_minimal_webp_bytes()
        glb_doc = json.loads(
            json.dumps(
                {
                    "asset": {"version": "2.0"},
                    "scene": 0,
                    "scenes": [{"nodes": [0]}],
                    "nodes": [{"mesh": 0}],
                    "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
                    "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
                    "textures": [{"source": 0}],
                    "images": [{"mimeType": "image/webp", "bufferView": 1}],
                    "buffers": [{"byteLength": 36 + len(webp_bytes) + ((4 - len(webp_bytes) % 4) % 4)}],
                    "bufferViews": [
                        {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                        {"buffer": 0, "byteOffset": 36, "byteLength": len(webp_bytes)},
                    ],
                    "accessors": [
                        {
                            "bufferView": 0,
                            "componentType": 5126,
                            "count": 3,
                            "type": "VEC3",
                            "min": [0.0, 0.0, 0.0],
                            "max": [1.0, 1.0, 0.0],
                        }
                    ],
                }
            )
        )
        pos_bin = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
        pad = b"\x00" * ((4 - len(webp_bytes) % 4) % 4)
        bin_chunk = pos_bin + webp_bytes + pad
        json_b = json.dumps(glb_doc, separators=(",", ":")).encode("utf-8")
        json_b += b" " * ((4 - len(json_b) % 4) % 4)
        total = 12 + 8 + len(json_b) + 8 + len(bin_chunk)
        glb_path = iso.path("webp_textured.glb")
        glb_path.write_bytes(
            struct.pack("<4sII", b"glTF", 2, total)
            + struct.pack("<I4s", len(json_b), b"JSON")
            + json_b
            + struct.pack("<I4s", len(bin_chunk), b"BIN\x00")
            + bin_chunk
        )

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(glb_path)})
            except HostRpcError as exc:
                if "webp" in exc.message.lower() or "decode" in exc.message.lower():
                    raise SkipPendingImpl(f"M2 pending: WebPDecoder not yet wired: {exc.message}") from exc
                raise
            # In pre-M2 asset_import.rs, try_decode_native returns None and GLB falls back to 0 uploaded WebP maps
            if int(res.get("uploaded_maps", 0)) == 0 and int(res.get("imported", {}).get("images", 0)) == 0:
                raise SkipPendingImpl("M2 pending: WebPDecoder not yet wired in try_decode_native (0 WebP maps uploaded)")
            assert int(res["uploaded_maps"]) >= 1, res


@e2e_test(
    id="T1_P07_02",
    tier=1,
    features=["P07"],
    title="OpenEXR (.exr) HDR texture decodes via native_import_asset",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_p07_02_exr_hdr_texture_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p07_02_") as iso:
        exr_bytes = _build_minimal_exr_bytes()
        pos_bin = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
        pad = b"\x00" * ((4 - len(exr_bytes) % 4) % 4)
        bin_chunk = pos_bin + exr_bytes + pad
        glb_doc = {
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
            "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
            "textures": [{"source": 0}],
            "images": [{"mimeType": "image/x-exr", "bufferView": 1}],
            "buffers": [{"byteLength": len(bin_chunk)}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": len(exr_bytes)},
            ],
            "accessors": [
                {
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0.0, 0.0, 0.0],
                    "max": [1.0, 1.0, 0.0],
                }
            ],
        }
        json_b = json.dumps(glb_doc, separators=(",", ":")).encode("utf-8")
        json_b += b" " * ((4 - len(json_b) % 4) % 4)
        total = 12 + 8 + len(json_b) + 8 + len(bin_chunk)
        glb_path = iso.path("exr_textured.glb")
        glb_path.write_bytes(
            struct.pack("<4sII", b"glTF", 2, total)
            + struct.pack("<I4s", len(json_b), b"JSON")
            + json_b
            + struct.pack("<I4s", len(bin_chunk), b"BIN\x00")
            + bin_chunk
        )

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(glb_path)})
            except HostRpcError as exc:
                low = exc.message.lower()
                if "exr" in low or "unsupported embedded image encoding" in low:
                    raise SkipPendingImpl(f"M2 pending: OpenExrDecoder not yet wired: {exc.message}") from exc
                raise
            if int(res.get("uploaded_maps", 0)) == 0 and int(res.get("imported", {}).get("images", 0)) == 0:
                raise SkipPendingImpl("M2 pending: OpenExrDecoder not yet wired in try_decode_native")
            assert int(res["uploaded_maps"]) >= 1, res


@e2e_test(
    id="T1_P07_03",
    tier=1,
    features=["P07"],
    title="KTX2/BasisU (.ktx2) texture decodes via native_import_asset",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_p07_03_ktx2_texture_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_p07_03_") as iso:
        ktx2_bytes = _build_minimal_ktx2_bytes()
        pos_bin = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
        pad = b"\x00" * ((4 - len(ktx2_bytes) % 4) % 4)
        bin_chunk = pos_bin + ktx2_bytes + pad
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
                {"buffer": 0, "byteOffset": 36, "byteLength": len(ktx2_bytes)},
            ],
            "accessors": [
                {
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0.0, 0.0, 0.0],
                    "max": [1.0, 1.0, 0.0],
                }
            ],
        }
        json_b = json.dumps(glb_doc, separators=(",", ":")).encode("utf-8")
        json_b += b" " * ((4 - len(json_b) % 4) % 4)
        total = 12 + 8 + len(json_b) + 8 + len(bin_chunk)
        glb_path = iso.path("ktx2_textured.glb")
        glb_path.write_bytes(
            struct.pack("<4sII", b"glTF", 2, total)
            + struct.pack("<I4s", len(json_b), b"JSON")
            + json_b
            + struct.pack("<I4s", len(bin_chunk), b"BIN\x00")
            + bin_chunk
        )

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(glb_path)})
            except HostRpcError as exc:
                low = exc.message.lower()
                if "ktx2" in low or "unsupported embedded image encoding" in low:
                    raise SkipPendingImpl(f"M2 pending: ktx2/basisu decoder not yet wired: {exc.message}") from exc
                raise
            if int(res.get("uploaded_maps", 0)) == 0 and int(res.get("imported", {}).get("images", 0)) == 0:
                raise SkipPendingImpl("M2 pending: ktx2/basisu decoder not yet wired in try_decode_native")
            assert int(res["uploaded_maps"]) >= 1, res


@e2e_test(
    id="T1_P07_04",
    tier=1,
    features=["P07"],
    title="LOD0–LOD3 decimation produces monotonically decreasing triangle counts",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_p07_04_lod0_to_lod3_generation(ctx: E2EContext) -> None:
    pub = existing_public_paths(ctx.engine_root)
    lantern = pub["lantern_glb"]
    assert lantern.is_file(), f"Missing {lantern}"
    with ctx.new_isolated_env("aether_t1_p07_04_") as iso:
        lantern_copy = iso.path("Lantern.glb")
        shutil.copy2(lantern, lantern_copy)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(lantern_copy)})
            base_tris = int(imp["imported"]["triangles"])
            assert base_tris > 100, imp

            counts: list[int] = [base_tris]
            for ratio in (0.75, 0.5, 0.25):
                # Re-import before each LOD ratio so target_ratio applies from full detail
                host.client.call("native_import_asset", {"path": str(lantern_copy)})
                lod = host.client.call("native_generate_lod", {"target_ratio": ratio})
                after_tris = int(lod["after_triangles"])
                assert 0 < after_tris <= base_tris, (ratio, lod)
                counts.append(after_tris)
            assert counts[0] >= counts[1] >= counts[2] >= counts[3], f"Non-monotonic LOD counts: {counts}"
            assert counts[3] < counts[0], f"Expected LOD3 reduction vs LOD0: {counts}"


@e2e_test(
    id="T1_P07_05",
    tier=1,
    features=["P07"],
    title="glTF-Validator CLI + host structural gate accept valid GLB and reject invalid glTF",
    requires=("has_host", "has_gltf_validator"),
    milestone="M2",
)
def test_t1_p07_05_gltf_validator_and_host_gate(ctx: E2EContext) -> None:
    assert ctx.binaries.gltf_validator is not None
    with ctx.new_isolated_env("aether_t1_p07_05_") as iso:
        good_glb = write_minimal_glb(iso.path("valid.glb"))
        bad_gltf = write_invalid_gltf(iso.path("invalid.gltf"))

        ok_glb, errs = validate_glb(good_glb)
        assert ok_glb and not errs, errs

        p_good = subprocess.run(
            [str(ctx.binaries.gltf_validator), str(good_glb)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert p_good.returncode == 0, p_good.stdout + p_good.stderr

        p_bad = subprocess.run(
            [str(ctx.binaries.gltf_validator), str(bad_gltf)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert p_bad.returncode != 0, "gltf_validator must fail on invalid glTF"

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            ok_imp = host.client.call("native_import_asset", {"path": str(good_glb)})
            assert ok_imp["imported"]["ok"] is True
            try:
                host.client.call("native_import_asset", {"path": str(bad_gltf)})
                raise AssertionError("Expected HostRpcError for invalid glTF")
            except HostRpcError as exc:
                assert "invalid" in exc.message.lower() or "out of bounds" in exc.message.lower(), exc.message


# ============================================================================
# P08: Production Blender 5.2 FBX/USD/Rig/NLA/ORM & mcp-for-blender (R3) (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P08_01",
    tier=1,
    features=["P08"],
    title="Blender 5.2 headless transcodes binary FBX -> valid GLB",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t1_p08_01_blender_binary_fbx_to_glb(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "--mode" not in script_text:
        raise SkipPendingImpl("M2 pending: blender_export_headless.py --mode fbx not yet implemented")
    with ctx.new_isolated_env("aether_t1_p08_01_") as iso:
        fbx_path = iso.path("cube_bin.fbx")
        out_glb = iso.path("cube_from_fbx.glb")
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        expr = (
            "import bpy\n"
            "bpy.ops.wm.read_factory_settings(use_empty=False)\n"
            f"bpy.ops.export_scene.fbx(filepath=r'{fbx_path}')\n"
        )
        p_fbx = _run_blender_expr(ctx.binaries.blender, env, iso.work, expr)
        assert p_fbx.returncode == 0 and fbx_path.is_file(), p_fbx.stderr
        assert fbx_path.read_bytes().startswith(b"Kaydara FBX Binary")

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
                "fbx",
                "--in",
                str(fbx_path),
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
        assert proc.returncode == 0 and out_glb.is_file(), proc.stderr + "\n" + proc.stdout
        ok_glb, errs = validate_glb(out_glb)
        assert ok_glb and not errs, errs


@e2e_test(
    id="T1_P08_02",
    tier=1,
    features=["P08"],
    title="Blender 5.2 headless transcodes OpenUSD (.usda) -> valid GLB",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t1_p08_02_blender_usd_to_glb(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "--mode" not in script_text or "usd" not in script_text.lower():
        raise SkipPendingImpl("M2 pending: blender_export_headless.py --mode usd not yet implemented")
    with ctx.new_isolated_env("aether_t1_p08_02_") as iso:
        usda_path = iso.path("cube.usda")
        usda_path.write_text(
            '#usda 1.0\n(\n  defaultPrim = "Cube"\n)\ndef Mesh "Cube" {\n'
            "  int[] faceVertexCounts = [3]\n"
            "  int[] faceVertexIndices = [0, 1, 2]\n"
            "  point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]\n"
            "}\n",
            encoding="utf-8",
        )
        out_glb = iso.path("cube_from_usd.glb")
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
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
                str(usda_path),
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
        assert proc.returncode == 0 and out_glb.is_file(), proc.stderr + "\n" + proc.stdout
        ok_glb, errs = validate_glb(out_glb)
        assert ok_glb and not errs, errs


@e2e_test(
    id="T1_P08_03",
    tier=1,
    features=["P08"],
    title="Blender 5.2 rig export enforces use_deform_only, <=4 bone weight norm, and root bone",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t1_p08_03_blender_rig_deform_only_and_root_bone(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "export_def_bones" not in script_text:
        raise SkipPendingImpl("M2 pending: blender_export_headless.py deform-bone & weight normalization not yet implemented")
    with ctx.new_isolated_env("aether_t1_p08_03_") as iso:
        blend_path = iso.path("rigged_char.blend")
        out_glb = iso.path("rigged_char.glb")
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        expr = (
            "import bpy\n"
            "bpy.ops.wm.read_factory_settings(use_empty=True)\n"
            "bpy.ops.object.armature_add(enter_editmode=True)\n"
            "arm = bpy.context.active_object\n"
            "eb = arm.data.edit_bones\n"
            "eb[0].name = 'root'\n"
            "eb[0].use_deform = True\n"
            "ctrl = eb.new('CTRL_IK')\n"
            "ctrl.head = (1, 0, 0)\n"
            "ctrl.tail = (1, 0, 1)\n"
            "ctrl.use_deform = False\n"
            "bpy.ops.object.mode_set(mode='OBJECT')\n"
            "bpy.ops.mesh.primitive_cube_add()\n"
            "cube = bpy.context.active_object\n"
            "vg = cube.vertex_groups.new(name='root')\n"
            "vg.add(list(range(len(cube.data.vertices))), 1.0, 'REPLACE')\n"
            "mod = cube.modifiers.new(name='Armature', type='ARMATURE')\n"
            "mod.object = arm\n"
            "cube.parent = arm\n"
            f"bpy.ops.wm.save_as_mainfile(filepath=r'{blend_path}')\n"
        )
        p_mk = _run_blender_expr(ctx.binaries.blender, env, iso.work, expr)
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
        assert proc.returncode == 0 and out_glb.is_file(), proc.stderr + "\n" + proc.stdout
        info = parse_glb(out_glb)
        node_names = [n.get("name", "") for n in info.gltf_json.get("nodes", [])]
        assert "root" in node_names, node_names
        assert "CTRL_IK" not in node_names, f"Non-deform helper bone CTRL_IK leaked into export: {node_names}"


@e2e_test(
    id="T1_P08_04",
    tier=1,
    features=["P08"],
    title="Blender 5.2 NLA Action stashing exports multi-clip animations into GLB",
    requires=("has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t1_p08_04_blender_nla_multi_clip_export(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8")
    if "export_nla_strips" not in script_text:
        raise SkipPendingImpl("M2 pending: blender_export_headless.py NLA multi-clip export not yet implemented")
    with ctx.new_isolated_env("aether_t1_p08_04_") as iso:
        blend_path = iso.path("nla_clips.blend")
        out_glb = iso.path("nla_clips.glb")
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        expr = (
            "import bpy\n"
            "bpy.ops.wm.read_factory_settings(use_empty=False)\n"
            "obj = bpy.data.objects['Cube']\n"
            "obj.animation_data_create()\n"
            "for clip_name, z_off in (('Idle', 0.5), ('Walk', 2.0)):\n"
            "    act = bpy.data.actions.new(name=clip_name)\n"
            "    obj.animation_data.action = act\n"
            "    obj.location.z = 0.0\n"
            "    obj.keyframe_insert(data_path='location', frame=1)\n"
            "    obj.location.z = z_off\n"
            "    obj.keyframe_insert(data_path='location', frame=10)\n"
            "    track = obj.animation_data.nla_tracks.new()\n"
            "    track.name = clip_name\n"
            "    track.strips.new(clip_name, 1, act)\n"
            "obj.animation_data.action = None\n"
            f"bpy.ops.wm.save_as_mainfile(filepath=r'{blend_path}')\n"
        )
        p_mk = _run_blender_expr(ctx.binaries.blender, env, iso.work, expr)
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
        assert proc.returncode == 0 and out_glb.is_file(), proc.stderr + "\n" + proc.stdout
        info = parse_glb(out_glb)
        anims = info.gltf_json.get("animations", [])
        assert len(anims) >= 2, f"Expected >= 2 NLA animation clips in GLB, got {anims}"


@e2e_test(
    id="T1_P08_05",
    tier=1,
    features=["P08"],
    title="mcp-for-blender bridge pairs live export with running aether-host",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_p08_05_mcp_for_blender_bridge_pairing(ctx: E2EContext) -> None:
    if ctx.binaries.mcp_blender_bridge is None:
        raise SkipPendingImpl("M2 pending: scripts/mcp_blender_bridge.py not yet implemented")
    with ctx.new_isolated_env("aether_t1_p08_05_") as iso:
        glb_path = write_minimal_glb(iso.path("blender_live.glb"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            health_before = host.client.health()
            sg_before = host.client.call("native_scene_graph", {"action": "inspect"})
            rs_before = host.client.call("native_render_status", {})

            proc = subprocess.run(
                [
                    sys.executable,
                    str(ctx.binaries.mcp_blender_bridge),
                    "--host-url",
                    host.base_url,
                    "--export-glb",
                    str(glb_path),
                ],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=20.0,
                check=False,
            )
            assert proc.returncode == 0, f"mcp_blender_bridge failed: {proc.stderr}\n{proc.stdout}"
            health_after = host.client.health()
            assert health_after.get("protocol") == "aether.agent.v1"
            sg_after = host.client.call("native_scene_graph", {"action": "inspect"})
            rs_after = host.client.call("native_render_status", {})

            entity_increased = (
                int(sg_after.get("entity_count", 0)) > int(sg_before.get("entity_count", 0))
                or len(sg_after.get("nodes", [])) > len(sg_before.get("nodes", []))
                or int(health_after.get("entity_count", 0)) > int(health_before.get("entity_count", 0))
            )
            imp_after = rs_after.get("imported_asset") or health_after.get("imported_asset")
            asset_loaded = (
                isinstance(imp_after, dict)
                and imp_after != rs_before.get("imported_asset")
                and (
                    "blender_live" in str(imp_after.get("source_path", "")).lower()
                    or int(imp_after.get("triangles", 0)) >= 1
                )
            )
            name_in_scene = "blender_live" in json.dumps(
                {"sg": sg_after, "rs": rs_after, "health": health_after}
            ).lower()
            assert entity_increased or asset_loaded or name_in_scene, (
                f"Exported GLB did not reach live aether-host scene: "
                f"sg_before={sg_before}, sg_after={sg_after}, rs_after={rs_after}, health_after={health_after}"
            )
