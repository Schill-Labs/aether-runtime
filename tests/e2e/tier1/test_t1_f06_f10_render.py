"""Tier 1 isolated happy-path E2E tests for Features F6-F10 (AAA Rendering Pipeline).

Covers:
  - F6: GPU-Driven Virtualized Geometry (Meshlets, 2-Pass Hi-Z, Visbuffer)
  - F7: Bindless Virtual Texturing (UDIM + BC6H/BC7 LRU Cache)
  - F8: GPU Skinning, 52 Blendshapes & Dynamic BLAS Refit
  - F9: Node-Based Material Graph Compiler (WGSL/HLSL/DXIL/SPIR-V)
  - F10: Bruneton Physical Sky, Volumetric Clouds & Dynamic Weather
"""

from __future__ import annotations

import json
import math
import shutil
import sys
from pathlib import Path
from typing import Any

E2E_ROOT = Path(__file__).resolve().parent.parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    existing_public_paths,
    write_minimal_glb,
)
from lib.clients import HostHttpClient, HostProcess  # noqa: E402
from lib.inspectors import is_encrypted_apak, parse_apak_v1, verify_apak_v1_checksums  # noqa: E402
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402

PNG_MAGIC = b"\x89PNG\r\n\x1a\n"


def _tool_names(ctx: E2EContext, client: HostHttpClient) -> set[str]:
    names = set(ctx.caps.tools)
    try:
        tjson = client.tools_json()
        for entry in tjson.get("tools", []):
            if isinstance(entry, dict) and isinstance(entry.get("name"), str):
                names.add(entry["name"])
    except Exception:
        pass
    return names


def _assert_finite_vec(vec: Any, length: int = 3) -> None:
    assert isinstance(vec, list) and len(vec) == length, f"Expected vec{length}, got {vec!r}"
    for val in vec:
        assert isinstance(val, (int, float)) and math.isfinite(float(val)), f"Non-finite component in {vec!r}"


def _assert_png_file(path: Path, min_bytes: int = 64) -> bytes:
    assert path.is_file(), f"Expected PNG file at {path}"
    data = path.read_bytes()
    assert len(data) >= min_bytes, f"PNG file too small ({len(data)}B): {path}"
    assert data[:8] == PNG_MAGIC, f"Invalid PNG magic header in {path}: {data[:8]!r}"
    return data


# ---------------------------------------------------------------------------
# F6: GPU-Driven Virtualized Geometry (Meshlets, 2-Pass Hi-Z, Visbuffer)
# ---------------------------------------------------------------------------


