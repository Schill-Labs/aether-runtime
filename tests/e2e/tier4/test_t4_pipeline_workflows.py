"""Tier 4 Real-World Pipeline Scenarios T4_P_01..T4_P_10 covering Features P01..P17."""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import tomllib
import uuid
from pathlib import Path
from typing import Any

E2E_ROOT = Path(__file__).resolve().parents[1]
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    build_ai_provenance_dict,
    create_aetherport_bundle,
    create_mock_forge3d_dir,
    create_unity_project_fixture,
    write_aether_meta,
    write_aether_project_json,
    write_aether_scene_text,
    write_ai_provenance_fixture,
    write_heightfield_png16,
    write_ink_json,
    write_invalid_gltf,
    write_ldtk_json,
    write_minimal_flac,
    write_minimal_glb,
    write_minimal_ogg,
    write_minimal_opus,
    write_minimal_wav,
    write_splatmap_rgba_png,
    write_tiled_tmj,
    write_trenchbroom_map,
    write_yarn_script,
)
from lib.clients import (  # noqa: E402
    CookProcess,
    HostProcess,
    HostRpcError,
    McpStdioClient,
    PlayerProcess,
    StudioProcess,
)
from lib.inspectors import (  # noqa: E402
    audit_release_dir_no_leaks,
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


def _devshell_has_blender(engine_root: Path) -> bool:
    repo_root = engine_root.parent
    ps1 = repo_root / "DevShell.ps1"
    cmd = repo_root / "DevShell.cmd"
    ps1_text = ps1.read_text(encoding="utf-8", errors="replace") if ps1.is_file() else ""
    cmd_text = cmd.read_text(encoding="utf-8", errors="replace") if cmd.is_file() else ""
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


def _blender_create_character_blend(blender_exe: Path, blend_out: Path, env: dict[str, str]) -> None:
    """Author a minimal rigged character .blend (root/Hips/Spine + NLA clip + ORM material) via Blender 5.2."""
    script_path = blend_out.parent / f"make_{blend_out.stem}.py"
    blend_posix = blend_out.resolve().as_posix()
    script = "\n".join(
        [
            "import bpy",
            "bpy.ops.wm.read_factory_settings(use_empty=True)",
            "bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, 0.0, 0.5))",
            "mesh_obj = bpy.context.active_object",
            "mesh_obj.name = 'CharacterMesh'",
            "mat = bpy.data.materials.new(name='CharacterORM')",
            "mat.use_nodes = True",
            "mesh_obj.data.materials.append(mat)",
            "bpy.ops.object.armature_add(enter_editmode=True, location=(0.0, 0.0, 0.0))",
            "arm_obj = bpy.context.active_object",
            "arm_obj.name = 'CharacterRig'",
            "eb = arm_obj.data.edit_bones",
            "root_b = eb[0]",
            "root_b.name = 'root'",
            "root_b.head = (0.0, 0.0, 0.0)",
            "root_b.tail = (0.0, 0.0, 0.25)",
            "hips_b = eb.new('Hips')",
            "hips_b.parent = root_b",
            "hips_b.head = (0.0, 0.0, 0.25)",
            "hips_b.tail = (0.0, 0.0, 0.55)",
            "spine_b = eb.new('Spine')",
            "spine_b.parent = hips_b",
            "spine_b.head = (0.0, 0.0, 0.55)",
            "spine_b.tail = (0.0, 0.0, 0.95)",
            "bpy.ops.object.mode_set(mode='OBJECT')",
            "vg = mesh_obj.vertex_groups.new(name='Hips')",
            "vg.add(list(range(len(mesh_obj.data.vertices))), 1.0, 'REPLACE')",
            "mod = mesh_obj.modifiers.new(name='Armature', type='ARMATURE')",
            "mod.object = arm_obj",
            "mesh_obj.parent = arm_obj",
            "arm_obj.animation_data_create()",
            "act = bpy.data.actions.new(name='RunLoop')",
            "arm_obj.animation_data.action = act",
            "pb = arm_obj.pose.bones['Hips']",
            "pb.location = (0.0, 0.0, 0.0)",
            "pb.keyframe_insert(data_path='location', frame=1)",
            "pb.location = (0.0, 0.1, 0.0)",
            "pb.keyframe_insert(data_path='location', frame=12)",
            "tr = arm_obj.animation_data.nla_tracks.new()",
            "tr.name = 'RunTrack'",
            "tr.strips.new('RunLoop', 1, act)",
            "arm_obj.animation_data.action = None",
            f"bpy.ops.wm.save_as_mainfile(filepath='{blend_posix}')",
        ]
    )
    script_path.write_text(script + "\n", encoding="utf-8")
    proc = subprocess.run(
        [str(blender_exe), "-b", "--factory-startup", "--python", str(script_path)],
        env=env,
        capture_output=True,
        text=True,
        timeout=30.0,
        check=False,
    )
    assert proc.returncode == 0 and blend_out.is_file(), f"{proc.stdout}\n{proc.stderr}"


# ===========================================================================
# Tier 4 Real-World Pipeline Workflows (T4_P_01 .. T4_P_10)
# ===========================================================================


@e2e_test(
    id="T4_P_01",
    tier=4,
    features=["P03", "P06", "P11", "P15"],
    title="Greybox-to-Engine TrenchBroom & LDtk Level Ingest + Navmesh + Collision",
    requires=("has_host", "has_blender", "has_blender_export_script"),
    milestone="M5",
)
def test_t4_p_01_greybox_level_ingest_navmesh_collision(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env(prefix="aether_t4_p_01_") as iso:
        level_dir = iso.work / "levels"
        tb_map = write_trenchbroom_map(level_dir / "greybox_arena.map")
        ldtk_p = write_ldtk_json(level_dir / "dungeon_2d.ldtk")
        tmj_p = write_tiled_tmj(level_dir / "overworld.tmj")
        hf_p = write_heightfield_png16(level_dir / "terrain_h16.png", width=16, height=16)
        splat_p = write_splatmap_rgba_png(level_dir / "terrain_splat.png", width=16, height=16)
        map_uid = str(uuid.uuid4())
        meta_p = write_aether_meta(level_dir / "greybox_arena.map.aether.meta", asset_id=map_uid, kind="level")
        assert tb_map.is_file() and ldtk_p.is_file() and tmj_p.is_file()
        assert hf_p.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n" and splat_p.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"
        assert validate_aether_meta(meta_p, require_uuid_v4=True)[0] is True

        # Baseline Blender 5.2 export + Host navmesh & physics check
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        grey_glb = level_dir / "greybox_blockout.glb"
        exp = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(grey_glb),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp.returncode == 0 and grey_glb.is_file(), exp.stderr
        assert validate_glb(grey_glb)[0] is True

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(grey_glb)})
            assert "imported" in imp, imp
            nav = host.client.call("rebuild_nav", {})
            assert int(nav.get("navmesh_polys", 0)) >= 1, nav
            pf = host.client.call("pathfind", {"fx": -2.0, "fz": -2.0, "tx": 2.0, "tz": 2.0})
            assert int(pf.get("length", 0)) >= 2, pf
            hit = host.client.call(
                "native_raycast",
                {"origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 50.0},
            )
            assert hit.get("hit") is True, hit

            pending: list[str] = []
            if not ctx.caps.has_meta_hot_reload:
                pending.append("meta/hot_reload")
            if not ctx.caps.has_rerecast_nav:
                pending.append("rerecast/polyanya")
            if not ctx.caps.has_parry3d_physics:
                pending.append("parry3d")
            if pending:
                raise SkipPendingImpl("M2/M3/M5 T4_P_01 pending: " + ", ".join(pending))

            for src_path in (tb_map, ldtk_p, tmj_p, hf_p):
                imp_lvl = host.client.call("native_import_asset", {"path": str(src_path)})
                assert "imported" in imp_lvl or imp_lvl.get("ok") is True, imp_lvl
            nav_re = host.client.call("rebuild_nav", {"backend": "rerecast"})
            assert int(nav_re.get("navmesh_polys", 0)) >= 1, nav_re
            assert parse_aether_meta(meta_p)["asset_id"] == map_uid


@e2e_test(
    id="T4_P_02",
    tier=4,
    features=["P02", "P03", "P07", "P08"],
    title="Blender 5.2 Character Rig/NLA/ORM -> glTF-Validator -> meshopt LODs -> .apak",
    requires=("has_host", "has_blender", "has_blender_export_script"),
    milestone="M2",
)
def test_t4_p_02_blender_character_rig_validator_lods_apak(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None and ctx.binaries.blender_export_script is not None
    with ctx.new_isolated_env(prefix="aether_t4_p_02_") as iso:
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        char_blend = iso.work / "hero_character.blend"
        _blender_create_character_blend(ctx.binaries.blender, char_blend, env)

        char_glb = iso.work / "hero_character.glb"
        exp = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                str(char_blend),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(char_glb),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp.returncode == 0 and char_glb.is_file(), exp.stderr
        glb_info = parse_glb(char_glb)
        assert "skins" in glb_info.gltf_json and "animations" in glb_info.gltf_json
        assert validate_glb(char_glb)[0] is True

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(char_glb), "convention": "blender"})
            assert "imported" in imp, imp
            anim = host.client.call("native_anim_editor", {"action": "inspect"})
            assert int(anim.get("bone_count", 0)) >= 1, anim

            base_cook_dir = iso.cook_out / "t4_p_02_base"
            cres = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(base_cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cres.get("ok") is True, cres
            assert verify_apak_v1_checksums(base_cook_dir / "game.apak")[0] is True

        script_text = ctx.binaries.blender_export_script.read_text(encoding="utf-8", errors="replace")
        pending: list[str] = []
        if not _devshell_has_blender(ctx.engine_root):
            pending.append("DevShell BLENDER_BIN/AETHER_BLENDER=1")
        if "--mode" not in script_text:
            pending.append("blender_export_headless.py --mode/ORM/NLA upgrade")
        if not ctx.caps.has_gltf_validator or ctx.binaries.gltf_validator is None:
            pending.append("gltf_validator CLI")
        if not ctx.caps.has_aether_cook or ctx.binaries.aether_cook is None:
            pending.append("aether-cook CLI")
        if pending:
            raise SkipPendingImpl("M0/M2 T4_P_02 pending: " + ", ".join(pending))

        assert ctx.binaries.gltf_validator is not None
        gv_ok = subprocess.run(
            [str(ctx.binaries.gltf_validator), str(char_glb)],
            env=env,
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert gv_ok.returncode == 0, gv_ok.stdout + gv_ok.stderr

        bad_gltf = write_invalid_gltf(iso.work / "bad_rig.gltf")
        gv_bad = subprocess.run(
            [str(ctx.binaries.gltf_validator), str(bad_gltf)],
            env=env,
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert gv_bad.returncode != 0

        lod_cook_dir = iso.cook_out / "t4_p_02_lod"
        CookProcess(ctx.binaries.aether_cook, iso).run(
            ["--input", str(char_glb), "--output", str(lod_cook_dir)],
            check=True,
        )
        apak_files = list(lod_cook_dir.rglob("*.apak"))
        assert apak_files, f"Expected cooked .apak in {lod_cook_dir}"
        bundle = parse_apak_v1(apak_files[0])
        assert bundle.header.entry_count >= 1
        assert verify_apak_v1_checksums(apak_files[0])[0] is True


@e2e_test(
    id="T4_P_03",
    tier=4,
    features=["P04", "P06", "P07", "P14"],
    title="Live Asset Rename/Move & WGSL/Texture Hot-Reload in Running Studio Session",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_p_03_live_rename_and_wgsl_texture_hot_reload(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_p_03_") as iso:
        assets_dir = iso.work / "assets"
        glb_p = write_minimal_glb(assets_dir / "modular_pillar.glb")
        uid = str(uuid.uuid4())
        meta_p = write_aether_meta(assets_dir / "modular_pillar.glb.aether.meta", asset_id=uid, kind="mesh")
        assert validate_aether_meta(meta_p, require_uuid_v4=True)[0] is True

        scene_p = write_aether_scene_text(iso.work / "live_edit.aether", scene_name="LiveHotReloadScene")
        assert validate_aether_scene_text(scene_p)[0] is True
        assert parse_aether_scene_text(scene_p)["scene_name"] == "LiveHotReloadScene"

        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_p)})
            assert "imported" in imp, imp
            png_before = host.client.frame_png()
            assert png_before[:8] == b"\x89PNG\r\n\x1a\n"

            st_html, _, body_html = host.client.raw_get("/")
            assert st_html == 200 and b"<html" in body_html.lower(), f"Studio UI '/' returned {st_html}"

            pending: list[str] = []
            if not ctx.caps.has_meta_hot_reload:
                pending.append("meta_hot_reload")
            if not ctx.caps.has_ws_viewport:
                pending.append("ws_viewport")
            if pending:
                raise SkipPendingImpl("M2/M4 T4_P_03 pending: " + ", ".join(pending))

            tools_doc = host.client.tools_json()
            hr_tool, _ = _find_tool(tools_doc, ("native_hot_reload", "hot_reload_status"))
            before_count = 0
            if hr_tool is not None:
                try:
                    host.client.call(hr_tool, {"action": "watch", "path": str(assets_dir)})
                except HostRpcError:
                    pass
                before_count = int(host.client.call(hr_tool, {"action": "status"}).get("reload_count", 0))

            with host.client.connect_ws_viewport() as ws:
                frame0 = ws.recv_bytes(timeout=5.0)
                _assert_valid_ws_frame(frame0)

                # Move asset + .aether.meta sidecar to renamed folder and preserve 128-bit UUID
                moved_dir = assets_dir / "moved"
                moved_dir.mkdir(parents=True, exist_ok=True)
                moved_glb = moved_dir / "pillar_renamed.glb"
                moved_meta = moved_dir / "pillar_renamed.glb.aether.meta"
                glb_p.rename(moved_glb)
                meta_p.rename(moved_meta)
                assert is_valid_uuid128(parse_aether_meta(moved_meta)["asset_id"], require_v4=True)
                assert parse_aether_meta(moved_meta)["asset_id"] == uid

                # Mutate GLB bytes genuinely (same byte length, valid glTF) to trigger notify hot-reload
                raw_glb = moved_glb.read_bytes()
                mutated_glb = raw_glb.replace(b"0.8,0.45", b"0.1,0.95", 1)
                assert mutated_glb != raw_glb, "Expected GLB material color mutation to alter file bytes"
                moved_glb.write_bytes(mutated_glb)
                os.utime(moved_glb, None)
                assert validate_glb(moved_glb)[0] is True

                reloaded = False
                if hr_tool is not None:
                    deadline = time.monotonic() + 2.0
                    while time.monotonic() < deadline:
                        st = host.client.call(hr_tool, {"action": "status"})
                        if int(st.get("reload_count", 0)) > before_count or uid in json.dumps(st):
                            reloaded = True
                            break
                        time.sleep(0.05)

                host.client.call("native_render_frame", {"frames": 2})
                frame1 = ws.recv_bytes(timeout=5.0)
                for _ in range(3):
                    _assert_valid_ws_frame(frame1)
                    if frame1 != frame0:
                        break
                    frame1 = ws.recv_bytes(timeout=5.0)
                _assert_valid_ws_frame(frame1)
                assert reloaded or frame1 != frame0, (
                    "Expected hot-reload or /ws/viewport frame update after asset edit"
                )


@e2e_test(
    id="T4_P_04",
    tier=4,
    features=["P02", "P05", "P09", "P10"],
    title="Branching Ink/Yarn Narrative + Quest Progression + LocaleTable + Local VO/52-FACS",
    requires=("has_host",),
    milestone="M3",
)
def test_t4_p_04_narrative_quest_locale_vo_facs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_p_04_") as iso:
        ink_p = write_ink_json(iso.work / "narrative" / "main_quest.ink.json", title="MainQuest")
        yarn_p = write_yarn_script(iso.work / "narrative" / "side_quest.yarn", title="Start")
        wav_p = write_minimal_wav(iso.work / "audio" / "line_01.wav")
        ogg_p = write_minimal_ogg(iso.work / "audio" / "line_02.ogg")
        flac_p = write_minimal_flac(iso.work / "audio" / "master_01.flac")
        opus_p = write_minimal_opus(iso.work / "audio" / "stream_01.opus")
        assert parse_wav(wav_p).sample_rate == 44100
        assert ogg_p.read_bytes()[:4] == b"OggS" and flac_p.read_bytes()[:4] == b"fLaC"
        assert b"OpusHead" in opus_p.read_bytes()
        assert json.loads(ink_p.read_text(encoding="utf-8"))["inkVersion"] == 21
        assert "RelayOnline" in yarn_p.read_text(encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            facs_res = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "weights": {"jawOpen": 0.6, "mouthSmileLeft": 0.5}},
            )
            assert facs_res.get("ok") is True, facs_res
            eval_res = host.client.call("native_anim_editor", {"action": "evaluate", "time": 0.2})
            assert eval_res.get("ok") is True, eval_res

            pending: list[str] = []
            if not ctx.caps.has_narrative_tools:
                pending.append("narrative_tools")
            if not ctx.caps.has_audio_tools:
                pending.append("audio_tools")
            if not ctx.caps.has_vo_facs_worker:
                pending.append("vo_facs_worker.py")
            if not ctx.caps.has_ffmpeg:
                pending.append("ffmpeg")
            if pending:
                raise SkipPendingImpl("M1/M3 T4_P_04 pending: " + ", ".join(pending))

            tools_doc = host.client.tools_json()
            nar_tool, _ = _find_tool(tools_doc, ("native_narrative", "native_dialogue", "dialogue_start"))
            assert nar_tool is not None
            nar_res = host.client.call(nar_tool, {"action": "load", "path": str(ink_p)})
            assert nar_res.get("ok") is True, nar_res

            assert ctx.binaries.vo_facs_worker is not None
            vo_wav = iso.work / "vo_out.wav"
            vo_json = iso.work / "vo_out.json"
            wp = subprocess.run(
                [
                    sys.executable,
                    str(ctx.binaries.vo_facs_worker),
                    "--text",
                    "Relay power restored.",
                    "--output-wav",
                    str(vo_wav),
                    "--output-json",
                    str(vo_json),
                ],
                cwd=str(ctx.engine_root),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=max(ctx.timeout, 120.0),
                check=False,
            )
            assert wp.returncode == 0 and vo_wav.is_file() and vo_json.is_file(), wp.stderr
            ok_vo, errs_vo = validate_vo_facs_json(vo_json, target_lufs=-20.0, lufs_tolerance=3.0)
            assert ok_vo and not errs_vo, errs_vo


@e2e_test(
    id="T4_P_05",
    tier=4,
    features=["P02", "P03", "P11", "P16"],
    title="Local AI Generation (forge3d + comfyui_local) -> Cook -> Steam/USCO Provenance Manifest",
    requires=("has_host",),
    milestone="M5",
)
def test_t4_p_05_local_ai_gen_cook_provenance_manifest(ctx: E2EContext) -> None:
    with (
        ctx.new_isolated_env(prefix="aether_t4_p_05_") as iso,
        MockForge3dServer() as forge_srv,
        MockComfyUiServer() as comfy_srv,
    ):
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        mesh_meta = write_ai_provenance_fixture(
            iso.work / "assets" / "forge_prop.glb.aether.meta",
            kind="mesh",
            origin="ai_assisted",
            provider="forge3d_local",
            human_authored_ratio=0.60,
        )
        tex_meta = write_ai_provenance_fixture(
            iso.work / "assets" / "comfy_albedo.png.aether.meta",
            kind="texture",
            origin="ai_assisted",
            provider="comfyui_local",
            human_authored_ratio=0.65,
        )
        write_minimal_glb(iso.work / "assets" / "forge_prop.glb")
        assert validate_aether_meta(mesh_meta, require_uuid_v4=True, require_ai_provenance=True)[0] is True
        assert validate_aether_meta(tex_meta, require_uuid_v4=True, require_ai_provenance=True)[0] is True

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={
                "FORGE3D_HOME": str(forge_dir),
                "FORGE3D_API_URL": forge_srv.base_url,
                "COMFYUI_URL": comfy_srv.base_url,
            },
        ) as host:
            assert host.client is not None
            gen_f = host.client.call(
                "native_ai_generate_asset",
                {"provider": "forge3d_local", "prompt": "Ancient stone lantern", "auto_spawn": False},
            )
            assert gen_f.get("ok") is True, gen_f

            pending: list[str] = []
            if not ctx.caps.has_comfyui_provider:
                pending.append("comfyui_local")
            if not ctx.caps.has_provenance_manifest:
                pending.append("provenance_manifest")
            if not ctx.caps.has_aether_cook or ctx.binaries.aether_cook is None:
                pending.append("aether-cook")
            if pending:
                raise SkipPendingImpl("M3/M5 T4_P_05 pending: " + ", ".join(pending))

            host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "comfyui_local", "api_key": "local", "endpoint": comfy_srv.base_url},
            )
            gen_c = host.client.call(
                "native_ai_generate_asset",
                {"provider": "comfyui_local", "mode": "pbr_texture", "prompt": "Mossy stone albedo"},
            )
            assert gen_c.get("ok") is True and len(comfy_srv.requests_for("comfyui_local")) >= 1, gen_c

        cook_out = iso.cook_out / "t4_p_05"
        CookProcess(ctx.binaries.aether_cook, iso).run(
            ["--input", str(iso.work / "assets"), "--output", str(cook_out), "--provenance"],
            check=True,
        )
        manifest_p = cook_out / "provenance_manifest.json"
        assert manifest_p.is_file(), f"Missing {manifest_p}"
        ok_pm, errs_pm = validate_provenance_manifest(manifest_p)
        assert ok_pm and not errs_pm, errs_pm


