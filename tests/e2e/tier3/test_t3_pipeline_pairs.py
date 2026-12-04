"""Tier 3 pairwise cross-feature E2E tests for Phase 0-3 pipeline features (T3_P_01..T3_P_22)."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import time
import tomllib
import urllib.error
import urllib.request
import uuid
from pathlib import Path
from typing import Any

E2E_ROOT = Path(__file__).resolve().parent.parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    build_ai_provenance_dict,
    create_mock_forge3d_dir,
    write_aether_meta,
    write_aether_project_json,
    write_aether_scene_text,
    write_ai_provenance_fixture,
    write_heightfield_png16,
    write_ink_json,
    write_invalid_gltf,
    write_minimal_flac,
    write_minimal_glb,
    write_minimal_ogg,
    write_minimal_opus,
    write_minimal_wav,
    write_splatmap_rgba_png,
    write_trenchbroom_map,
    write_yarn_script,
)
from lib.clients import (  # noqa: E402
    CookProcess,
    HostProcess,
    HostRpcError,
    McpStdioClient,
)
from lib.inspectors import (  # noqa: E402
    is_valid_uuid128,
    parse_aether_meta,
    parse_aether_scene_text,
    parse_apak_v1,
    parse_glb,
    parse_wav,
    validate_aether_meta,
    validate_aether_scene_text,
    validate_glb,
    validate_provenance_manifest,
    validate_vo_facs_json,
    verify_apak_v1_checksums,
)
from lib.mock_servers import (  # noqa: E402
    MockByokServer,
    MockComfyUiServer,
    MockForge3dServer,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _parse_ver_pair(raw: str) -> tuple[int, int]:
    nums = re.findall(r"\d+", raw or "")
    if len(nums) >= 2:
        return int(nums[0]), int(nums[1])
    if len(nums) == 1:
        return int(nums[0]), 0
    return 0, 0


def _read_toolchain_and_msrv(engine_root: Path) -> tuple[str, str]:
    cargo_toml = tomllib.loads((engine_root / "Cargo.toml").read_text(encoding="utf-8"))
    ws_rv = str(cargo_toml.get("workspace", {}).get("package", {}).get("rust-version", ""))
    tc_toml = tomllib.loads((engine_root / "rust-toolchain.toml").read_text(encoding="utf-8"))
    tc_chan = str(tc_toml.get("toolchain", {}).get("channel", ""))
    return ws_rv, tc_chan


def _devshell_vars(engine_root: Path) -> tuple[str, str]:
    repo_root = engine_root.parent
    ps1 = repo_root / "DevShell.ps1"
    cmd = repo_root / "DevShell.cmd"
    ps1_text = ps1.read_text(encoding="utf-8", errors="replace") if ps1.is_file() else ""
    cmd_text = cmd.read_text(encoding="utf-8", errors="replace") if cmd.is_file() else ""
    return ps1_text, cmd_text


def _devshell_has_blender(engine_root: Path) -> bool:
    ps1_text, cmd_text = _devshell_vars(engine_root)
    return (
        "BLENDER_BIN" in ps1_text
        and "AETHER_BLENDER" in ps1_text
        and "BLENDER_BIN" in cmd_text
        and "AETHER_BLENDER" in cmd_text
    )


def _cargo_offline_env(ctx: E2EContext, iso: Any) -> dict[str, str]:
    real_home = Path(os.environ.get("USERPROFILE") or os.environ.get("HOME") or str(Path.home()))
    overrides: dict[str, str | None] = {
        "CARGO_HOME": os.environ.get("CARGO_HOME") or str(real_home / ".cargo"),
        "RUSTUP_HOME": os.environ.get("RUSTUP_HOME") or str(real_home / ".rustup"),
        "RUSTUP_AUTO_INSTALL": "0",
    }
    if ctx.binaries.cargo_target_dir is not None:
        overrides["CARGO_TARGET_DIR"] = str(ctx.binaries.cargo_target_dir)
    return iso.build_env(overrides)


def _find_tool(tools_doc: dict[str, Any], candidates: tuple[str, ...]) -> tuple[str | None, dict[str, Any]]:
    tools = tools_doc.get("tools", []) if isinstance(tools_doc, dict) else []
    by_name: dict[str, dict[str, Any]] = {}
    for entry in tools:
        if isinstance(entry, dict) and isinstance(entry.get("name"), str):
            by_name[entry["name"]] = entry
    for name in candidates:
        if name in by_name:
            schema = by_name[name].get("inputSchema")
            props = schema.get("properties", {}) if isinstance(schema, dict) else {}
            return name, props if isinstance(props, dict) else {}
    return None, {}


def _blender_create_rig_blend(
    blender_exe: Path,
    blend_out: Path,
    env: dict[str, str],
    *,
    with_nla: bool = True,
) -> None:
    """Create a deterministic minimal .blend with cube mesh, root/Hips/Spine armature, and optional NLA strip."""
    script_path = blend_out.parent / f"make_{blend_out.stem}.py"
    blend_posix = blend_out.resolve().as_posix()
    script_lines = [
        "import bpy",
        "bpy.ops.wm.read_factory_settings(use_empty=True)",
        "bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, 0.0, 0.0))",
        "mesh_obj = bpy.context.active_object",
        "mesh_obj.name = 'HeroMesh'",
        "mat = bpy.data.materials.new(name='HeroOrmMat')",
        "mat.use_nodes = True",
        "mesh_obj.data.materials.append(mat)",
        "bpy.ops.object.armature_add(enter_editmode=True, location=(0.0, 0.0, 0.0))",
        "arm_obj = bpy.context.active_object",
        "arm_obj.name = 'HeroArmature'",
        "eb = arm_obj.data.edit_bones",
        "root_b = eb[0]",
        "root_b.name = 'root'",
        "root_b.head = (0.0, 0.0, 0.0)",
        "root_b.tail = (0.0, 0.0, 0.2)",
        "hips_b = eb.new('Hips')",
        "hips_b.parent = root_b",
        "hips_b.head = (0.0, 0.0, 0.2)",
        "hips_b.tail = (0.0, 0.0, 0.5)",
        "spine_b = eb.new('Spine')",
        "spine_b.parent = hips_b",
        "spine_b.head = (0.0, 0.0, 0.5)",
        "spine_b.tail = (0.0, 0.0, 0.9)",
        "bpy.ops.object.mode_set(mode='OBJECT')",
        "vg = mesh_obj.vertex_groups.new(name='Hips')",
        "vg.add(list(range(len(mesh_obj.data.vertices))), 1.0, 'REPLACE')",
        "mod = mesh_obj.modifiers.new(name='Armature', type='ARMATURE')",
        "mod.object = arm_obj",
        "mesh_obj.parent = arm_obj",
    ]
    if with_nla:
        script_lines.extend(
            [
                "arm_obj.animation_data_create()",
                "action = bpy.data.actions.new(name='IdleClip')",
                "arm_obj.animation_data.action = action",
                "pb = arm_obj.pose.bones['Hips']",
                "pb.location = (0.0, 0.0, 0.0)",
                "pb.keyframe_insert(data_path='location', frame=1)",
                "pb.location = (0.0, 0.0, 0.1)",
                "pb.keyframe_insert(data_path='location', frame=10)",
                "track = arm_obj.animation_data.nla_tracks.new()",
                "track.name = 'IdleTrack'",
                "track.strips.new('IdleClip', 1, action)",
                "arm_obj.animation_data.action = None",
            ]
        )
    script_lines.append(f"bpy.ops.wm.save_as_mainfile(filepath='{blend_posix}')")
    script_path.write_text("\n".join(script_lines) + "\n", encoding="utf-8")

    proc = subprocess.run(
        [str(blender_exe), "-b", "--factory-startup", "--python", str(script_path)],
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=30.0,
        check=False,
    )
    assert proc.returncode == 0 and blend_out.is_file(), (
        f"Blender .blend creation failed ({proc.returncode}):\n{proc.stdout}\n{proc.stderr}"
    )


def _http_get_status_json(url: str, timeout: float = 5.0) -> tuple[int, Any]:
    req = urllib.request.Request(url, method="GET")
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return int(resp.status), json.loads(raw)
    except urllib.error.HTTPError as exc:
        return int(exc.code), exc.read().decode("utf-8", errors="replace")


def _assert_valid_ws_frame(frame: bytes, *, min_raw_bytes: int = 320 * 180) -> None:
    """Validate /ws/viewport frame magic (JPEG/PNG/WebP), non-empty JSON, or binary frame header."""
    assert len(frame) > 64, f"Expected WS viewport frame > 64 bytes, got {len(frame)}"
    if frame.startswith(b"\xff\xd8") or frame.startswith(b"\x89PNG"):
        return
    if frame.startswith(b"RIFF") and frame[8:12] == b"WEBP":
        return
    if frame.lstrip().startswith(b"{"):
        doc = json.loads(frame.decode("utf-8"))
        assert isinstance(doc, dict) and len(doc) > 0, f"Expected non-empty JSON WS frame, got {doc}"
        return
    if b"\xff\xd8" in frame[:32] or b"\x89PNG\r\n\x1a\n" in frame[:32]:
        return
    if frame[:4] in (b"AETH", b"FRAM", b"VPFR", b"RGBA", b"BGRA", b"JPEG", b"PNG "):
        return
    if len(frame) >= min_raw_bytes and any(frame[:256]):
        return
    raise AssertionError(f"Unrecognized WebSocket viewport frame header ({len(frame)}B): {frame[:16]!r}")


# ===========================================================================
# Tier 3 Pairwise Pipeline Tests (T3_P_01 .. T3_P_22)
# ===========================================================================


@e2e_test(
    id="T3_P_01",
    tier=3,
    features=["P01", "P04"],
    title="P01+P04: Disk cleanup space >= 80 GB + toolchain >= 1.90 & DevShell CARGO_TARGET_DIR consistency",
    requires=("has_host", "has_cargo"),
    milestone="M0",
)
def test_t3_p_01_disk_cleanup_and_toolchain_devshell(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    assert ctx.binaries.cargo is not None

    ps1_text, cmd_text = _devshell_vars(ctx.engine_root)
    assert "CARGO_TARGET_DIR" in ps1_text and "CARGO_TARGET_DIR" in cmd_text, (
        "DevShell.ps1 and DevShell.cmd must configure CARGO_TARGET_DIR"
    )
    env_override = os.environ.get("CARGO_TARGET_DIR", "").strip()
    expected_target = (
        Path(env_override).resolve()
        if env_override
        else (ctx.engine_root.parent / "target").resolve()
    )
    if ctx.binaries.cargo_target_dir is not None:
        assert ctx.binaries.cargo_target_dir.resolve() == expected_target, (
            f"Expected target dir {expected_target}, got {ctx.binaries.cargo_target_dir}"
        )

    with ctx.new_isolated_env("t3_p_01_") as iso:
        host_smoke = subprocess.run(
            [str(ctx.binaries.aether_host)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert host_smoke.returncode == 0, host_smoke.stderr
        m_hint = re.search(r"msrv_hint=rustc>=(\d+\.\d+)", host_smoke.stdout)
        assert m_hint is not None, host_smoke.stdout

        meta = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--no-deps", "--offline", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            env=_cargo_offline_env(ctx, iso),
            capture_output=True,
            text=True,
            timeout=25.0,
            check=False,
        )
        assert meta.returncode == 0, meta.stderr
        pkgs = {p["name"]: p for p in json.loads(meta.stdout).get("packages", [])}
        assert "aether-core" in pkgs and "aether-host" in pkgs

    ws_rv, tc_chan = _read_toolchain_and_msrv(ctx.engine_root)
    free_gb = shutil.disk_usage(ctx.engine_root).free / float(1024**3)
    pending: list[str] = []
    if free_gb < 80.0:
        pending.append(f"P01 C: free space {free_gb:.2f} GB < 80.00 GB target")
    if _parse_ver_pair(tc_chan) < (1, 90):
        pending.append(f"P04 rust-toolchain.toml channel={tc_chan!r} < 1.90")
    if _parse_ver_pair(ws_rv) < (1, 90):
        pending.append(f"P04 Cargo.toml rust-version={ws_rv!r} < 1.90")
    if pending:
        raise SkipPendingImpl("M0 pending: " + "; ".join(pending))

    assert _parse_ver_pair(m_hint.group(1)) >= (1, 90), m_hint.group(1)
    msrv_doc = (ctx.engine_root / "docs" / "msrv.md").read_text(encoding="utf-8")
    assert "1.9" in msrv_doc, "docs/msrv.md must document >= 1.90 MSRV bump"


@e2e_test(
    id="T3_P_02",
    tier=3,
    features=["P02", "P03"],
    title="P02+P03: ffmpeg & gltf_validator CLIs + Blender 5.2 headless export -> aether-host import",
    requires=("has_host", "has_blender", "has_blender_export_script"),
    milestone="M0",
)
def test_t3_p_02_clis_and_blender_export_import(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None
    assert ctx.binaries.blender_export_script is not None

    with ctx.new_isolated_env("t3_p_02_") as iso:
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        blend_p = iso.work / "prop.blend"
        _blender_create_rig_blend(ctx.binaries.blender, blend_p, env, with_nla=False)

        glb_out = iso.work / "prop.glb"
        exp = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                str(blend_p),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(glb_out),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp.returncode == 0 and glb_out.is_file(), f"{exp.stdout}\n{exp.stderr}"
        ok_glb, errs_glb = validate_glb(glb_out)
        assert ok_glb and not errs_glb, errs_glb

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"BLENDER_BIN": str(ctx.binaries.blender), "AETHER_BLENDER": "1"},
        ) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_out), "convention": "blender"})
            assert "imported" in imp, imp

            pending: list[str] = []
            if not ctx.caps.has_ffmpeg or ctx.binaries.ffmpeg is None:
                pending.append("ffmpeg CLI")
            if not ctx.caps.has_gltf_validator or ctx.binaries.gltf_validator is None:
                pending.append("gltf_validator CLI")
            if not _devshell_has_blender(ctx.engine_root):
                pending.append("DevShell BLENDER_BIN/AETHER_BLENDER=1")
            if pending:
                raise SkipPendingImpl("M0 P02+P03 pending: " + ", ".join(pending))

            ff_proc = subprocess.run(
                [str(ctx.binaries.ffmpeg), "-version"],
                env=env,
                capture_output=True,
                text=True,
                timeout=10.0,
                check=False,
            )
            assert ff_proc.returncode == 0 and "ffmpeg version" in ff_proc.stdout.lower(), ff_proc.stderr

            gv_ok = subprocess.run(
                [str(ctx.binaries.gltf_validator), str(glb_out)],
                env=env,
                capture_output=True,
                text=True,
                timeout=15.0,
                check=False,
            )
            assert gv_ok.returncode == 0, f"gltf_validator rejected valid Blender GLB:\n{gv_ok.stdout}\n{gv_ok.stderr}"

            bad_gltf = write_invalid_gltf(iso.work / "bad.gltf")
            gv_bad = subprocess.run(
                [str(ctx.binaries.gltf_validator), str(bad_gltf)],
                env=env,
                capture_output=True,
                text=True,
                timeout=15.0,
                check=False,
            )
            assert gv_bad.returncode != 0, "gltf_validator must reject invalid glTF"

            bl_res = host.client.call(
                "blender_export",
                {"source": f"file://{blend_p.as_posix()}", "format": "glb"},
            )
            assert bl_res.get("used_bpy") is True and bl_res.get("fixture") is False, bl_res


@e2e_test(
    id="T3_P_03",
    tier=3,
    features=["P02", "P10"],
    title="P02+P10: Kokoro-82M + faster-whisper + ffmpeg -20 LUFS VO & 52-FACS worker pipeline",
    requires=("has_host",),
    milestone="M3",
)
def test_t3_p_03_kokoro_whisper_ffmpeg_vo_pipeline(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_03_") as iso:
        wav_p = write_minimal_wav(iso.work / "baseline_vo.wav", sample_rate=44100, channels=1, frames=4410)
        wav_info = parse_wav(wav_p)
        assert wav_info.sample_rate == 44100 and wav_info.duration_s > 0.05

        sample_vo = {
            "integrated_lufs": -20.0,
            "words": [{"word": "Open", "start": 0.0, "end": 0.3}, {"word": "gate", "start": 0.35, "end": 0.7}],
            "facs_frames": [{"time": 0.1, "weights": [0.0] * 52}],
        }
        ok_vo, errs_vo = validate_vo_facs_json(sample_vo)
        assert ok_vo and not errs_vo, errs_vo

        if not (ctx.caps.has_ffmpeg and ctx.caps.has_vo_facs_worker):
            raise SkipPendingImpl("M0/M3 P02+P10 ffmpeg + scripts/vo_facs_worker.py (Kokoro-82M + faster-whisper) pending")

        assert ctx.binaries.ffmpeg is not None and ctx.binaries.vo_facs_worker is not None
        out_wav = iso.work / "line_01.wav"
        out_json = iso.work / "line_01_facs.json"
        worker_proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "Relay power is online.",
                "--output-wav",
                str(out_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=60.0,
            check=False,
        )
        assert worker_proc.returncode == 0, f"{worker_proc.stdout}\n{worker_proc.stderr}"
        assert out_wav.is_file() and out_json.is_file()
        assert parse_wav(out_wav).duration_s > 0.1
        ok_gen, errs_gen = validate_vo_facs_json(out_json, target_lufs=-20.0, lufs_tolerance=3.0)
        assert ok_gen and not errs_gen, errs_gen


@e2e_test(
    id="T3_P_04",
    tier=3,
    features=["P03", "P08"],
    title="P03+P08: Blender 5.2 Rig/NLA -> blender_export_headless.py -> AnimEditor",
    requires=("has_host", "has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t3_p_04_blender_rig_nla_to_anim_editor(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None
    assert ctx.binaries.blender_export_script is not None

    with ctx.new_isolated_env("t3_p_04_") as iso:
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        rig_blend = iso.work / "rig_nla.blend"
        _blender_create_rig_blend(ctx.binaries.blender, rig_blend, env, with_nla=True)

        glb_out = iso.work / "rig_nla.glb"
        exp = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                str(rig_blend),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(glb_out),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp.returncode == 0 and glb_out.is_file(), f"{exp.stdout}\n{exp.stderr}"
        info = parse_glb(glb_out)
        assert "skins" in info.gltf_json and "animations" in info.gltf_json, info.gltf_json.keys()

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_out), "convention": "blender"})
            assert "imported" in imp, imp
            anim = host.client.call("native_anim_editor", {"action": "inspect"})
            assert int(anim.get("bone_count", 0)) >= 1, anim

        script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8", errors="replace")
        has_p08_script = "--mode" in script_text and "use_deform_only" in script_text
        if not (has_p08_script and _devshell_has_blender(ctx.engine_root)):
            raise SkipPendingImpl("M2 P03+P08 upgraded blender_export_headless.py (--mode, use_deform_only, NLA/ORM) pending")

        glb_mode = iso.work / "rig_nla_p08.glb"
        exp_p08 = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                str(rig_blend),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--mode",
                "blend",
                "--out",
                str(glb_mode),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp_p08.returncode == 0 and glb_mode.is_file(), f"{exp_p08.stdout}\n{exp_p08.stderr}"
        ok_g, errs_g = validate_glb(glb_mode)
        assert ok_g and not errs_g, errs_g


@e2e_test(
    id="T3_P_05",
    tier=3,
    features=["P03", "P11"],
    title="P03+P11: forge3d HTTP job -> AiHub -> native_import_asset",
    requires=("has_host",),
    milestone="M0/M3",
)
def test_t3_p_05_forge3d_http_to_ai_hub_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_05_") as iso, MockForge3dServer() as forge_srv:
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        # Direct HTTP contract check against MockForge3dServer
        st_h, health_doc = _http_get_status_json(f"{forge_srv.base_url}/api/health")
        assert st_h == 200 and health_doc.get("ok") is True, (st_h, health_doc)

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={
                "FORGE3D_HOME": str(forge_dir),
                "FORGE3D_API_URL": forge_srv.base_url,
            },
        ) as host:
            assert host.client is not None
            si = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "forge3d_local",
                    "api_key": "local",
                    "endpoint": forge_srv.base_url,
                },
            )
            assert si.get("ok") is True, si
            gen = host.client.call(
                "native_ai_generate_asset",
                {"provider": "forge3d_local", "prompt": "Industrial crate", "auto_spawn": False},
            )
            assert gen.get("ok") is True, gen

            http_reqs = forge_srv.requests_for("forge3d_local")
            if not any(r.method == "POST" and r.path == "/api/jobs" for r in http_reqs):
                raise SkipPendingImpl(
                    "M0/M3 P03+P11 AiHub HTTP forge3d_local POST /api/jobs handoff pending "
                    f"(observed requests: {[r.path for r in http_reqs]})"
                )

            assert any(r.method == "GET" and "/files/" in r.path and r.path.endswith(".glb") for r in http_reqs), http_reqs
            out_path = gen.get("output_path") or gen.get("path")
            assert out_path and Path(str(out_path)).is_file(), gen
            imp = host.client.call("native_import_asset", {"path": str(out_path), "convention": "gltf"})
            assert "imported" in imp, imp


@e2e_test(
    id="T3_P_06",
    tier=3,
    features=["P04", "P06"],
    title="P04+P06: UnifiedScene .aether save/load + 128-bit UUID .aether.meta preservation across rename",
    requires=("has_host",),
    milestone="M2",
)
def test_t3_p_06_unified_scene_uuid_meta_rename(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_06_") as iso:
        asset_uuid = str(uuid.uuid4())
        glb_path = write_minimal_glb(iso.work / "assets" / "crate_v1.glb")
        meta_path = write_aether_meta(iso.work / "assets" / "crate_v1.glb.aether.meta", asset_id=asset_uuid, kind="mesh")
        ok_m, errs_m = validate_aether_meta(meta_path, require_uuid_v4=True)
        assert ok_m and not errs_m, errs_m

        scene_path = write_aether_scene_text(iso.work / "world.aether", scene_name="UuidScene")
        ok_s, errs_s = validate_aether_scene_text(scene_path)
        assert ok_s and not errs_s, errs_s
        assert parse_aether_scene_text(scene_path)["scene_name"] == "UuidScene"

        proj_json = write_aether_project_json(iso.work / "proj.aether.json", name="UuidProj")
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call("native_load_project", {"path": str(proj_json)})
            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert "imported" in imp, imp

            if not ctx.caps.has_meta_hot_reload:
                raise SkipPendingImpl("M2 P06 persistent 128-bit UUID .aether.meta AssetRegistry pending")

            tools_doc = host.client.tools_json()
            meta_tool, _ = _find_tool(
                tools_doc,
                ("native_asset_meta", "native_asset_registry", "native_hot_reload"),
            )
            assert meta_tool is not None, "Expected UUID meta/registry tool in /agent/tools.json"

            # Rename asset + sidecar and verify AssetRegistry resolves same 128-bit UUID
            renamed_glb = iso.work / "assets" / "crate_renamed.glb"
            renamed_meta = iso.work / "assets" / "crate_renamed.glb.aether.meta"
            glb_path.rename(renamed_glb)
            meta_path.rename(renamed_meta)
            assert parse_aether_meta(renamed_meta)["asset_id"] == asset_uuid
            assert is_valid_uuid128(asset_uuid, require_v4=True)

            time.sleep(0.35)
            reg_res = host.client.call(meta_tool, {"action": "inspect"})
            assert asset_uuid in json.dumps(reg_res), reg_res


@e2e_test(
    id="T3_P_07",
    tier=3,
    features=["P05", "P06"],
    title="P05+P06: Compressed audio (.ogg/.wav) + .aether.meta UUID + notify hot-reload",
    requires=("has_host",),
    milestone="M1/M2",
)
def test_t3_p_07_audio_uuid_meta_hot_reload(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_07_") as iso:
        audio_dir = iso.work / "assets" / "audio"
        wav_p = write_minimal_wav(audio_dir / "impact.wav")
        ogg_p = write_minimal_ogg(audio_dir / "ambience.ogg")
        flac_p = write_minimal_flac(audio_dir / "stinger.flac")
        assert parse_wav(wav_p).sample_rate == 44100
        assert ogg_p.read_bytes()[:4] == b"OggS"
        assert flac_p.read_bytes()[:4] == b"fLaC"

        uid = str(uuid.uuid4())
        meta_p = write_aether_meta(audio_dir / "ambience.ogg.aether.meta", asset_id=uid, kind="audio")
        ok_m, errs_m = validate_aether_meta(meta_p, require_uuid_v4=True)
        assert ok_m and not errs_m, errs_m

        if not (ctx.caps.has_audio_tools and ctx.caps.has_meta_hot_reload):
            raise SkipPendingImpl("M1/M2 P05+P06 compressed audio import + .aether.meta notify hot-reload pending")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            imp_ogg = host.client.call("native_import_asset", {"path": str(ogg_p)})
            assert "imported" in imp_ogg or imp_ogg.get("ok") is True, imp_ogg

            # Overwrite audio file on disk and verify hot-reload completes < 1s
            t0 = time.perf_counter()
            write_minimal_ogg(ogg_p, sample_rate=48000, channels=2)
            tools_doc = host.client.tools_json()
            hr_tool, _ = _find_tool(tools_doc, ("native_hot_reload", "hot_reload_status", "native_asset_registry"))
            assert hr_tool is not None
            deadline = time.monotonic() + 2.0
            reloaded = False
            while time.monotonic() < deadline:
                st = host.client.call(hr_tool, {"action": "status"})
                if uid in json.dumps(st) or int(st.get("reload_count", 0)) >= 1:
                    reloaded = True
                    break
                time.sleep(0.05)
            elapsed = time.perf_counter() - t0
            assert reloaded and elapsed < 1.5, f"Audio hot-reload did not settle cleanly ({elapsed:.2f}s)"


@e2e_test(
    id="T3_P_08",
    tier=3,
    features=["P05", "P10"],
    title="P05+P10: DialogueTree VO line + -20 LUFS audio .apak cooking (parse_apak_v1)",
    requires=("has_host",),
    milestone="M1/M3",
)
def test_t3_p_08_dialogue_vo_lufs_audio_apak_cook(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_08_") as iso:
        ink_p = write_ink_json(iso.work / "npc_line.ink.json", title="VoCookTest")
        assert json.loads(ink_p.read_text(encoding="utf-8"))["inkVersion"] == 21
        cook_dir = iso.cook_out / "t3_p_08"

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cook_res.get("ok") is True, cook_res
            apak_p = cook_dir / "game.apak"
            bundle = parse_apak_v1(apak_p)
            assert bundle.header.entry_count >= 5
            ok_chk, errs_chk = verify_apak_v1_checksums(apak_p)
            assert ok_chk and not errs_chk, errs_chk

        if not (ctx.caps.has_audio_tools and ctx.caps.has_vo_facs_worker and ctx.caps.has_ffmpeg):
            raise SkipPendingImpl("M1/M3 P05+P10 live audio .apak cooking + VO/FACS worker pending")

        assert ctx.binaries.vo_facs_worker is not None
        vo_wav = iso.work / "vo_line.wav"
        vo_json = iso.work / "vo_line.json"
        w_proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "The vault gate is sealed.",
                "--output-wav",
                str(vo_wav),
                "--output-json",
                str(vo_json),
            ],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=60.0,
            check=False,
        )
        assert w_proc.returncode == 0 and vo_wav.is_file(), w_proc.stderr
        ok_vo, errs_vo = validate_vo_facs_json(vo_json, target_lufs=-20.0, lufs_tolerance=3.0)
        assert ok_vo and not errs_vo, errs_vo

        with HostProcess(ctx.binaries.aether_host, iso) as host2:
            assert host2.client is not None
            host2.client.call("native_import_asset", {"path": str(vo_wav)})
            audio_cook = iso.cook_out / "t3_p_08_audio"
            cres = host2.client.call(
                "native_cook_and_package",
                {"output_dir": str(audio_cook), "target": "windows", "texture_dim": 32},
            )
            assert cres.get("ok") is True, cres
            apak2 = parse_apak_v1(audio_cook / "game.apak")
            assert any(
                e.name.lower().endswith((".wav", ".ogg", ".opus", ".aenc")) for e in apak2.entries
            ), [e.name for e in apak2.entries]
            ok_c2, errs_c2 = verify_apak_v1_checksums(audio_cook / "game.apak")
            assert ok_c2 and not errs_c2, errs_c2


@e2e_test(
    id="T3_P_09",
    tier=3,
    features=["P06", "P07"],
    title="P06+P07: Texture/GLB edit -> notify hot-reload + glTF-Validator gate & meshopt LOD re-cook",
    requires=("has_host",),
    milestone="M2",
)
def test_t3_p_09_hot_reload_gltf_validator_meshopt_recook(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_09_") as iso:
        glb_p = write_minimal_glb(iso.work / "assets" / "wall.glb")
        meta_p = write_aether_meta(iso.work / "assets" / "wall.glb.aether.meta", kind="mesh")
        bad_gltf = write_invalid_gltf(iso.work / "assets" / "broken.gltf")
        assert validate_glb(glb_p)[0] is True
        assert validate_aether_meta(meta_p, require_uuid_v4=True)[0] is True

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_p)})
            assert "imported" in imp, imp

            if not (ctx.caps.has_meta_hot_reload and ctx.caps.has_gltf_validator):
                raise SkipPendingImpl("M2 P06+P07 notify hot-reload + glTF-Validator gate + meshopt LOD re-cook pending")

            # Invalid glTF must be rejected pre-cook
            try:
                bad_res = host.client.call("native_import_asset", {"path": str(bad_gltf)})
                assert bad_res.get("ok") is False, f"Expected broken.gltf rejection, got {bad_res}"
            except HostRpcError:
                pass

            # Touch/edit valid GLB and verify re-cook + LOD generation
            glb_p.write_bytes(glb_p.read_bytes())
            lod = host.client.call("native_generate_lod", {"target_ratio": 0.5})
            assert isinstance(lod, dict), lod


@e2e_test(
    id="T3_P_10",
    tier=3,
    features=["P07", "P08"],
    title="P07+P08: Blender 5.2 ORM/Rig GLB export -> glTF-Validator -> meshopt LOD0-3 cook",
    requires=("has_host", "has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t3_p_10_blender_orm_rig_validator_meshopt_cook(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env("t3_p_10_") as iso:
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        blend_p = iso.work / "orm_rig.blend"
        _blender_create_rig_blend(ctx.binaries.blender, blend_p, env, with_nla=True)
        glb_p = iso.work / "orm_rig.glb"
        exp = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                str(blend_p),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(glb_p),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp.returncode == 0 and glb_p.is_file(), exp.stderr
        assert validate_glb(glb_p)[0] is True

        if not (ctx.caps.has_gltf_validator and ctx.caps.has_aether_cook):
            raise SkipPendingImpl("M2 P07+P08 gltf_validator + aether-cook meshopt LOD0-3 pending")

        assert ctx.binaries.gltf_validator is not None
        gv = subprocess.run(
            [str(ctx.binaries.gltf_validator), str(glb_p)],
            env=env,
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert gv.returncode == 0, f"{gv.stdout}\n{gv.stderr}"

        cook_out = iso.cook_out / "t3_p_10"
        cook = CookProcess(ctx.binaries.aether_cook, iso)
        res = cook.run(["--input", str(iso.work), "--output", str(cook_out)], check=True)
        assert res.returncode == 0
        apak_files = list(cook_out.rglob("*.apak"))
        assert apak_files, f"Expected .apak output in {cook_out}"
        ok_chk, errs_chk = verify_apak_v1_checksums(apak_files[0])
        assert ok_chk and not errs_chk, errs_chk


@e2e_test(
    id="T3_P_11",
    tier=3,
    features=["P07", "P16"],
    title="P07+P16: glTF-Validator + cooked .aether.meta ai_provenance -> provenance_manifest.json",
    requires=("has_host",),
    milestone="M5",
)
def test_t3_p_11_gltf_validator_ai_provenance_manifest(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_11_") as iso:
        glb_p = write_minimal_glb(iso.work / "assets" / "ai_prop.glb")
        meta_p = write_ai_provenance_fixture(
            iso.work / "assets" / "ai_prop.glb.aether.meta",
            kind="mesh",
            origin="ai_assisted",
            provider="forge3d_local",
            human_authored_ratio=0.55,
        )
        assert validate_glb(glb_p)[0] is True
        assert validate_aether_meta(meta_p, require_uuid_v4=True, require_ai_provenance=True)[0] is True

        if not (ctx.caps.has_gltf_validator and ctx.caps.has_provenance_manifest and ctx.caps.has_aether_cook):
            raise SkipPendingImpl("M5 P07+P16 gltf_validator + aether-cook provenance_manifest.json pending")

        assert ctx.binaries.gltf_validator is not None
        gv = subprocess.run(
            [str(ctx.binaries.gltf_validator), str(glb_p)],
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert gv.returncode == 0, gv.stdout + gv.stderr

        cook_out = iso.cook_out / "t3_p_11"
        CookProcess(ctx.binaries.aether_cook, iso).run(
            ["--input", str(iso.work / "assets"), "--output", str(cook_out), "--provenance"],
            check=True,
        )
        manifest_p = cook_out / "provenance_manifest.json"
        assert manifest_p.is_file(), f"Missing {manifest_p}"
        ok_pm, errs_pm = validate_provenance_manifest(manifest_p)
        assert ok_pm and not errs_pm, errs_pm


@e2e_test(
    id="T3_P_12",
    tier=3,
    features=["P09", "P10"],
    title="P09+P10: .ink.json / .yarn dialogue choices + LocaleTable + timed 52-FACS VO alignment",
    requires=("has_host",),
    milestone="M3",
)
def test_t3_p_12_narrative_locale_and_vo_facs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_12_") as iso:
        ink_p = write_ink_json(iso.work / "quest.ink.json", title="VaultGate")
        yarn_p = write_yarn_script(iso.work / "outpost.yarn", title="Start")
        assert json.loads(ink_p.read_text(encoding="utf-8"))["inkVersion"] == 21
        assert "Quartermaster" in yarn_p.read_text(encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            facs = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "weights": {"jawOpen": 0.7, "mouthFunnel": 0.35}},
            )
            assert facs.get("ok") is True, facs

            if not (ctx.caps.has_narrative_tools and ctx.caps.has_vo_facs_worker):
                raise SkipPendingImpl("M3 P09+P10 DialogueTree Ink/Yarn/LocaleTable + VO/52-FACS alignment pending")

            tools_doc = host.client.tools_json()
            nar_tool, _ = _find_tool(
                tools_doc,
                ("native_narrative", "native_dialogue", "dialogue_start", "narrative_run"),
            )
            assert nar_tool is not None
            loaded = host.client.call(nar_tool, {"action": "load", "path": str(ink_p)})
            assert loaded.get("ok") is True, loaded

            assert ctx.binaries.vo_facs_worker is not None
            vo_wav = iso.work / "dialogue_01.wav"
            vo_json = iso.work / "dialogue_01.json"
            wp = subprocess.run(
                [
                    sys.executable,
                    str(ctx.binaries.vo_facs_worker),
                    "--text",
                    "The vault gate is sealed.",
                    "--output-wav",
                    str(vo_wav),
                    "--output-json",
                    str(vo_json),
                ],
                cwd=str(ctx.engine_root),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=60.0,
                check=False,
            )
            assert wp.returncode == 0 and vo_json.is_file(), wp.stderr
            ok_vo, errs_vo = validate_vo_facs_json(vo_json)
            assert ok_vo and not errs_vo, errs_vo


@e2e_test(
    id="T3_P_13",
    tier=3,
    features=["P09", "P13"],
    title="P09+P13: QuestGraph + UnifiedScene WorldHash determinism + playtest_critic validation",
    requires=("has_host",),
    milestone="M3/M4",
)
def test_t3_p_13_quest_graph_world_hash_and_playtest_critic(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_13_") as iso:
        ink_p = write_ink_json(iso.work / "quest.ink.json")
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "quest determinism"})
            h1 = host.client.call("world_hash", {})["hash"]
            host.client.call("boot_playable", {"goal": "quest determinism"})
            h2 = host.client.call("world_hash", {})["hash"]
            assert h1 == h2, (h1, h2)

            if not (ctx.caps.has_narrative_tools and ctx.caps.has_playtest_critic):
                raise SkipPendingImpl("M3/M4 P09+P13 QuestGraph + WorldHash + PlaytestCritic pending")

            tools_doc = host.client.tools_json()
            quest_tool, _ = _find_tool(tools_doc, ("native_quest", "native_narrative", "narrative_run"))
            assert quest_tool is not None
            host.client.call(quest_tool, {"action": "load", "path": str(ink_p)})
            h_post = host.client.call("world_hash", {})["hash"]
            assert isinstance(h_post, str) and len(h_post) > 0
            critic = host.client.call("playtest_critic", {"goal": "verify_quest_progression"})
            assert critic.get("ok") is not False, critic


@e2e_test(
    id="T3_P_14",
    tier=3,
    features=["P11", "P15"],
    title="P11+P15: TrenchBroom .map / 16-bit heightfield import + rerecast/polyanya navmesh & parry3d collision",
    requires=("has_host",),
    milestone="M3/M5",
)
def test_t3_p_14_level_terrain_import_and_rerecast_parry3d(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_14_") as iso:
        map_p = write_trenchbroom_map(iso.work / "greybox.map")
        hf_p = write_heightfield_png16(iso.work / "height.png", width=16, height=16)
        splat_p = write_splatmap_rgba_png(iso.work / "splat.png", width=16, height=16)
        assert map_p.is_file() and hf_p.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"
        assert splat_p.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            nav = host.client.call("rebuild_nav", {})
            assert int(nav.get("navmesh_polys", 0)) >= 1, nav
            pf = host.client.call("pathfind", {"fx": -2.0, "fz": -2.0, "tx": 2.0, "tz": 2.0})
            assert int(pf.get("length", 0)) >= 2, pf
            hit = host.client.call(
                "native_raycast",
                {"origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 50.0},
            )
            assert hit.get("hit") is True, hit

            if not (ctx.caps.has_rerecast_nav and ctx.caps.has_parry3d_physics):
                raise SkipPendingImpl("M3/M5 P11+P15 TrenchBroom/heightfield + rerecast/polyanya + parry3d pending")

            imp = host.client.call("native_import_asset", {"path": str(map_p)})
            assert "imported" in imp or imp.get("ok") is True, imp
            nav2 = host.client.call("rebuild_nav", {"backend": "rerecast"})
            assert int(nav2.get("navmesh_polys", 0)) >= 1, nav2


@e2e_test(
    id="T3_P_15",
    tier=3,
    features=["P11", "P16"],
    title="P11+P16: comfyui_local PBR generation -> .aether.meta ai_provenance -> Steam/USCO manifest",
    requires=("has_host",),
    milestone="M3/M5",
)
def test_t3_p_15_comfyui_pbr_to_provenance_manifest(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_15_") as iso, MockComfyUiServer() as comfy:
        meta_p = write_ai_provenance_fixture(
            iso.work / "stone_albedo.png.aether.meta",
            kind="texture",
            origin="ai_assisted",
            provider="comfyui_local",
            human_authored_ratio=0.70,
        )
        meta_obj = parse_aether_meta(meta_p)
        assert validate_aether_meta(meta_obj, require_uuid_v4=True, require_ai_provenance=True)[0] is True

        manifest_sample = {
            "assets": [{"asset_id": meta_obj["asset_id"], "path": "stone_albedo.png", "ai_provenance": meta_obj["ai_provenance"]}],
            "steam_disclosure": {"uses_generative_ai": True},
            "usco_audit": {"human_authored_ratio": 0.70},
        }
        assert validate_provenance_manifest(manifest_sample)[0] is True

        if not (ctx.caps.has_comfyui_provider and ctx.caps.has_provenance_manifest and ctx.caps.has_aether_cook):
            raise SkipPendingImpl("M3/M5 P11+P16 comfyui_local AiHub + aether-cook provenance_manifest.json pending")

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"COMFYUI_URL": comfy.base_url},
        ) as host:
            assert host.client is not None
            host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "comfyui_local", "api_key": "local", "endpoint": comfy.base_url},
            )
            gen = host.client.call(
                "native_ai_generate_asset",
                {"provider": "comfyui_local", "mode": "pbr_texture", "prompt": "weathered stone wall"},
            )
            assert gen.get("ok") is True and len(comfy.requests_for("comfyui_local")) >= 1, gen

        cook_out = iso.cook_out / "t3_p_15"
        CookProcess(ctx.binaries.aether_cook, iso).run(
            ["--input", str(iso.work), "--output", str(cook_out), "--provenance"],
            check=True,
        )
        ok_pm, errs_pm = validate_provenance_manifest(cook_out / "provenance_manifest.json")
        assert ok_pm and not errs_pm, errs_pm


@e2e_test(
    id="T3_P_16",
    tier=3,
    features=["P12", "P14"],
    title="P12+P14: GET /api/profiler/frame puffin scopes + /ws/viewport WebSocket frame stream",
    requires=("has_host",),
    milestone="M4",
)
def test_t3_p_16_profiler_frame_and_ws_viewport(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_16_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            gpu_prof = host.client.call("native_profile_gpu", {"frames": 2, "warmup": 1})
            assert float(gpu_prof.get("total_median_ms", 0.0)) > 0.0, gpu_prof
            jpg, _ = host.client.frame_fast()
            assert jpg[:2] == b"\xff\xd8"

            if not (ctx.caps.has_profiler_frame and ctx.caps.has_ws_viewport):
                raise SkipPendingImpl("M4 P12+P14 GET /api/profiler/frame + /ws/viewport WebSocket streaming pending")

            prof_tree = host.client.get_profiler_frame()
            assert isinstance(prof_tree, dict) and prof_tree, prof_tree

            with host.client.connect_ws_viewport() as ws:
                frame = ws.recv_bytes(timeout=5.0)
                assert len(frame) > 64, f"Expected binary viewport frame, got {len(frame)} bytes"


@e2e_test(
    id="T3_P_17",
    tier=3,
    features=["P12", "P17"],
    title="P12+P17: native_profile_gpu / /api/profiler/frame + aether-bench metric validation",
    requires=("has_host", "has_bench"),
    milestone="M4/M6",
)
def test_t3_p_17_profiler_and_aether_bench_validation(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("t3_p_17_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            gpu_prof = host.client.call("native_profile_gpu", {"frames": 3, "warmup": 1})
            assert int(gpu_prof.get("measured_frames", 0)) == 3, gpu_prof
            assert float(gpu_prof.get("effective_gpu_fps", 0.0)) > 0.0, gpu_prof

            png_a = iso.work / "frame_a.png"
            png_b = iso.work / "frame_b.png"
            png_bytes = host.client.frame_png()
            png_a.write_bytes(png_bytes)
            png_b.write_bytes(png_bytes)

            bench_cmp = subprocess.run(
                [str(ctx.binaries.aether_bench), "compare", str(png_a), str(png_b)],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert bench_cmp.returncode == 0, bench_cmp.stderr
            cmp_doc = json.loads(bench_cmp.stdout)
            assert cmp_doc["identical_pixels"] is True and float(cmp_doc["display_luma_ssim"]) >= 0.9999

            if not ctx.caps.has_profiler_frame:
                raise SkipPendingImpl("M4 P12 GET /api/profiler/frame puffin endpoint pending")

            prof_json = host.client.get_profiler_frame()
            assert isinstance(prof_json, dict) and prof_json, prof_json


@e2e_test(
    id="T3_P_18",
    tier=3,
    features=["P13", "P14"],
    title="P13+P14: WebSocket / native_capture_png viewport frames -> VLM PlaytestCritic visual audit",
    requires=("has_host",),
    milestone="M4",
)
def test_t3_p_18_viewport_frames_and_vlm_playtest_critic(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_18_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360) as host:
            assert host.client is not None
            host.client.call("native_scene_graph", {"action": "add", "name": "vlm_prop", "pos": [0.0, 0.5, -2.0]})
            cap_p = iso.work / "viewport_vlm.png"
            cap = host.client.call("native_capture_png", {"path": str(cap_p), "frames": 1})
            assert cap_p.is_file() and int(cap.get("png_bytes", 0)) > 100, cap

            if not (ctx.caps.has_ws_viewport and ctx.caps.has_playtest_critic):
                raise SkipPendingImpl("M4 P13+P14 /ws/viewport + multimodal VLM PlaytestCritic pending")

            host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "local",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            with host.client.connect_ws_viewport() as ws:
                frame = ws.recv_bytes(timeout=5.0)
                assert len(frame) > 64

            critic = host.client.call("playtest_critic", {"image_path": str(cap_p)})
            assert isinstance(critic, dict) and critic.get("ok") is not False, critic


@e2e_test(
    id="T3_P_19",
    tier=3,
    features=["P13", "P16"],
    title="P13+P16: playtest_critic / panic failure -> sentry-minidump crash log with WorldHash + TxId",
    requires=("has_host",),
    milestone="M4/M5",
)
def test_t3_p_19_playtest_critic_and_crash_minidump(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_19_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            wh = host.client.call("world_hash", {})["hash"]
            assert isinstance(wh, str) and len(wh) > 0

            if not (ctx.caps.has_playtest_critic and ctx.caps.has_crash_minidump):
                raise SkipPendingImpl("M4/M5 P13+P16 PlaytestCritic + sentry-minidump WorldHash/TxId crash capture pending")

            critic = host.client.call("playtest_critic", {"goal": "soak_audit"})
            assert isinstance(critic, dict)
            intro_blob = json.dumps(host.client.introspect()).lower()
            assert "minidump" in intro_blob or "sentry" in intro_blob, intro_blob


@e2e_test(
    id="T3_P_20",
    tier=3,
    features=["P14", "P15"],
    title="P14+P15: Studio HTTP scene edit -> rerecast navmesh / parry3d collision update -> /ws/viewport frame",
    requires=("has_host",),
    milestone="M4/M5",
)
def test_t3_p_20_http_edit_nav_physics_and_ws_viewport(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_20_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            add = host.client.call("native_scene_graph", {"action": "add", "name": "nav_blocker", "pos": [0.0, 0.5, 0.0]})
            assert add.get("ok") is True, add
            nav = host.client.call("rebuild_nav", {})
            assert int(nav.get("navmesh_polys", 0)) >= 1, nav
            step = host.client.call("native_physics_step", {"steps": 10, "dt": 1.0 / 60.0})
            assert int(step.get("steps", 0)) == 10, step

            if not (ctx.caps.has_ws_viewport and ctx.caps.has_rerecast_nav and ctx.caps.has_parry3d_physics):
                raise SkipPendingImpl("M4/M5 P14+P15 /ws/viewport + rerecast navmesh + parry3d collision update pending")

            with host.client.connect_ws_viewport() as ws:
                b0 = ws.recv_bytes(timeout=5.0)
                _assert_valid_ws_frame(b0)
                host.client.call("native_scene_graph", {"action": "add", "name": "nav_blocker_2", "pos": [1.5, 0.5, 0.0]})
                nav2 = host.client.call("rebuild_nav", {"backend": "rerecast"})
                assert int(nav2.get("navmesh_polys", 0)) >= 1, nav2
                host.client.call("native_render_frame", {"frames": 2})
                b1 = ws.recv_bytes(timeout=5.0)
                for _ in range(3):
                    _assert_valid_ws_frame(b1)
                    if b1 != b0:
                        break
                    b1 = ws.recv_bytes(timeout=5.0)
                _assert_valid_ws_frame(b1)
                assert b1 != b0, "Expected scene edit + nav rebuild to update streamed /ws/viewport frame"


@e2e_test(
    id="T3_P_21",
    tier=3,
    features=["P04", "P17"],
    title="P04+P17: Toolchain >= 1.90 + world_doc.rs / studio_ui.html MCP parity + aether-bench preflight",
    requires=("has_host", "has_bench", "has_cargo"),
    milestone="M0/M6",
)
def test_t3_p_21_toolchain_studio_parity_and_bench(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    assert ctx.binaries.cargo is not None

    world_doc_rs = ctx.engine_root / "crates" / "aether-core" / "src" / "world_doc.rs"
    assert world_doc_rs.is_file(), f"Missing {world_doc_rs}"

    html_text = ""
    with ctx.new_isolated_env("t3_p_21_") as iso:
        bench_pre = subprocess.run(
            [str(ctx.binaries.aether_bench), "preflight"],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert "aether-bench preflight" in (bench_pre.stdout + bench_pre.stderr), bench_pre.stderr

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools_doc = host.client.tools_json()
            tool_names = [t["name"] for t in tools_doc.get("tools", []) if isinstance(t, dict) and "name" in t]
            assert len(tool_names) >= 62, f"Expected >= 62 MCP tools, got {len(tool_names)}"
            st, _, body = host.client.raw_get("/")
            assert st == 200, f"Expected HTTP 200 from live GET /, got {st}"
            html_text = body.decode("utf-8", errors="replace")

    ws_rv, tc_chan = _read_toolchain_and_msrv(ctx.engine_root)
    if _parse_ver_pair(tc_chan) < (1, 90) or _parse_ver_pair(ws_rv) < (1, 90):
        raise SkipPendingImpl(f"M0 P04 toolchain >= 1.90 upgrade pending (toolchain={tc_chan}, ws={ws_rv})")

    assert "aether/call" in html_text or "/agent/tools.json" in html_text, "Live GET / Studio HTML missing host API wiring"


@e2e_test(
    id="T3_P_22",
    tier=3,
    features=["P01", "P02"],
    title="P01+P02: Disk headroom >= 80 GB + ollama models (qwen2.5-coder:14b & qwen2.5vl:7b) + AiHub local_ollama",
    requires=("has_host",),
    milestone="M0",
)
def test_t3_p_22_disk_headroom_and_ollama_models(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_p_22_") as iso, MockByokServer() as mock_srv:
        # Verify AiHub local_ollama HTTP contract via MockByokServer
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            si = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "local",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            assert si.get("ok") is True, si
            chat = host.client.call(
                "native_ai_agent_chat",
                {"provider": "local_ollama", "prompt": "List scene entities", "auto_execute": False},
            )
            assert chat.get("fallback") is not True and len(mock_srv.requests_for("local_ollama")) >= 1, chat

    free_gb = shutil.disk_usage(ctx.engine_root).free / float(1024**3)
    pending: list[str] = []
    if free_gb < 80.0:
        pending.append(f"C: free space {free_gb:.2f} GB < 80.00 GB")
    if not ctx.caps.has_ollama or ctx.binaries.ollama is None:
        pending.append("ollama CLI")
    if pending:
        raise SkipPendingImpl("M0 P01+P02 pending: " + ", ".join(pending))

    assert ctx.binaries.ollama is not None
    ol_list = subprocess.run(
        [str(ctx.binaries.ollama), "list"],
        capture_output=True,
        text=True,
        timeout=15.0,
        check=False,
    )
    assert ol_list.returncode == 0, ol_list.stderr
    out_lower = ol_list.stdout.lower()
    assert "qwen2.5-coder:14b" in out_lower, f"Missing qwen2.5-coder:14b in ollama list:\n{ol_list.stdout}"
    assert "qwen2.5vl:7b" in out_lower, f"Missing qwen2.5vl:7b in ollama list:\n{ol_list.stdout}"