@e2e_test(
    "T1_F06_01",
    tier=1,
    features=["F6"],
    title="F6: Import mesh asset, generate simplified LOD, and render GPU frame",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f06_01_import_and_generate_lod(ctx: E2EContext) -> None:
    pub = existing_public_paths(ctx.engine_root)
    lantern = pub["lantern_glb"]

    with ctx.new_isolated_env("t1_f06_01_") as iso:
        if lantern.is_file():
            asset_path = iso.path("Lantern.glb")
            shutil.copy2(lantern, asset_path)
        else:
            asset_path = write_minimal_glb(iso.path("tri.glb"))
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp = host.client.call(
                "native_import_asset",
                {"path": str(asset_path), "max_texture_dim": 256},
            )
            assert isinstance(imp.get("imported"), dict), imp
            assert int(imp.get("uploaded_maps", 0)) >= 0, imp

            lod = host.client.call("native_generate_lod", {"target_ratio": 0.4})
            before = int(lod.get("before_triangles", 0))
            after = int(lod.get("after_triangles", 0))
            assert before >= 1, lod
            assert after >= 1 and after <= before, lod
            if before > 10:
                assert after < before, f"Expected triangle reduction on high-poly mesh: {lod}"
                assert float(lod.get("reduction_pct", 0.0)) > 0.0, lod

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr
            assert int(fr.get("triangles", 0)) >= 1, fr
            assert int(fr.get("width", 0)) == 320 and int(fr.get("height", 0)) == 180, fr

            status = host.client.call("native_render_status", {})
            imp_status = status.get("imported_asset")
            assert isinstance(imp_status, dict) and int(imp_status.get("triangles", 0)) == after, status


@e2e_test(
    "T1_F06_02",
    tier=1,
    features=["F6"],
    title="F6: native_set_platform_target updates meshlet pixel error and hardware budgets",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f06_02_platform_target_meshlet_budgets(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f06_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None

            ultra = host.client.call("native_set_platform_target", {"target": "pc_dx12_ultra"})
            assert ultra.get("mesh_shaders") is True, ultra
            assert float(ultra.get("meshlet_pixel_error", 0.0)) == 1.0, ultra
            assert int(ultra.get("max_vram_mb", 0)) == 12288, ultra
            assert ultra.get("hardware_rt") is True, ultra

            sw2 = host.client.call("native_set_platform_target", {"target": "switch2_handheld"})
            assert sw2.get("mesh_shaders") is True, sw2
            assert float(sw2.get("meshlet_pixel_error", 0.0)) > float(ultra["meshlet_pixel_error"]), sw2
            assert int(sw2.get("max_vram_mb", 0)) < int(ultra["max_vram_mb"]), sw2

            sw1 = host.client.call("native_set_platform_target", {"target": "switch_handheld"})
            assert sw1.get("mesh_shaders") is False, sw1
            assert float(sw1.get("meshlet_pixel_error", 0.0)) >= 2.5, sw1


@e2e_test(
    "T1_F06_03",
    tier=1,
    features=["F6"],
    title="F6: Multi-entity scene render reports positive meshlet_count in live profiler",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f06_03_live_profiler_meshlet_count(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f06_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for idx in range(3):
                sg = host.client.call(
                    "native_scene_graph",
                    {
                        "action": "spawn",
                        "name": f"MeshletProp_{idx}",
                        "pos": [float(idx) * 2.0 - 2.0, 0.5, -3.0],
                    },
                )
                assert sg.get("ok") is True, sg

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr

            prof = host.client.call("native_live_profiler", {})
            assert prof.get("ok") is True, prof
            assert int(prof.get("entity_count", 0)) >= 4, prof
            assert int(prof.get("meshlet_count", 0)) >= 4 * 64, prof
            assert float(prof.get("vram_mb", 0.0)) > 0.0, prof


@e2e_test(
    "T1_F06_04",
    tier=1,
    features=["F6"],
    title="F6: Visibility buffer pass and GPU meshlet culling control",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f06_04_visbuffer_and_meshlet_culling(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f06_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(sorted(tools))).lower()

            visbuf_tokens = ("visbuffer", "visibility_buffer", "meshlet_culling", "native_visbuffer")
            if not any(tok in blob for tok in visbuf_tokens):
                raise SkipPendingImpl("M2 pending: Visibility Buffer & GPU meshlet culling not yet exposed by host")

            if "native_visbuffer_config" in tools:
                cfg = host.client.call("native_visbuffer_config", {"enabled": True, "meshlet_culling": True})
                assert cfg.get("ok") is True, cfg

            host.client.call("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": -3.0})
            png_path = iso.path("f06_04_visbuf.png")
            cap = host.client.call("native_capture_png", {"frames": 2, "path": str(png_path)})
            _assert_png_file(png_path)
            assert cap.get("quality", {}).get("gates_pass") is True, cap
            st_after = host.client.call("native_render_status", {})
            assert st_after.get("visbuffer_active") is True or (
                st_after.get("visbuffer_active") is not False
                and (
                    st_after.get("visibility_buffer_active") is True
                    or float(st_after.get("visbuffer_triangles", 0) or 0) > 0
                    or float(st_after.get("visbuffer_meshlets", 0) or 0) > 0
                    or float(st_after.get("visbuffer_pixels", 0) or 0) > 0
                )
            ), st_after


@e2e_test(
    "T1_F06_05",
    tier=1,
    features=["F6"],
    title="F6: 2-pass Hi-Z occlusion culling and disocclusion telemetry",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f06_05_two_pass_hiz_occlusion_stats(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f06_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            prof = host.client.call("native_live_profiler", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(prof) + json.dumps(sorted(tools))).lower()

            hiz_tokens = ("hiz_culled", "hi_z", "two_pass_hiz", "hiz_occlusion")
            if not any(tok in blob for tok in hiz_tokens):
                raise SkipPendingImpl("M2 pending: 2-pass Hi-Z occlusion culling stats not yet exposed by host")

            # Spawn near occluder and distant occluded object, render, then check culled telemetry
            host.client.call("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": -1.5, "scale": 3.0})
            host.client.call("spawn", {"kind": "orb", "x": 0.0, "y": 0.5, "z": -8.0, "scale": 0.5})
            host.client.call("native_render_frame", {"frames": 3})
            prof_occluded = host.client.call("native_live_profiler", {})
            assert prof_occluded.get("hiz_occlusion_active") is not False, prof_occluded
            assert prof_occluded.get("two_pass_hiz_active") is not False, prof_occluded
            if "hiz_culled_meshlets" in prof_occluded and prof_occluded["hiz_culled_meshlets"] is not None:
                culled_val = int(prof_occluded["hiz_culled_meshlets"])
            elif "occluded_meshlets" in prof_occluded and prof_occluded["occluded_meshlets"] is not None:
                culled_val = int(prof_occluded["occluded_meshlets"])
            else:
                raise AssertionError(
                    f"Missing hiz_culled_meshlets/occluded_meshlets telemetry in profiler: {prof_occluded!r}"
                )
            assert culled_val > 0, f"Expected Hi-Z occlusion pass to cull occluded meshlets: {prof_occluded!r}"

            # Disocclude by orbiting camera sideways and verify render completes cleanly
            host.client.call("native_fly_camera", {"orbit_yaw": 1.2})
            fr_disocc = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr_disocc.get("frames", 0)) == 2, fr_disocc


# ---------------------------------------------------------------------------
# F7: Bindless Virtual Texturing (UDIM + BC6H/BC7 LRU Cache)
# ---------------------------------------------------------------------------


@e2e_test(
    "T1_F07_01",
    tier=1,
    features=["F7"],
    title="F7: Import multi-map PBR asset uploads textures and passes capture quality gates",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f07_01_import_pbr_textures_and_capture(ctx: E2EContext) -> None:
    pub = existing_public_paths(ctx.engine_root)
    lantern = pub["lantern_glb"]

    with ctx.new_isolated_env("t1_f07_01_") as iso:
        if lantern.is_file():
            asset_path = iso.path("Lantern.glb")
            shutil.copy2(lantern, asset_path)
        else:
            asset_path = write_minimal_glb(iso.path("tri.glb"))
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp = host.client.call(
                "native_import_asset",
                {"path": str(asset_path), "max_texture_dim": 256},
            )
            uploaded_maps = int(imp.get("uploaded_maps", 0))
            if lantern.is_file():
                assert uploaded_maps >= 1, f"Expected uploaded PBR maps for Lantern.glb: {imp}"
            assert isinstance(imp.get("camera"), dict), imp

            png_path = iso.path("f07_01_import.png")
            cap = host.client.call("native_capture_png", {"frames": 2, "path": str(png_path)})
            _assert_png_file(png_path)
            qual = cap.get("quality", {})
            assert qual.get("gates_pass") is True, cap
            assert int(qual.get("unique_rgb_bins", 0)) > 1, cap


@e2e_test(
    "T1_F07_02",
    tier=1,
    features=["F7"],
    title="F7: native_generate_pbr_building uploads multi-material textures to GPU",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f07_02_pbr_building_upload_gpu(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f07_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            bld = host.client.call(
                "native_generate_pbr_building",
                {
                    "kind": "cabin",
                    "origin": [0.0, 0.0, -3.5],
                    "yaw": 0.25,
                    "texture_dim": 64,
                    "upload_gpu": True,
                },
            )
            assert bld.get("ok") is True, bld
            assert bld.get("kind") == "cabin", bld
            assert int(bld.get("parts", 0)) >= 3, bld
            assert int(bld.get("triangles", 0)) > 0, bld
            assert int(bld.get("texture_dim", 0)) == 64, bld
            mats = bld.get("materials", [])
            assert isinstance(mats, list) and len(mats) >= 3, bld

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr

            png_path = iso.path("f07_02_cabin.png")
            cap = host.client.call("native_capture_png", {"frames": 1, "path": str(png_path)})
            _assert_png_file(png_path)
            assert int(cap.get("png_bytes", 0)) > 100, cap


@e2e_test(
    "T1_F07_03",
    tier=1,
    features=["F7"],
    title="F7: native_cook_and_package compresses textures to BC7 with VRAM savings telemetry",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f07_03_cook_bc7_vram_savings(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f07_03_") as iso:
        cook_dir = iso.cook_out / "f07_03_pkg"
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            cook = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cook.get("ok") is True and cook.get("verified") is True, cook
            raw_bytes = int(cook.get("vram_uncompressed_bytes", 0))
            bc7_bytes = int(cook.get("vram_bc7_bytes", 0))
            assert raw_bytes > 0 and bc7_bytes > 0, cook
            assert bc7_bytes < raw_bytes, cook
            assert float(cook.get("vram_savings_ratio", 0.0)) >= 3.0, cook

            apak_path = cook_dir / "game.apak"
            assert apak_path.is_file(), f"Missing cooked apak: {apak_path}"
            assert is_encrypted_apak(apak_path) is False
            bundle = parse_apak_v1(apak_path)
            assert any(e.name.endswith(".bc7") for e in bundle.entries), [e.name for e in bundle.entries]
            ok, errs = verify_apak_v1_checksums(apak_path)
            assert ok and not errs, errs

            prof = host.client.call("native_live_profiler", {})
            assert prof.get("ok") is True, prof
            assert float(prof.get("vram_bc7_mb", 0.0)) < float(prof.get("vram_uncompressed_mb", 0.0)), prof
            assert float(prof.get("bc7_savings_pct", 0.0)) > 50.0, prof


@e2e_test(
    "T1_F07_04",
    tier=1,
    features=["F7"],
    title="F7: Bindless descriptor arrays and UDIM + BC6H virtual texturing support",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f07_04_bindless_vtex_udim_bc6h(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f07_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            prof = host.client.call("native_live_profiler", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(prof) + json.dumps(sorted(tools))).lower()

            vtex_tokens = ("vtex", "virtual_textur", "udim", "bc6h", "bindless_active")
            if not any(tok in blob for tok in vtex_tokens):
                raise SkipPendingImpl("M2 pending: Bindless VTex UDIM/BC6H LRU cache not yet exposed by host")

            if "native_vtex_config" in tools:
                cfg = host.client.call("native_vtex_config", {"udim": True, "bc6h": True})
                assert cfg.get("ok") is True, cfg

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr
            st_after = host.client.call("native_render_status", {})
            assert st_after.get("bindless_active") is True, st_after
            assert (
                st_after.get("vtex_active") is True
                or (
                    st_after.get("vtex_active") is not False
                    and float(st_after.get("vtex_pages_allocated", 0) or 0) > 0
                )
            ), st_after


@e2e_test(
    "T1_F07_05",
    tier=1,
    features=["F7"],
    title="F7: Virtual texture LRU page cache obeys fixed VRAM budget under tile pressure",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f07_05_vtex_vram_budget_lru(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f07_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            prof = host.client.call("native_live_profiler", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(prof) + json.dumps(sorted(tools))).lower()

            budget_tokens = ("vtex_budget", "vtex_resident", "vtex_cache", "native_vtex_budget")
            if not any(tok in blob for tok in budget_tokens):
                raise SkipPendingImpl("M2 pending: Bindless VTex VRAM budget & LRU page cache not yet exposed")

            if "native_vtex_config" in tools:
                cfg = host.client.call("native_vtex_config", {"vram_budget_mb": 64})
                assert cfg.get("ok") is True, cfg
            for yaw in (0.0, 0.4, 0.8):
                host.client.call("native_fly_camera", {"orbit_yaw": yaw})
                host.client.call("native_render_frame", {"frames": 1})
            prof_after = host.client.call("native_live_profiler", {})
            assert "vtex_resident_mb" in prof_after and prof_after["vtex_resident_mb"] is not None, prof_after
            assert "vtex_budget_mb" in prof_after and prof_after["vtex_budget_mb"] is not None, prof_after
            resident_mb = float(prof_after["vtex_resident_mb"])
            budget_mb = float(prof_after["vtex_budget_mb"])
            assert math.isfinite(resident_mb) and math.isfinite(budget_mb), prof_after
            assert budget_mb > 0.0, prof_after
            assert 0.0 <= resident_mb <= budget_mb, prof_after


# ---------------------------------------------------------------------------
# F8: GPU Skinning, 52 Blendshapes & Dynamic BLAS Refit
# ---------------------------------------------------------------------------


@e2e_test(
    "T1_F08_01",
    tier=1,
    features=["F8"],
    title="F8: native_anim_editor loads biped_shooter rig preset and evaluates finite joint transforms",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f08_01_anim_editor_preset_and_evaluate(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f08_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            loaded = host.client.call(
                "native_anim_editor",
                {"action": "load_preset", "preset": "biped_shooter"},
            )
            assert loaded.get("ok") is True, loaded
            assert loaded.get("preset") == "biped_shooter", loaded
            bone_count = int(loaded.get("bone_count", 0))
            assert bone_count > 10, loaded

            ev = host.client.call(
                "native_anim_editor",
                {"action": "evaluate", "time_s": 0.25, "dt_s": 1.0 / 60.0},
            )
            assert ev.get("ok") is True, ev
            joints = ev.get("joints", [])
            assert isinstance(joints, list) and len(joints) == bone_count, ev
            for joint in joints:
                assert isinstance(joint.get("name"), str) and joint["name"], joint
                _assert_finite_vec(joint.get("world_pos"), 3)


@e2e_test(
    "T1_F08_02",
    tier=1,
    features=["F8"],
    title="F8: native_anim_editor set_facs sets 52-channel ARKit blendshape weights",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f08_02_anim_editor_set_facs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f08_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("native_anim_editor", {"action": "load_preset", "preset": "action_rpg_hero"})

            target_weights = {
                "jawOpen": 0.85,
                "mouthSmileLeft": 0.60,
                "eyeBlinkRight": 0.40,
            }
            res = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "weights": target_weights},
            )
            assert res.get("ok") is True, res
            active = res.get("active_facs", [])
            assert isinstance(active, list) and len(active) >= 3, res

            by_channel = {entry["channel"]: float(entry["weight"]) for entry in active}
            for ch, expected in target_weights.items():
                assert ch in by_channel, f"Missing FACS channel {ch} in {by_channel}"
                assert abs(by_channel[ch] - expected) < 1e-3, f"{ch}: {by_channel[ch]} != {expected}"


@e2e_test(
    "T1_F08_03",
    tier=1,
    features=["F8"],
    title="F8: native_character_ai drives FACS morphs, lip-sync, and Idle -> Run state transition",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f08_03_character_ai_facs_and_locomotion(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f08_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            idle = host.client.call(
                "native_character_ai",
                {
                    "dt": 1.0 / 60.0,
                    "speed": 0.0,
                    "facs": {"jawOpen": 0.5, "browInnerUp": 0.7},
                    "phonemes": [{"time": 0.0, "phoneme": "a"}, {"time": 0.12, "phoneme": "o"}],
                    "lip_sync_time": 0.02,
                },
            )
            assert idle.get("ok") is True, idle
            assert idle.get("anim_state") == "Idle", idle
            assert int(idle.get("active_facs_channels", 0)) >= 2, idle
            assert int(idle.get("pose_joints", 0)) >= 3, idle

            run = host.client.call(
                "native_character_ai",
                {
                    "dt": 1.0 / 60.0,
                    "speed": 1.5,
                    "facs": {"browOuterUpLeft": 0.65},
                    "phonemes": [{"time": 0.0, "phoneme": "e"}],
                    "lip_sync_time": 0.01,
                    "desired_move": [0.5, 0.0, 0.0],
                },
            )
            assert run.get("ok") is True, run
            assert run.get("anim_state") == "Run", run
            assert int(run.get("active_facs_channels", 0)) >= 4, run
            assert run.get("foot_ik_reached") is True, run
            _assert_finite_vec(run.get("foot_ik_end"), 3)


@e2e_test(
    "T1_F08_04",
    tier=1,
    features=["F8"],
    title="F8: GPU compute skeletal skinning and 52 ARKit blendshape morph pass",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f08_04_gpu_compute_skinning_and_morphs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f08_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(sorted(tools))).lower()

            skin_tokens = ("gpu_skinning", "upload_skinning_frame", "compute_skinning", "skinning_rt")
            if not any(tok in blob for tok in skin_tokens):
                raise SkipPendingImpl("M2 pending: GPU compute skinning & 52 ARKit morph targets not yet exposed")

            did_upload = False
            if "upload_skinning_frame" in tools:
                res = host.client.call(
                    "upload_skinning_frame",
                    {"entity_id": 1, "morph_weights": [0.5] + [0.0] * 51},
                )
                assert res.get("ok") is True, res
                did_upload = True
            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr
            st_after = host.client.call("native_render_status", {})
            assert st_after.get("gpu_skinning_active") is not False, st_after
            assert st_after.get("compute_skinning_active") is not False, st_after
            assert st_after.get("gpu_skinning") is not False, st_after
            assert (
                did_upload
                or st_after.get("gpu_skinning_active") is True
                or st_after.get("compute_skinning_active") is True
                or st_after.get("gpu_skinning") is True
                or int(st_after.get("skinning_dispatches", 0) or 0) > 0
                or int(st_after.get("skinned_vertices", 0) or 0) > 0
            ), st_after


@e2e_test(
    "T1_F08_05",
    tier=1,
    features=["F8"],
    title="F8: Dynamic RT BLAS AllowUpdate refit tracks animated pose silhouette",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f08_05_dynamic_rt_blas_refit(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f08_05_") as iso:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            request_timeout=ctx.timeout,
        ) as probe_host:
            assert probe_host.client is not None
            tools = _tool_names(ctx, probe_host.client)
            intro = probe_host.client.introspect()
            status = probe_host.client.call("native_render_status", {})
            prof = probe_host.client.call("native_live_profiler", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(prof) + json.dumps(sorted(tools))).lower()

            blas_tokens = ("blas_refit", "allow_update_blas", "rt_blas_refit")
            if not any(tok in blob for tok in blas_tokens):
                raise SkipPendingImpl("M2 pending: Dynamic RT BLAS refit (AllowUpdate) not yet exposed by host")

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            ray_shadows=True,
            startup_timeout=max(45.0, ctx.timeout),
            request_timeout=ctx.timeout,
            log_prefix="host_rt",
        ) as host:
            assert host.client is not None
            host.client.call("native_anim_editor", {"action": "load_preset", "preset": "biped_shooter"})
            png_a = iso.path("f08_05_pose_a.png")
            host.client.call("native_anim_editor", {"action": "evaluate", "time_s": 0.0})
            host.client.call("native_capture_png", {"frames": 2, "path": str(png_a)})

            png_b = iso.path("f08_05_pose_b.png")
            host.client.call("native_anim_editor", {"action": "evaluate", "time_s": 0.5})
            host.client.call("native_capture_png", {"frames": 2, "path": str(png_b)})

            prof_after = host.client.call("native_live_profiler", {})
            assert prof_after.get("blas_refit_active") is not False, prof_after
            assert prof_after.get("rt_blas_refit") is not False, prof_after
            assert "blas_refit_ms" in prof_after and prof_after["blas_refit_ms"] is not None, prof_after
            refit_ms = float(prof_after["blas_refit_ms"])
            assert math.isfinite(refit_ms) and refit_ms >= 0.0, prof_after
            assert (
                refit_ms > 0.0
                or prof_after.get("blas_refit_active") is True
                or int(prof_after.get("blas_refit_count", 0) or 0) > 0
            ), prof_after
            assert _assert_png_file(png_a) != _assert_png_file(png_b)


# ---------------------------------------------------------------------------
# F9: Node-Based Material Graph Compiler (WGSL/HLSL/DXIL/SPIR-V)
# ---------------------------------------------------------------------------


@e2e_test(
    "T1_F09_01",
    tier=1,
    features=["F9"],
    title="F9: native_spawn_photoreal_item synthesizes PBR texture sets and SSS/clearcoat metadata",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f09_01_photoreal_material_synthesis_and_extras(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f09_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            dim = 64
            expected_bytes = dim * dim * 4

            skin = host.client.call(
                "native_spawn_photoreal_item",
                {"material": "human_skin_pores", "texture_dim": dim, "seed": 42},
            )
            assert skin.get("ok") is True, skin
            assert skin.get("material") == "human_skin_pores", skin
            assert int(skin.get("texture_dim", 0)) == dim, skin
            assert int(skin.get("albedo_bytes", 0)) == expected_bytes, skin
            assert int(skin.get("normal_bytes", 0)) == expected_bytes, skin
            assert int(skin.get("metallic_roughness_bytes", 0)) == expected_bytes, skin
            assert float(skin.get("sss_strength", 0.0)) > 0.5, skin

            for mat_req, mat_canonical in (
                ("ripstop_fabric", "ripstop_tactical_fabric"),
                ("wet_asphalt", "wet_asphalt"),
            ):
                item = host.client.call(
                    "native_spawn_photoreal_item",
                    {"material": mat_req, "texture_dim": dim, "seed": 7},
                )
                assert item.get("ok") is True, item
                assert item.get("material") == mat_canonical, item
                assert int(item.get("albedo_bytes", 0)) == expected_bytes, item
                assert float(item.get("clearcoat", -1.0)) >= 0.0, item


@e2e_test(
    "T1_F09_02",
    tier=1,
    features=["F9"],
    title="F9: World-space projected decals and AgX cinema post render cleanly",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f09_02_projected_decals_and_agx_post(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f09_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            ultra = host.client.call(
                "native_ultra_render_config",
                {"cinema_post": True, "tone_map": "agx", "agx_punch": 1.1, "bloom_intensity": 0.25},
            )
            assert ultra.get("ok") is True and ultra.get("cinema_post") is True, ultra

            post = host.client.call(
                "native_set_cinematic_post",
                {
                    "dof_focus_distance": 5.0,
                    "dof_aperture": 0.4,
                    "decals": [
                        {
                            "center": [0.0, 0.0, -2.0],
                            "radius": 1.2,
                            "normal": [0.0, 1.0, 0.0],
                            "opacity": 0.85,
                            "color": [0.85, 0.25, 0.12],
                            "emissive": 0.4,
                        }
                    ],
                },
            )
            assert abs(float(post.get("dof_focus_distance", 0.0)) - 5.0) < 1e-4, post

            png_path = iso.path("f09_02_decals.png")
            cap = host.client.call("native_capture_png", {"frames": 2, "path": str(png_path)})
            _assert_png_file(png_path)
            assert int(cap.get("width", 0)) == 320 and int(cap.get("height", 0)) == 180, cap


@e2e_test(
    "T1_F09_03",
    tier=1,
    features=["F9"],
    title="F9: Built-in PBR/emissive/transmissive material presets update world_hash and render",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f09_03_builtin_material_presets(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f09_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            sp = host.client.call("spawn", {"kind": "orb", "x": 0.0, "y": 1.0, "z": -3.0, "tag": "mat_probe"})
            ent_id = int(sp["id"])

            hashes: list[str] = []
            for preset in ("metal_dark", "gold_emit", "teal_glass"):
                mat_res = host.client.call("set_material", {"id": ent_id, "material": preset})
                assert mat_res.get("material") == preset, mat_res
                wh = host.client.call("world_hash", {})
                hashes.append(str(wh.get("hash", "")))

            assert len(set(hashes)) == 3, f"Expected distinct world hashes across material presets: {hashes}"
            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr
            assert int(fr.get("instances", 0)) >= 1, fr


@e2e_test(
    "T1_F09_04",
    tier=1,
    features=["F9"],
    title="F9: Node-based Material Graph runtime authoring and assignment",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f09_04_material_graph_authoring(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f09_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            mat_tools = sorted(t for t in tools if "material_graph" in t or "mat_graph" in t)
            if not mat_tools and "material_graph" not in json.dumps(intro).lower():
                raise SkipPendingImpl("M2 pending: node-based Material Graph Compiler not yet exposed by host")

            tool_name = "native_material_graph" if "native_material_graph" in mat_tools else (
                mat_tools[0] if mat_tools else "native_material_graph"
            )
            graph_res = host.client.call(
                tool_name,
                {
                    "name": "T1_CoatGraph",
                    "nodes": [
                        {"id": 1, "kind": "ConstantColor", "value": [0.85, 0.22, 0.15, 1.0]},
                        {"id": 2, "kind": "Scalar", "value": 0.9},
                    ],
                    "shading_model": "clearcoat",
                },
            )
            assert graph_res.get("ok") is True, graph_res
            png_path = iso.path("f09_04_matgraph.png")
            cap = host.client.call("native_capture_png", {"frames": 2, "path": str(png_path)})
            _assert_png_file(png_path)
            assert cap.get("quality", {}).get("gates_pass") is True, cap


@e2e_test(
    "T1_F09_05",
    tier=1,
    features=["F9"],
    title="F9: Material Graph Compiler emits WGSL/HLSL/DXIL/SPIR-V for advanced shading models",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f09_05_material_graph_shader_targets_and_models(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f09_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            comp_tools = sorted(
                t for t in tools if "compile_material_graph" in t or "material_graph" in t or "mat_graph" in t
            )
            if not comp_tools:
                raise SkipPendingImpl(
                    "M2 pending: Material Graph WGSL/HLSL/DXIL/SPIR-V compiler targets not yet exposed"
                )

            compile_preferred = [t for t in comp_tools if "compile_material_graph" in t]
            tool_name = compile_preferred[0] if compile_preferred else comp_tools[0]
            for model in ("subsurface_skin", "marschner_hair", "cloth_sheen", "clearcoat", "volumetric_water"):
                compiled = host.client.call(
                    tool_name,
                    {
                        "name": f"Graph_{model}",
                        "shading_model": model,
                        "targets": ["wgsl", "hlsl", "dxil", "spirv"],
                    },
                )
                assert compiled.get("ok") is True, f"{model} failed: {compiled}"
                assert isinstance(compiled.get("wgsl"), str) and compiled["wgsl"].strip(), (
                    f"Empty WGSL for {model}: {compiled}"
                )
                assert isinstance(compiled.get("hlsl"), str) and compiled["hlsl"].strip(), (
                    f"Empty HLSL for {model}: {compiled}"
                )
                if ctx.caps.has_dxc:
                    assert int(compiled.get("dxil_bytes") or 0) > 0 or bool(compiled.get("dxil")), compiled
                assert int(compiled.get("spirv_words") or 0) > 0 or bool(compiled.get("spirv")), compiled


# ---------------------------------------------------------------------------
# F10: Bruneton Physical Sky, Volumetric Clouds & Dynamic Weather
# ---------------------------------------------------------------------------


@e2e_test(
    "T1_F10_01",
    tier=1,
    features=["F10"],
    title="F10: Astronomical time-of-day updates solar elevation and sky luminance (noon vs night)",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f10_01_time_of_day_noon_vs_night(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f10_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            noon = host.client.call(
                "native_set_weather",
                {"preset": "clear", "hour": 12.0, "latitude_deg": 40.0, "transition_seconds": 0.0, "step_dt": 0.2},
            )
            assert float(noon.get("solar_elevation_deg", -90.0)) > 10.0, noon
            assert float(noon.get("sun_intensity", 0.0)) > 0.5, noon

            noon_png = iso.path("f10_01_noon.png")
            noon_cap = host.client.call("native_capture_png", {"frames": 2, "path": str(noon_png)})
            _assert_png_file(noon_png)

            night = host.client.call(
                "native_set_weather",
                {"preset": "clear", "hour": 22.0, "latitude_deg": 40.0, "transition_seconds": 0.0, "step_dt": 0.2},
            )
            assert float(night.get("solar_elevation_deg", 90.0)) < 0.0, night
            assert float(night.get("sun_intensity", 99.0)) < float(noon["sun_intensity"]), night

            night_png = iso.path("f10_01_night.png")
            night_cap = host.client.call("native_capture_png", {"frames": 2, "path": str(night_png)})
            _assert_png_file(night_png)

            assert noon_cap.get("sha256") != night_cap.get("sha256"), "Noon and night captures unexpectedly identical"


@e2e_test(
    "T1_F10_02",
    tier=1,
    features=["F10"],
    title="F10: Rain weather preset accumulates surface wetness, puddles, and volumetric clouds",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f10_02_rain_wetness_puddles_clouds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f10_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            rain = host.client.call(
                "native_set_weather",
                {"preset": "rain", "hour": 15.0, "transition_seconds": 0.0, "step_dt": 2.0},
            )
            assert float(rain.get("surface_wetness", 0.0)) > 0.0, rain
            assert float(rain.get("puddle_level", 0.0)) > 0.0, rain
            assert float(rain.get("cloud_coverage", 0.0)) > 0.8, rain
            assert float(rain.get("wind_speed_mps", 0.0)) > 5.0, rain

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr


@e2e_test(
    "T1_F10_03",
    tier=1,
    features=["F10"],
    title="F10: Snow and thunderstorm presets drive snow accumulation, dense clouds, and wind",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f10_03_snow_and_thunderstorm_weather(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f10_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            snow = host.client.call(
                "native_set_weather",
                {"preset": "snow", "hour": 11.0, "transition_seconds": 0.0, "step_dt": 2.0},
            )
            assert float(snow.get("snow_coverage", 0.0)) > 0.0, snow
            assert float(snow.get("wind_speed_mps", 0.0)) > 0.0, snow

            storm = host.client.call(
                "native_set_weather",
                {"preset": "thunderstorm", "hour": 16.5, "transition_seconds": 0.0, "step_dt": 1.0},
            )
            assert float(storm.get("cloud_coverage", 0.0)) >= 0.95, storm
            assert float(storm.get("wind_speed_mps", 0.0)) >= 10.0, storm
            assert float(storm.get("lightning_flash", -1.0)) >= 0.0, storm

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert int(fr.get("frames", 0)) == 2, fr


@e2e_test(
    "T1_F10_04",
    tier=1,
    features=["F10"],
    title="F10: native_set_atmosphere and local_fog_volumes configure volumetric fog, godrays, and bloom",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f10_04_atmosphere_and_local_fog_volumes(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f10_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            atmo = host.client.call(
                "native_set_atmosphere",
                {
                    "fog_density": 0.04,
                    "fog_height_falloff": 0.08,
                    "fog_color": [0.6, 0.72, 0.85],
                    "bloom_intensity": 0.35,
                    "godray_strength": 0.6,
                },
            )
            assert abs(float(atmo.get("fog_density", 0.0)) - 0.04) < 1e-4, atmo
            assert abs(float(atmo.get("godray_strength", 0.0)) - 0.6) < 1e-4, atmo
            assert abs(float(atmo.get("bloom_intensity", 0.0)) - 0.35) < 1e-4, atmo

            post = host.client.call(
                "native_set_cinematic_post",
                {
                    "local_fog_volumes": [
                        {
                            "center": [0.0, 1.0, -3.0],
                            "radius": 3.0,
                            "color": [0.7, 0.8, 0.9],
                            "density": 0.4,
                        }
                    ]
                },
            )
            assert isinstance(post, dict), post

            png_path = iso.path("f10_04_atmo.png")
            cap = host.client.call("native_capture_png", {"frames": 2, "path": str(png_path)})
            _assert_png_file(png_path)
            assert int(cap.get("png_bytes", 0)) > 100, cap


@e2e_test(
    "T1_F10_05",
    tier=1,
    features=["F10"],
    title="F10: Bruneton precomputed atmospheric transmittance, multi-scattering, and sky-view LUTs",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f10_05_bruneton_physical_sky_luts(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f10_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_names(ctx, host.client)
            intro = host.client.introspect()
            status = host.client.call("native_render_status", {})
            prof = host.client.call("native_live_profiler", {})
            blob = (json.dumps(intro) + json.dumps(status) + json.dumps(prof) + json.dumps(sorted(tools))).lower()

            bruneton_tokens = (
                "bruneton",
                "atmosphere_lut",
                "transmittance_lut",
                "multiscattering_lut",
                "sky_view_lut",
            )
            if not any(tok in blob for tok in bruneton_tokens):
                raise SkipPendingImpl("M2 pending: Bruneton precomputed atmospheric sky LUTs not yet exposed")

            for hour in (6.5, 13.0, 18.5):
                w = host.client.call("native_set_weather", {"preset": "clear", "hour": hour, "step_dt": 0.1})
                assert "solar_elevation_deg" in w, w
                fr = host.client.call("native_render_frame", {"frames": 1})
                assert int(fr.get("frames", 0)) == 1, fr
            st_after = host.client.call("native_render_status", {})
            assert (
                st_after.get("bruneton_sky_active") is True
                or (
                    st_after.get("bruneton_sky_active") is not False
                    and st_after.get("bruneton_luts_ready") is True
                )
            ), st_after