@e2e_test(
    id="T4_P_06",
    tier=4,
    features=["P05", "P12", "P14"],
    title="Live Studio Session: WebSocket Viewport Stream + puffin Flamegraph + Audio Mix",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_p_06_live_studio_ws_viewport_puffin_audio(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_p_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360) as host:
            assert host.client is not None
            live_prof = host.client.call("native_live_profiler", {})
            assert live_prof.get("ok") is True, live_prof
            gpu_prof = host.client.call("native_profile_gpu", {"frames": 3, "warmup": 1})
            assert float(gpu_prof.get("total_median_ms", 0.0)) > 0.0, gpu_prof
            jpg, _ = host.client.frame_fast()
            assert jpg[:2] == b"\xff\xd8"

            pending: list[str] = []
            if not ctx.caps.has_ws_viewport:
                pending.append("ws_viewport")
            if not ctx.caps.has_profiler_frame:
                pending.append("profiler_frame")
            if not ctx.caps.has_audio_tools:
                pending.append("audio_tools")
            if pending:
                raise SkipPendingImpl("M1/M4 T4_P_06 pending: " + ", ".join(pending))

            tools_doc = host.client.tools_json()
            audio_tool, _ = _find_tool(
                tools_doc,
                ("native_audio_play", "native_play_audio", "native_audio_device"),
            )
            assert audio_tool is not None

            with host.client.connect_ws_viewport() as ws:
                frames_rx: list[float] = []
                for _ in range(3):
                    t0 = time.perf_counter()
                    payload = ws.recv_bytes(timeout=5.0)
                    dt_ms = (time.perf_counter() - t0) * 1000.0
                    assert len(payload) > 64
                    frames_rx.append(dt_ms)

                prof_frame = host.client.get_profiler_frame()
                assert isinstance(prof_frame, dict) and prof_frame, prof_frame
                aud_res = host.client.call(audio_tool, {"preset": "chime"})
                assert isinstance(aud_res, dict) and aud_res.get("ok") is not False, aud_res


@e2e_test(
    id="T4_P_07",
    tier=4,
    features=["P02", "P13", "P16"],
    title="Automated Overnight QA Gate: proptest Invariants + VLM PlaytestCritic + Crash Dump Hook",
    requires=("has_host",),
    milestone="M5",
)
def test_t4_p_07_overnight_qa_proptest_vlm_crash_hook(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_p_07_") as iso, MockByokServer() as mock_srv:
        # Verify deterministic WorldHash repeatability across identical physics runs
        hashes: list[str] = []
        for idx in range(2):
            with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360, log_prefix=f"host_{idx}") as host:
                assert host.client is not None
                host.client.call("boot_playable", {"goal": "qa_soak"})
                host.client.call("native_physics_step", {"reset": True, "steps": 30, "dt": 1.0 / 60.0})
                hashes.append(str(host.client.call("world_hash", {})["hash"]))
                cap_p = iso.work / f"qa_frame_{idx}.png"
                cap = host.client.call("native_capture_png", {"path": str(cap_p), "frames": 1})
                assert cap_p.is_file() and int(cap.get("png_bytes", 0)) > 100, cap
        assert hashes[0] == hashes[1], f"WorldHash determinism failed: {hashes}"

        pending: list[str] = []
        if not ctx.caps.has_playtest_critic:
            pending.append("playtest_critic")
        if not ctx.caps.has_crash_minidump:
            pending.append("crash_minidump")
        if not ctx.caps.has_ollama or ctx.binaries.ollama is None:
            pending.append("ollama CLI")
        if pending:
            raise SkipPendingImpl("M0/M4/M5 T4_P_07 pending: " + ", ".join(pending))

        with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360) as host_qa:
            assert host_qa.client is not None
            host_qa.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "local",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            critic = host_qa.client.call("playtest_critic", {"goal": "overnight_qa_audit"})
            assert critic.get("ok") is not False, critic
            intro_blob = json.dumps(host_qa.client.introspect()).lower()
            assert "minidump" in intro_blob or "sentry" in intro_blob, intro_blob


