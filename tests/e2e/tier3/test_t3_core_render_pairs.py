"""Tier 3 pairwise cross-feature E2E tests: Core, Rendering & Asset Pipeline pairs (T3-01..T3-09)."""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

E2E_ROOT = Path(__file__).resolve().parent.parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    write_aether_project_json,
    write_aether_scene_text,
    write_minimal_glb,
)
from lib.clients import HostProcess, McpStdioClient, PlayerProcess  # noqa: E402
from lib.inspectors import (  # noqa: E402
    audit_release_dir_no_leaks,
    is_encrypted_apak,
    parse_apak_v1,
    scan_binary_for_secret,
    verify_apak_v1_checksums,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402

_FORBIDDEN_COPYLEFT_RE = re.compile(
    r"\b(?:AGPL|LGPL|GPL|SSPL|BUSL|EPL|CPL|CC-BY-NC)\b",
    re.IGNORECASE,
)


def _is_permissive_spdx(expr: str) -> bool:
    """Return True if SPDX expression permits closed-source commercial use without copyleft."""
    upper = expr.upper()
    if not _FORBIDDEN_COPYLEFT_RE.search(upper):
        return True
    # Dual-licensed alternatives like "MIT OR GPL-3.0" allow selecting the permissive branch.
    branches = [b.strip() for b in re.split(r"\bOR\b|/", upper)]
    return any(b and not _FORBIDDEN_COPYLEFT_RE.search(b) for b in branches)


def _encrypted_cook_args(
    client: Any,
    output_dir: Path,
    key_hex: str,
    *,
    texture_dim: int = 32,
) -> dict[str, Any]:
    """Build native_cook_and_package args aligned with the live tool inputSchema."""
    args: dict[str, Any] = {
        "output_dir": str(output_dir),
        "target": "windows",
        "texture_dim": texture_dim,
    }
    tools_doc = client.tools_json()
    props: dict[str, Any] = {}
    for tool in tools_doc.get("tools", []):
        if isinstance(tool, dict) and tool.get("name") == "native_cook_and_package":
            schema = tool.get("inputSchema")
            if isinstance(schema, dict) and isinstance(schema.get("properties"), dict):
                props = schema["properties"]
            break

    matched = False
    if "encrypt" in props:
        args["encrypt"] = True
        matched = True
    if "title_key" in props:
        args["title_key"] = key_hex
        matched = True
    if "key_hex" in props:
        args["key_hex"] = key_hex
        matched = True
    if "encryption_key" in props:
        args["encryption_key"] = key_hex
        matched = True
    if not matched:
        args["title_key"] = key_hex
    return args


def _stability_has_unfixed_tau(engine_root: Path) -> bool:
    """Return True if crates/aether-agent/src/stability.rs still has unfixed 6.28 approx_constant."""
    stab = engine_root / "crates" / "aether-agent" / "src" / "stability.rs"
    if not stab.is_file():
        return False
    text = stab.read_text(encoding="utf-8", errors="replace")
    return "6.28" in text


def _cargo_env(ctx: E2EContext, base_env: dict[str, str]) -> dict[str, str]:
    env = dict(base_env)
    if ctx.binaries.cargo_target_dir is not None:
        env["CARGO_TARGET_DIR"] = str(ctx.binaries.cargo_target_dir)
    elif ctx.binaries.aether_host is not None:
        env["CARGO_TARGET_DIR"] = str(ctx.binaries.aether_host.parent.parent)
    return env


@e2e_test(
    "T3-01",
    tier=3,
    features=["F1", "F23"],
    title="Workspace clippy hygiene + permissive dependency license & proprietary release leak gate",
    requires=("has_host", "has_cargo", "has_powershell"),
    milestone="M3/M6",
)
def test_t3_01_clippy_and_release_license_audit(ctx: E2EContext) -> None:
    assert ctx.binaries.cargo is not None
    assert ctx.binaries.powershell is not None
    assert ctx.binaries.aether_host is not None

    with ctx.new_isolated_env("t3_01_") as iso:
        # 1) Permissive dependency audit (Cargo metadata offline + SaaS zero third-party deps)
        meta = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--offline", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            capture_output=True,
            text=True,
            timeout=25.0,
            check=False,
        )
        assert meta.returncode == 0, f"cargo metadata failed: {meta.stderr}"
        meta_json = json.loads(meta.stdout)
        packages = meta_json.get("packages", [])
        assert len(packages) >= 4, f"Expected workspace + deps in cargo metadata, got {len(packages)}"

        copyleft_hits: list[str] = []
        for pkg in packages:
            lic = str(pkg.get("license") or "")
            if lic and not _is_permissive_spdx(lic):
                copyleft_hits.append(f"{pkg.get('name')}={lic}")
        assert not copyleft_hits, f"Forbidden copyleft dependencies found: {copyleft_hits}"

        saas_dir = ctx.engine_root / "saas"
        assert not (saas_dir / "node_modules").exists(), "saas/node_modules must not exist (zero npm deps)"
        assert not (saas_dir / "package.json").exists(), "saas/package.json must not introduce npm deps"

        # 2) Proprietary release staging & zero source-leak audit into isolated directory
        dist_dir = iso.work / "dist_release"
        packager = ctx.engine_root / "scripts" / "package-proprietary-release.ps1"
        assert packager.is_file(), f"Missing packager script: {packager}"
        pkg_env = _cargo_env(ctx, iso.build_env())
        pkg_proc = subprocess.run(
            [
                str(ctx.binaries.powershell),
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(packager),
                "-SkipBuild",
                "-Version",
                "0.1.0-e2e",
                "-OutputDir",
                str(dist_dir),
            ],
            cwd=str(ctx.engine_root),
            env=pkg_env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert pkg_proc.returncode == 0, f"Packager failed:\n{pkg_proc.stdout}\n{pkg_proc.stderr}"

        leak_ok, leak_findings = audit_release_dir_no_leaks(dist_dir)
        assert leak_ok and not leak_findings, f"Release leak audit failed: {leak_findings}"

        # Private signing key markers must never appear in shipped binaries
        priv_hits = scan_binary_for_secret(
            dist_dir / "aether-host.exe",
            ["AETHER_LICENSE_PRIVATE_KEY", "BEGIN PRIVATE KEY", "BEGIN EC PRIVATE KEY"],
        )
        assert not priv_hits, f"Private key material found in aether-host.exe: {priv_hits}"

        # 3) F1 clippy pre-check to avoid Cargo lock contention while M1-M3 fix stability.rs:108
        if _stability_has_unfixed_tau(ctx.engine_root):
            raise SkipPendingImpl("M3 F1 clippy fix pending: stability.rs contains 6.28 approx_constant")

        clippy = subprocess.run(
            [str(ctx.binaries.cargo), "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
            cwd=str(ctx.engine_root),
            env=pkg_env,
            capture_output=True,
            text=True,
            timeout=180.0,
            check=False,
        )
        assert clippy.returncode == 0, f"cargo clippy failed:\n{clippy.stdout}\n{clippy.stderr}"

        # 4) M6 strict check: Ed25519 v2 removes shared HMAC secret from binaries
        if not (ctx.caps.has_lic_v2 and ctx.caps.has_studio and ctx.caps.has_player):
            raise SkipPendingImpl("M4/M6 F23 Ed25519 aeth_lic_v2 + studio/player release binaries pending")

        for exe in (ctx.binaries.aether_host, ctx.binaries.aether_studio, ctx.binaries.aether_player):
            assert exe is not None and exe.is_file()
            hmac_hits = scan_binary_for_secret(
                exe,
                ["aether-dev-signing-secret-change-in-prod", "AETHER_LICENSE_PRIVATE_KEY", "BEGIN PRIVATE KEY"],
            )
            assert not hmac_hits, f"Secret material leaked in {exe.name}: {hmac_hits}"


@e2e_test(
    "T3-02",
    tier=3,
    features=["F1", "F2"],
    title="Clippy-clean workspace + CPU/GPU research optimization profiler & aether-bench",
    requires=("has_host", "has_cargo"),
    milestone="M1/M2/M3",
)
def test_t3_02_clippy_and_research_profiler(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            prof = host.client.call("native_live_profiler", {})
            assert prof.get("ok") is True, prof
            assert float(prof.get("cpu_tick_ms", -1.0)) >= 0.0, prof
            assert float(prof.get("vram_savings_ratio", 0.0)) >= 1.0, prof
            assert int(prof.get("meshlet_count", 0)) > 0, prof

            gpu_prof = host.client.call("native_profile_gpu", {"frames": 3, "warmup": 1})
            assert int(gpu_prof.get("measured_frames", 0)) == 3, gpu_prof
            assert float(gpu_prof.get("total_median_ms", 0.0)) > 0.0, gpu_prof
            assert float(gpu_prof.get("effective_gpu_fps", 0.0)) > 0.0, gpu_prof

        if ctx.binaries.aether_bench is not None and ctx.binaries.aether_bench.is_file():
            bench_proc = subprocess.run(
                [str(ctx.binaries.aether_bench), "preflight"],
                cwd=str(ctx.engine_root),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=15.0,
                check=False,
            )
            combined = bench_proc.stdout + bench_proc.stderr
            assert "aether-bench preflight" in combined, combined

        if _stability_has_unfixed_tau(ctx.engine_root):
            raise SkipPendingImpl("M3 F1 clippy fix pending: stability.rs contains 6.28 approx_constant")

        assert ctx.binaries.cargo is not None
        clippy = subprocess.run(
            [str(ctx.binaries.cargo), "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
            cwd=str(ctx.engine_root),
            env=_cargo_env(ctx, iso.build_env()),
            capture_output=True,
            text=True,
            timeout=180.0,
            check=False,
        )
        assert clippy.returncode == 0, f"cargo clippy failed:\n{clippy.stdout}\n{clippy.stderr}"


@e2e_test(
    "T3-03",
    tier=3,
    features=["F2", "F6"],
    title="GPU research optimizations + GPU-driven virtualized geometry (meshlets, 2-pass Hi-Z, visbuffer)",
    requires=("has_host",),
    milestone="M2",
)
def test_t3_03_research_and_virtualized_geometry(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360) as host:
            assert host.client is not None
            cfg = host.client.call("native_render_config", {"taa": True, "studio_mode": False})
            assert isinstance(cfg, dict)

            glb_path = write_minimal_glb(iso.work / "t3_03_lod_mesh.glb")
            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert "imported" in imp, imp

            lod = host.client.call("native_generate_lod", {"target_ratio": 0.5})
            assert isinstance(lod, dict)

            frame = host.client.call("native_render_frame", {"frames": 2})
            assert frame.get("gpu") is True and int(frame.get("frames", 0)) == 2, frame
            assert float(frame.get("wall_ms", -1.0)) >= 0.0, frame

            prof = host.client.call("native_live_profiler", {})
            assert int(prof.get("meshlet_count", 0)) > 0, prof

            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            telemetry_blob = (json.dumps(intro) + json.dumps(status)).lower()
            has_hiz_visbuf = any(tok in telemetry_blob for tok in ("visbuffer", "hi_z", "hiz"))
            if not (has_hiz_visbuf or ctx.caps.has_capture_diagnostic):
                raise SkipPendingImpl(
                    "M2 F6 2-pass Hi-Z occlusion culling & visibility buffer host telemetry pending"
                )

            assert "visbuffer" in telemetry_blob or "hi_z" in telemetry_blob or "hiz" in telemetry_blob, (
                f"Expected visbuffer/Hi-Z telemetry in introspect/status: {intro.get('ultra_pipeline')}"
            )


@e2e_test(
    "T3-04",
    tier=3,
    features=["F2", "F12"],
    title="Research frame-time/VRAM metrics + multi-angle closed-loop diagnostic captures",
    requires=("has_host",),
    milestone="M2/M3",
)
def test_t3_04_metrics_and_diagnostic_captures(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            add_res = host.client.call(
                "native_scene_graph",
                {"action": "add", "name": "t3_04_diag_cube", "pos": [0.0, 0.5, -1.0]},
            )
            assert add_res.get("ok") is True, add_res

            host.client.call("native_fly_camera", {"orbit_yaw": 0.35})
            png_path = iso.work / "diag_angle_a.png"
            cap = host.client.call("native_capture_png", {"path": str(png_path), "frames": 1})
            assert png_path.is_file() and png_path.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", cap
            assert isinstance(cap.get("quality"), dict) and "mean_luma" in cap["quality"], cap

            jpg, hdrs = host.client.frame_fast()
            assert jpg[:2] == b"\xff\xd8"
            assert "x-aether-ms" in hdrs and "x-aether-fps" in hdrs, hdrs
            assert float(hdrs["x-aether-ms"]) >= 0.0

            if not ctx.caps.has_capture_diagnostic:
                raise SkipPendingImpl("M2/M3 F12 capture_diagnostic tool pending")

            shas: dict[str, str] = {}
            for mode in ("beauty", "albedo", "lighting_heatmap", "depth", "wireframe"):
                res = host.client.call("capture_diagnostic", {"mode": mode, "angle": "front"})
                assert isinstance(res, dict) and res.get("ok") is not False, res
                shas[mode] = str(res.get("sha256") or res.get("path") or json.dumps(res))
            assert len(set(shas.values())) >= 3, f"Expected distinct diagnostic mode outputs: {shas}"


@e2e_test(
    "T3-05",
    tier=3,
    features=["F3", "F13"],
    title="UnifiedScene .aether format + MCP transactions (begin_tx/commit/rollback) & strict JSON Schemas",
    requires=("has_host",),
    milestone="M1/M3",
)
def test_t3_05_unified_scene_and_mcp_transactions(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_05_") as iso:
        scene_txt = write_aether_scene_text(iso.work / "t3_05.aether", scene_name="T3TxScene")
        assert 'scene "T3TxScene"' in scene_txt.read_text(encoding="utf-8")
        proj_json = write_aether_project_json(iso.work / "t3_05_proj.json", name="T3TxProject")

        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05", init
            mcp.notify("notifications/initialized")

            resources = mcp.list_resources()
            uris = {r["uri"] for r in resources}
            assert {"aether://engine/state", "aether://engine/scene"}.issubset(uris), uris

            load_res, load_err = mcp.call_tool("native_load_project", {"path": str(proj_json)})
            assert not load_err and isinstance(load_res, dict), load_res

            insp0, err0 = mcp.call_tool("native_scene_graph", {"action": "inspect"})
            assert not err0
            count0 = int(insp0["entity_count"])

            added, err_add = mcp.call_tool(
                "native_scene_graph",
                {"action": "add", "name": "tx_temp_actor", "pos": [1.5, 0.0, -2.0]},
            )
            assert not err_add and int(added["entity_count"]) == count0 + 1, added

            undone, err_undo = mcp.call_tool("native_scene_graph", {"action": "undo"})
            assert not err_undo and int(undone["entity_count"]) == count0, undone

            redone, err_redo = mcp.call_tool("native_scene_graph", {"action": "redo"})
            assert not err_redo and int(redone["entity_count"]) == count0 + 1, redone

            if not (ctx.caps.has_tx_tools and ctx.caps.has_schemas_resource):
                raise SkipPendingImpl("M3 F13 begin_tx/commit/rollback and aether://engine/schemas pending")

            schemas_doc = mcp.read_resource("aether://engine/schemas")
            assert isinstance(schemas_doc, dict) and schemas_doc, schemas_doc

            wh0, _ = mcp.call_tool("world_hash", {})
            h0 = wh0["hash"]

            tx_rb, err_tx1 = mcp.call_tool("begin_tx", {"label": "rollback_probe"})
            assert not err_tx1 and isinstance(tx_rb, dict), tx_rb
            _, err_sp = mcp.call_tool("spawn", {"kind": "monolith", "x": 3.0, "y": 0.5, "z": 1.0, "tag": "rb_cube"})
            assert not err_sp
            _, err_rb = mcp.call_tool("rollback", {"tx_id": tx_rb.get("tx_id")})
            assert not err_rb
            wh_after_rb, _ = mcp.call_tool("world_hash", {})
            assert wh_after_rb["hash"] == h0, f"Rollback failed to restore hash {h0}: {wh_after_rb}"

            tx_cm, err_tx2 = mcp.call_tool("begin_tx", {"label": "commit_probe"})
            assert not err_tx2 and isinstance(tx_cm, dict), tx_cm
            _, err_sp2 = mcp.call_tool("spawn", {"kind": "monolith", "x": -2.0, "y": 0.5, "z": 1.0, "tag": "cm_cube"})
            assert not err_sp2
            _, err_cm = mcp.call_tool("commit", {"tx_id": tx_cm.get("tx_id")})
            assert not err_cm
            wh_after_cm, _ = mcp.call_tool("world_hash", {})
            assert wh_after_cm["hash"] != h0, "Commit did not update world_hash"


@e2e_test(
    "T3-06",
    tier=3,
    features=["F3", "F21"],
    title="UnifiedScene .aether project -> cook encrypted .apak -> aether-player.exe headless boot",
    requires=("has_host",),
    milestone="M2/M4",
)
def test_t3_06_scene_cook_encrypted_apak_player_boot(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_06_") as iso:
        proj_json = write_aether_project_json(iso.work / "t3_06_proj.json", name="T3PlayerCook")
        scene_txt = write_aether_scene_text(iso.work / "t3_06.aether", scene_name="T3PlayerCook")
        assert scene_txt.is_file()

        cook_dir = iso.cook_out / "t3_06_pkg"
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            load_res = host.client.call("native_load_project", {"path": str(proj_json)})
            assert isinstance(load_res, dict), load_res

            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cook_res.get("ok") is True, cook_res

            apak_path = cook_dir / "game.apak"
            assert apak_path.is_file(), f"Missing cooked apak at {apak_path}"
            assert is_encrypted_apak(apak_path) is False
            ok, errs = verify_apak_v1_checksums(apak_path)
            assert ok and not errs, errs

            if not (ctx.caps.has_encrypted_apak and ctx.caps.has_player):
                raise SkipPendingImpl("M2/M4 F21 encrypted .apak + aether-player.exe pending")

            key_hex = "0123456789abcdef" * 4
            enc_dir = iso.cook_out / "t3_06_enc"
            enc_cook = host.client.call(
                "native_cook_and_package",
                _encrypted_cook_args(host.client, enc_dir, key_hex, texture_dim=32),
            )
            assert enc_cook.get("ok") is True, enc_cook
            enc_apak = enc_dir / "game.apak"
            assert enc_apak.is_file() and is_encrypted_apak(enc_apak) is True

        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--pak", str(enc_apak), "--key-hex", key_hex, "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as player:
            rc, out, err = player.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-player.exe exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-07",
    tier=3,
    features=["F6", "F7"],
    title="Meshlet 2-pass Hi-Z / visbuffer + Bindless Virtual Texturing (UDIM + BC6H/BC7 VRAM budget)",
    requires=("has_host",),
    milestone="M2",
)
def test_t3_07_visbuffer_and_virtual_texturing(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_07_") as iso:
        cook_dir = iso.cook_out / "t3_07_vtex"
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 64},
            )
            assert cook_res.get("ok") is True, cook_res
            bundle = parse_apak_v1(cook_dir / "game.apak")
            assert any(e.name.lower().endswith(".bc7") for e in bundle.entries), [
                e.name for e in bundle.entries
            ]

            prof = host.client.call("native_live_profiler", {})
            assert float(prof.get("bc7_savings_pct", 0.0)) >= 50.0, prof
            assert float(prof.get("vram_savings_ratio", 0.0)) >= 2.0, prof
            assert int(prof.get("meshlet_count", 0)) > 0, prof

            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            blob = (json.dumps(intro) + json.dumps(status)).lower()
            if not any(tok in blob for tok in ("vtex", "virtual_texture")):
                raise SkipPendingImpl("M2 F6/F7 bindless virtual texturing LRU & visbuffer telemetry pending")

            for yaw in (0.0, 0.5, 1.0):
                host.client.call("native_fly_camera", {"orbit_yaw": yaw})
                fr = host.client.call("native_render_frame", {"frames": 1})
                assert fr.get("gpu") is True, fr


@e2e_test(
    "T3-08",
    tier=3,
    features=["F8", "F16"],
    title="GPU skeletal skinning & 52 ARKit blendshapes + dynamic BLAS refit + AAA animation runtime",
    requires=("has_host",),
    milestone="M1/M2",
)
def test_t3_08_gpu_skinning_blas_refit_and_anim_runtime(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_08_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, ray_shadows=True, startup_timeout=45.0) as host:
            assert host.client is not None
            ed = host.client.call("native_anim_editor", {"action": "inspect"})
            assert int(ed.get("bone_count", 0)) >= 20, ed
            bone_names = {b["name"] for b in ed.get("bones", [])}
            assert "Hips" in bone_names and "Head" in bone_names, bone_names

            facs = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "params": {"jawOpen": 0.65, "browInnerUp": 0.4}},
            )
            assert isinstance(facs, dict), facs

            eval_res = host.client.call("native_anim_editor", {"action": "evaluate", "time": 0.25})
            assert isinstance(eval_res, dict), eval_res

            ik_res = host.client.call(
                "native_solve_ik_and_motion",
                {"root": [0, 0, 0], "target": [0.4, 0.5, 0.3], "pole": [0, 1, 0], "upper_len": 0.5, "lower_len": 0.5},
            )
            assert isinstance(ik_res, dict) and ik_res, ik_res

            intro = host.client.introspect()
            blob = json.dumps(intro).lower()
            if not any(tok in blob for tok in ("blas_refit", "gpu_skinning")):
                raise SkipPendingImpl("M2 F8 GPU compute skinning (52 morphs) & dynamic BLAS refit pending")

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert fr.get("gpu") is True, fr


@e2e_test(
    "T3-09",
    tier=3,
    features=["F9", "F10"],
    title="Node-based Material Graph compiler (WGSL/HLSL/DXIL/SPIR-V) + Bruneton sky, clouds & weather",
    requires=("has_host",),
    milestone="M2",
)
def test_t3_09_material_graph_and_sky_weather(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_09_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            atmos = host.client.call(
                "native_set_atmosphere",
                {"fog_density": 0.018, "godray_strength": 0.75},
            )
            assert float(atmos.get("godray_strength", 0.0)) > 0.5, atmos

            rain = host.client.call(
                "native_set_weather",
                {"preset": "rain", "hour": 16.5, "step_dt": 0.1},
            )
            assert float(rain.get("cloud_coverage", 0.0)) > 0.0, rain
            assert float(rain.get("surface_wetness", 0.0)) > 0.0, rain
            assert "solar_elevation_deg" in rain, rain

            snow = host.client.call(
                "native_set_weather",
                {"preset": "snow", "hour": 11.0, "step_dt": 0.2},
            )
            assert float(snow.get("snow_coverage", -1.0)) >= 0.0, snow

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert fr.get("gpu") is True, fr
            cap_path = iso.work / "t3_09_weather.png"
            cap = host.client.call("native_capture_png", {"path": str(cap_path), "frames": 1})
            assert cap_path.is_file() and cap_path.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", cap

            mat_tools = [t for t in ctx.caps.tools if "mat_graph" in t or "material_graph" in t]
            if not mat_tools:
                raise SkipPendingImpl("M2 F9 node-based material graph compiler RPC pending")

            compiled = host.client.call(
                mat_tools[0],
                {
                    "name": "T3ClearcoatSSS",
                    "shading_model": "clearcoat_sss",
                    "targets": ["wgsl", "hlsl", "dxil", "spirv"],
                },
            )
            assert isinstance(compiled, dict) and compiled.get("ok") is True, compiled