def _run_bench_preflight_smoke(bench_exe: Path, iso: Any, timeout: float) -> None:
    def _canon(obj: Any) -> bytes:
        return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode("utf-8")

    def _sha(data: bytes) -> str:
        return hashlib.sha256(data).hexdigest()

    groups = (
        ("workload", ("warmup_ticks", "measured_ticks", "frame_ids_sha256", "simulation_hz", "camera_path_sha256", "camera_projection_sha256", "scene_state_sha256")),
        ("assets", ("geometry_sha256", "transforms_sha256", "triangle_count", "texture_texels_sha256", "material_parameters_sha256", "texture_sampling_sha256", "lod_policy_sha256")),
        ("lighting", ("environment", "direct_lights", "ambient_lights", "sky_background")),
        ("color", ("working_primaries", "working_transfer", "output_primaries", "output_transfer", "reference_white_nits", "exposure")),
        ("targets", ("render_px", "output_px", "render_scale", "dynamic_resolution", "depth_format", "scene_color_format")),
        ("device", ("os_build", "adapter_id", "driver_version", "display_mode")),
        ("image", ("capture_ticks", "dimensions_px", "stage", "channels", "pixel_format", "alpha_mode", "orientation", "color_space")),
        ("presentation", ("mode", "entry", "exit", "compositor", "vsync", "refresh_hz", "limiter_hz", "buffer_count")),
        ("timing", ("domain", "begin", "end", "queue_coverage", "presentation_included", "unit", "frame_ids_sha256", "valid_ticks", "instrumentation_state")),
    )
    effects = (
        "direct_shadows", "environment_visibility", "ambient_occlusion", "diffuse_gi", "specular_ibl",
        "scene_reflections", "ray_tracing", "decals", "transparency", "subsurface_scattering",
        "volumetric_lighting", "fog", "anti_aliasing", "spatial_upscaling", "temporal_upscaling",
        "frame_generation", "exposure_adaptation", "tone_mapping", "color_grading", "bloom",
        "glare", "lens_flares", "motion_blur", "depth_of_field", "film_grain", "vignette",
        "chromatic_aberration", "distortion", "sharpening", "dithering",
    )
    roles = (
        ("state", ("workload", "assets", "lighting", "color", "targets", "device", "effects")),
        ("image", ("image",)),
        ("presentation", ("presentation",)),
        ("timing", ("timing",)),
    )
    ticks = [30, 31]
    frame_digest = _sha(_canon(ticks))
    off = {"enabled": False, "algorithm": "off", "parameters": {}}
    facts: dict[str, Any] = {
        grp: {f: (_sha(f.encode("utf-8")) if f.endswith("_sha256") else "e2e-val") for f in fields}
        for grp, fields in groups
    }
    facts["workload"].update({"warmup_ticks": 30, "measured_ticks": 2, "simulation_hz": 60, "frame_ids_sha256": frame_digest})
    facts["assets"]["triangle_count"] = 1
    facts["lighting"].update({"environment": dict(off), "direct_lights": [], "ambient_lights": [], "sky_background": {"mode": "solid", "linear_rgb": [0, 0, 0]}})
    facts["color"].update({"reference_white_nits": 100, "exposure": 1})
    facts["targets"].update({"render_px": [2, 2], "output_px": [2, 2], "dynamic_resolution": False})
    facts["image"].update({"capture_ticks": [30], "dimensions_px": [2, 2], "pixel_format": "rgba16f-le", "channels": ["R", "G", "B", "A"]})
    facts["presentation"].update({"vsync": False, "entry": "before-submit", "exit": "after-resolve"})
    facts["timing"].update({"unit": "ns", "frame_ids_sha256": frame_digest, "valid_ticks": 2, "queue_coverage": ["graphics"], "presentation_included": False})
    facts["effects"] = {name: dict(off) for name in effects}

    pf_dir = iso.root / "preflight_t4_p08"
    pf_dir.mkdir(parents=True, exist_ok=True)
    contract_path = pf_dir / "contract.json"
    contract_path.write_bytes(_canon({"schema": "aether.render-match/1", "facts": facts}))

    run_paths: list[Path] = []
    for run_name in ("left_run", "right_run"):
        rdir = pf_dir / run_name
        rdir.mkdir(parents=True, exist_ok=True)
        build_sha = _sha(run_name.encode("utf-8"))
        pres_frames = [{"tick": t, "entry": "before-submit", "exit": "after-resolve"} for t in ticks]
        time_frames = [{"tick": t, "start_ns": t, "end_ns": t + 1} for t in ticks]
        obs: dict[str, Any] = {}
        for role, r_groups in roles:
            if role == "state":
                p_bytes = f"state-{run_name}".encode("utf-8")
            elif role == "image":
                p_bytes = b"\x00" * 32
            elif role == "presentation":
                p_bytes = _canon({"schema": "aether.render-presentation/1", "run_id": run_name, "frames": pres_frames})
            else:
                p_bytes = _canon({"schema": "aether.render-timestamps/1", "run_id": run_name, "frames": time_frames})
            pname = f"{role}-payload"
            (rdir / pname).write_bytes(p_bytes)
            rec = {
                "schema": "aether.render-observation/1",
                "run_id": run_name,
                "engine": run_name,
                "build_sha256": build_sha,
                "role": role,
                "payload": {"path": pname, "sha256": _sha(p_bytes)},
                "facts": {g: facts[g] for g in r_groups},
            }
            rec_bytes = _canon(rec)
            rec_name = f"{role}.json"
            (rdir / rec_name).write_bytes(rec_bytes)
            obs[role] = {"path": rec_name, "sha256": _sha(rec_bytes)}
        run_path = rdir / "run.json"
        run_path.write_bytes(_canon({
            "schema": "aether.render-run/1",
            "run_id": run_name,
            "engine": run_name,
            "build_sha256": build_sha,
            "observations": obs,
        }))
        run_paths.append(run_path)

    pf_proc = subprocess.run(
        [str(bench_exe), "preflight", str(contract_path), str(run_paths[0]), str(run_paths[1])],
        cwd=str(pf_dir),
        env=iso.build_env(),
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    assert pf_proc.returncode == 0, f"aether-bench preflight failed: {pf_proc.stderr}\n{pf_proc.stdout}"
    pf_out = json.loads(pf_proc.stdout)
    assert pf_out["eligible"] is True and pf_out["errors"] == [], pf_out


@e2e_test(
    id="T4_P_08",
    tier=4,
    features=["P04", "P05", "P07", "P17"],
    title="Cross-Engine Port + Audio/Asset Cook + Release Packaging & aether-bench Verification",
    requires=("has_host", "has_bench", "has_powershell"),
    milestone="M6",
)
def test_t4_p_08_cross_engine_port_cook_release_and_bench(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    assert ctx.binaries.powershell is not None
    assert ctx.binaries.aether_host is not None

    with ctx.new_isolated_env(prefix="aether_t4_p_08_") as iso:
        unity_dir = create_unity_project_fixture(iso.work / "unity_src")
        bundle_dir = create_aetherport_bundle(iso.work / "game.aetherport", engine="unity", as_zip=False)
        assert (bundle_dir / "manifest.json").is_file()
        cook_inputs = iso.work / "cook_inputs"
        write_minimal_wav(cook_inputs / "sfx.wav")
        write_minimal_ogg(cook_inputs / "music.ogg")
        write_minimal_glb(cook_inputs / "ported_prop.glb")
        write_aether_scene_text(cook_inputs / "ported_scene.aether", scene_name="PortedScene")

        cook_dir = iso.cook_out / "t4_p_08_pkg"
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            comp_u = host.client.call(
                "native_port_project",
                {"action": "companion_script", "engine": "unity"},
            )
            assert comp_u.get("ok") is True and comp_u.get("filename") == "AetherExportUnity.cs", comp_u
            assert len(str(comp_u.get("script", ""))) > 50, comp_u

            comp_ue = host.client.call(
                "native_port_project",
                {"action": "companion_script", "engine": "unreal"},
            )
            assert comp_ue.get("ok") is True and comp_ue.get("filename") == "aether_export_unreal.py", comp_ue
            assert len(str(comp_ue.get("script", ""))) > 50, comp_ue

            ported = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unity_dir), "engine": "unity", "apply_to_scene": True},
            )
            assert len(ported.get("entities", [])) >= 1, ported

            cres = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 64},
            )
            assert cres.get("ok") is True, cres
            assert verify_apak_v1_checksums(cook_dir / "game.apak")[0] is True

            png_bytes = host.client.frame_png()
            p1 = iso.work / "ported_a.png"
            p2 = iso.work / "ported_b.png"
            p1.write_bytes(png_bytes)
            p2.write_bytes(png_bytes)

        cmp_proc = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(p1), str(p2)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert cmp_proc.returncode == 0, cmp_proc.stderr
        assert json.loads(cmp_proc.stdout)["identical_pixels"] is True
        _run_bench_preflight_smoke(ctx.binaries.aether_bench, iso, ctx.timeout)

        # Stage proprietary release into isolated folder and audit for zero leaks
        packager = ctx.engine_root / "scripts" / "package-proprietary-release.ps1"
        assert packager.is_file()
        dist_dir = iso.root / "dist"
        target_dir = (
            ctx.binaries.cargo_target_dir
            if ctx.binaries.cargo_target_dir is not None
            else ctx.binaries.aether_host.parent.parent
        )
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
                "0.1.0-p08",
                "-OutputDir",
                str(dist_dir),
            ],
            cwd=str(ctx.engine_root),
            env=iso.build_env({"CARGO_TARGET_DIR": str(target_dir)}),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert pkg_proc.returncode == 0, pkg_proc.stdout + pkg_proc.stderr
        clean_ok, findings = audit_release_dir_no_leaks(dist_dir)
        assert clean_ok and not findings, findings

        pending: list[str] = []
        if not ctx.caps.has_audio_tools:
            pending.append("audio_tools")
        if not ctx.caps.has_aether_cook or ctx.binaries.aether_cook is None:
            pending.append("aether-cook")
        if pending:
            raise SkipPendingImpl("M1/M2/M5/M6 T4_P_08 pending: " + ", ".join(pending))

        cook_out = iso.cook_out / "t4_p_08_final"
        CookProcess(ctx.binaries.aether_cook, iso).run(
            ["--input", str(cook_inputs), "--output", str(cook_out)],
            check=True,
        )
        pak = next(cook_out.rglob("*.apak"), None)
        assert pak is not None and verify_apak_v1_checksums(pak)[0] is True
        bundle = parse_apak_v1(pak)
        assert bundle.header.entry_count >= 1, bundle.header


@e2e_test(
    id="T4_P_09",
    tier=4,
    features=["P01", "P02", "P04", "P17"],
    title="Clean Workstation Toolchain >= 1.90 + Disk Hygiene + Workspace Build/Bench Gate",
    requires=("has_host", "has_bench", "has_cargo", "has_blender"),
    milestone="M0/M6",
)
def test_t4_p_09_workstation_toolchain_disk_hygiene_bench_gate(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    assert ctx.binaries.cargo is not None
    assert ctx.binaries.blender is not None

    with ctx.new_isolated_env(prefix="aether_t4_p_09_") as iso:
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

        bl_ver = subprocess.run(
            [str(ctx.binaries.blender), "--version"],
            capture_output=True,
            text=True,
            timeout=10.0,
            check=False,
        )
        assert bl_ver.returncode == 0 and "5.2" in bl_ver.stdout, bl_ver.stdout

    ws_rv, tc_chan = _read_toolchain_and_msrv(ctx.engine_root)
    free_gb = shutil.disk_usage(ctx.engine_root).free / float(1024**3)
    pending: list[str] = []
    if free_gb < 80.0:
        pending.append(f"C: free space {free_gb:.2f} GB < 80.00 GB")
    if _parse_ver_pair(tc_chan) < (1, 90) or _parse_ver_pair(ws_rv) < (1, 90):
        pending.append(f"toolchain/MSRV < 1.90 ({tc_chan}/{ws_rv})")
    if not ctx.caps.has_ffmpeg or ctx.binaries.ffmpeg is None:
        pending.append("ffmpeg CLI")
    if not ctx.caps.has_ollama or ctx.binaries.ollama is None:
        pending.append("ollama CLI")
    if not ctx.caps.has_gltf_validator or ctx.binaries.gltf_validator is None:
        pending.append("gltf_validator CLI")
    if not _devshell_has_blender(ctx.engine_root):
        pending.append("DevShell BLENDER_BIN/AETHER_BLENDER=1")
    if pending:
        raise SkipPendingImpl("M0/M6 T4_P_09 pending: " + ", ".join(pending))

    assert ctx.binaries.ffmpeg is not None
    assert ctx.binaries.ollama is not None
    assert ctx.binaries.gltf_validator is not None
    assert subprocess.run([str(ctx.binaries.ffmpeg), "-version"], capture_output=True, text=True, timeout=10.0).returncode == 0
    ol = subprocess.run([str(ctx.binaries.ollama), "list"], capture_output=True, text=True, timeout=15.0)
    assert ol.returncode == 0 and "qwen2.5-coder:14b" in ol.stdout.lower() and "qwen2.5vl:7b" in ol.stdout.lower(), ol.stdout

    # Verify SDKs preserved after disk cleanup
    sdks_dir = ctx.engine_root.parent / "sdks"
    assert sdks_dir.is_dir(), f"sdks/ directory must remain intact at {sdks_dir}"


@e2e_test(
    id="T4_P_10",
    tier=4,
    features=["P05", "P06", "P07", "P08", "P09", "P10", "P11", "P12", "P13", "P14", "P15", "P16", "P17"],
    title="Full End-to-End Game Vertical Slice (Import -> Narrative/VO -> Nav/Physics -> Profile -> Provenance Cook)",
    requires=("has_host", "has_bench", "has_blender", "has_blender_export_script"),
    milestone="M6",
)
def test_t4_p_10_full_game_vertical_slice(ctx: E2EContext) -> None:
    assert ctx.binaries.blender is not None
    assert ctx.binaries.blender_export_script is not None
    assert ctx.binaries.aether_bench is not None

    with (
        ctx.new_isolated_env(prefix="aether_t4_p_10_") as iso,
        MockForge3dServer() as forge_srv,
        MockComfyUiServer() as comfy_srv,
    ):
        # 1) Author scene, assets, narrative, greybox map, and AI provenance fixtures
        slice_dir = iso.work / "vertical_slice"
        env = iso.build_env(blender_bin=ctx.binaries.blender, aether_blender=True)
        hero_blend = slice_dir / "hero.blend"
        slice_dir.mkdir(parents=True, exist_ok=True)
        _blender_create_character_blend(ctx.binaries.blender, hero_blend, env)
        hero_glb = slice_dir / "hero.glb"
        exp = subprocess.run(
            [
                str(ctx.binaries.blender),
                "-b",
                "--factory-startup",
                str(hero_blend),
                "--python",
                str(ctx.binaries.blender_export_script),
                "--",
                "--scene",
                "Scene",
                "--out",
                str(hero_glb),
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert exp.returncode == 0 and hero_glb.is_file(), exp.stderr
        assert validate_glb(hero_glb)[0] is True

        hero_uid = str(uuid.uuid4())
        hero_meta = write_ai_provenance_fixture(
            slice_dir / "hero.glb.aether.meta",
            asset_id=hero_uid,
            kind="mesh",
            origin="ai_assisted",
            provider="forge3d_local",
            human_authored_ratio=0.75,
        )
        assert validate_aether_meta(hero_meta, require_uuid_v4=True, require_ai_provenance=True)[0] is True

        ink_p = write_ink_json(slice_dir / "slice_story.ink.json", title="VerticalSlice")
        tb_map = write_trenchbroom_map(slice_dir / "slice_arena.map")
        hf_p = write_heightfield_png16(slice_dir / "slice_height.png", width=16, height=16)
        wav_p = write_minimal_wav(slice_dir / "slice_sfx.wav")
        scene_p = write_aether_scene_text(slice_dir / "slice.aether", scene_name="VerticalSlice")
        proj_p = write_aether_project_json(slice_dir / "slice_proj.aether.json", name="VerticalSliceProj")
        assert parse_wav(wav_p).sample_rate == 44100
        assert validate_aether_scene_text(scene_p)[0] is True
        assert ink_p.is_file() and tb_map.is_file() and hf_p.is_file()

        # 2) Exercise currently implemented Host + MCP + Cook + Bench baseline
        with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360) as host:
            assert host.client is not None
            host.client.call("native_load_project", {"path": str(proj_p)})
            imp = host.client.call("native_import_asset", {"path": str(hero_glb), "convention": "blender"})
            assert "imported" in imp, imp

            nav = host.client.call("rebuild_nav", {})
            assert int(nav.get("navmesh_polys", 0)) >= 1, nav
            phys = host.client.call("native_physics_step", {"reset": True, "steps": 20, "dt": 1.0 / 60.0})
            assert int(phys.get("steps", 0)) == 20, phys

            prof = host.client.call("native_profile_gpu", {"frames": 3, "warmup": 1})
            assert float(prof.get("effective_gpu_fps", 0.0)) > 0.0, prof

            cap_p = slice_dir / "slice_render.png"
            cap = host.client.call("native_capture_png", {"path": str(cap_p), "frames": 1})
            assert cap_p.is_file() and int(cap.get("png_bytes", 0)) > 100, cap

            base_cook = iso.cook_out / "t4_p_10_base"
            cres = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(base_cook), "target": "windows", "texture_dim": 64},
            )
            assert cres.get("ok") is True, cres
            assert verify_apak_v1_checksums(base_cook / "game.apak")[0] is True

        cmp_proc = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(cap_p), str(cap_p)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert cmp_proc.returncode == 0 and json.loads(cmp_proc.stdout)["identical_pixels"] is True

        # 3) M6 strict gate across all Phase 1-3 capabilities
        required_caps = (
            ("has_audio_tools", ctx.caps.has_audio_tools),
            ("has_meta_hot_reload", ctx.caps.has_meta_hot_reload),
            ("has_gltf_validator", ctx.caps.has_gltf_validator),
            ("has_narrative_tools", ctx.caps.has_narrative_tools),
            ("has_vo_facs_worker", ctx.caps.has_vo_facs_worker),
            ("has_comfyui_provider", ctx.caps.has_comfyui_provider),
            ("has_profiler_frame", ctx.caps.has_profiler_frame),
            ("has_playtest_critic", ctx.caps.has_playtest_critic),
            ("has_ws_viewport", ctx.caps.has_ws_viewport),
            ("has_rerecast_nav", ctx.caps.has_rerecast_nav),
            ("has_parry3d_physics", ctx.caps.has_parry3d_physics),
            ("has_provenance_manifest", ctx.caps.has_provenance_manifest),
            ("has_aether_cook", ctx.caps.has_aether_cook),
        )
        missing = [name for name, ok in required_caps if not ok]
        if missing:
            raise SkipPendingImpl("M6 T4_P_10 full vertical slice pending: " + ", ".join(missing))

        # Full vertical slice run once all M1-M6 features are active
        assert ctx.binaries.vo_facs_worker is not None and ctx.binaries.gltf_validator is not None
        assert subprocess.run([str(ctx.binaries.gltf_validator), str(hero_glb)], capture_output=True, text=True).returncode == 0

        vo_wav = slice_dir / "slice_vo.wav"
        vo_json = slice_dir / "slice_vo.json"
        wp = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "Vertical slice dialogue ready.",
                "--output-wav",
                str(vo_wav),
                "--output-json",
                str(vo_json),
            ],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=max(ctx.timeout, 120.0),
            check=False,
        )
        assert wp.returncode == 0 and validate_vo_facs_json(vo_json)[0] is True

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=640,
            height=360,
            env_overrides={"FORGE3D_API_URL": forge_srv.base_url, "COMFYUI_URL": comfy_srv.base_url},
        ) as host_full:
            assert host_full.client is not None
            tools_doc = host_full.client.tools_json()
            nar_tool, _ = _find_tool(tools_doc, ("native_narrative", "native_dialogue", "dialogue_start"))
            assert nar_tool is not None
            assert host_full.client.call(nar_tool, {"action": "load", "path": str(ink_p)}).get("ok") is True

            with host_full.client.connect_ws_viewport() as ws:
                assert len(ws.recv_bytes(timeout=5.0)) > 64

            assert isinstance(host_full.client.get_profiler_frame(), dict)
            critic = host_full.client.call("playtest_critic", {"goal": "vertical_slice_audit"})
            assert critic.get("ok") is not False, critic

        final_cook = iso.cook_out / "t4_p_10_final"
        CookProcess(ctx.binaries.aether_cook, iso).run(
            ["--input", str(slice_dir), "--output", str(final_cook), "--provenance"],
            check=True,
        )
        manifest_p = final_cook / "provenance_manifest.json"
        assert manifest_p.is_file() and validate_provenance_manifest(manifest_p)[0] is True
        apak_p = next(final_cook.rglob("*.apak"), None)
        assert apak_p is not None and verify_apak_v1_checksums(apak_p)[0] is True
