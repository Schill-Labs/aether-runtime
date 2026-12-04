"""Tier 4 Real-World AAA Scenarios T4-05..T4-08: Gameplay PIE, Blueprint Hot-Reload, Unity & Unreal Migration."""

from __future__ import annotations

import json
import sys
import time
from pathlib import Path

E2E_ROOT = Path(__file__).resolve().parents[1]
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    create_aetherport_bundle,
    create_unity_project_fixture,
    create_unreal_project_fixture,
)
from lib.clients import HostProcess, StudioProcess  # noqa: E402
from lib.mock_servers import MockByokServer  # noqa: E402
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402


@e2e_test(
    id="T4-05",
    tier=4,
    features=["F15", "F16", "F18", "F19"],
    title="Gameplay PIE vertical slice: swept-capsule traversal, BVH physics, Motion Matching/IK, 3D NavMesh carving, WASAPI/HRTF audio",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_05_gameplay_pie_vertical_slice(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_05_") as iso:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            # 1) Boot playable gameplay vertical slice.
            boot_res = host.client.call("boot_playable", {"goal": "vertical slice combat courtyard"})
            assert boot_res.get("ok") is True and boot_res.get("playable") is True, boot_res
            assert int(boot_res.get("entity_count", 0)) >= 4, boot_res

            # 2) BVH rigid-body, joints, vehicle & fracture physics simulation.
            phys_res = host.client.call(
                "native_physics_advanced",
                {"dt": 1.0 / 60.0, "steps": 10, "shard_count": 6, "steer_angle": 0.15, "throttle": 0.8},
            )
            assert phys_res.get("ok") is True, phys_res
            assert int(phys_res.get("fracture_shards", 0)) == 6, phys_res
            assert int(phys_res.get("joint_bodies", 0)) >= 2, phys_res

            # 3) Skeleton inspection, 2-bone Foot/Hand IK, and ARKit FACS + character locomotion.
            anim_res = host.client.call("native_anim_editor", {"action": "inspect"})
            assert int(anim_res.get("bone_count", 0)) >= 20, anim_res
            assert len(anim_res.get("valid_presets", [])) >= 1, anim_res

            ik_res = host.client.call(
                "native_solve_ik_and_motion",
                {
                    "root": [0.0, 0.0, 0.0],
                    "target": [0.5, 0.8, 0.2],
                    "pole": [0.0, 0.4, 0.5],
                    "upper_len": 0.6,
                    "lower_len": 0.6,
                },
            )
            assert ik_res.get("reached") is True, ik_res

            char_res = host.client.call(
                "native_character_ai",
                {"desired_move": [1.0, 0.0], "dt": 0.016, "speed": 4.5, "facs": {"jawOpen": 0.4}},
            )
            assert char_res.get("ok") is True, char_res
            assert char_res.get("controller_grounded") is True, char_res
            assert char_res.get("foot_ik_reached") is True, char_res
            assert int(char_res.get("active_facs_channels", 0)) >= 1, char_res

            ai_res = host.client.call(
                "native_human_ai_step",
                {
                    "dt_s": 0.016,
                    "steps": 5,
                    "sound_kind": "footstep",
                    "sound_pos": [2.0, 0.0, 1.0],
                    "threat_pos": [6.0, 0.0, -3.0],
                },
            )
            assert ai_res.get("ok") is True and len(ai_res.get("agents", [])) >= 1, ai_res

            # 4) Spatial acoustics (HRTF / occlusion / reverb zones) + audio mixer output.
            aco_res = host.client.call(
                "native_audio_acoustics",
                {"distance": 6.0, "occlusion": 0.45, "pan": 0.25, "samples": 256},
            )
            assert aco_res.get("ok") is True, aco_res
            assert int(aco_res.get("mono_samples", 0)) == 256, aco_res
            assert int(aco_res.get("stereo_samples", 0)) == 512, aco_res
            assert int(aco_res.get("reverb_zones", 0)) >= 1, aco_res

            mix_res = host.client.call(
                "native_audio_mix",
                {"frames": 256, "listener_pos": [0.0, 1.6, 0.0], "source_pos": [4.0, 1.6, 2.0]},
            )
            assert int(mix_res.get("wav_bytes", 0)) > 44, mix_res

            # Gate on M1/M3/M4 PIE vertical slice (Recast dynamic NavMesh carving + Motion Matching + live WASAPI/HRTF).
            if not (ctx.caps.has_studio and ctx.caps.has_playtest_critic):
                raise SkipPendingImpl(
                    "M1/M3/M4 gameplay PIE vertical slice (Recast NavMesh carving, Motion Matching, live WASAPI/HRTF) pending"
                )

            # Strict-mode verification: obstacle carving + playtest_critic path verification + PIE run.
            obs_spawn = host.client.call(
                "spawn",
                {"kind": "monolith", "x": 0.0, "y": 0.5, "z": 0.0, "scale": 1.5, "tag": "nav_blocker"},
            )
            assert isinstance(obs_spawn, dict), obs_spawn

            critic_res = host.client.call(
                "playtest_critic",
                {"goal": "traverse_around_nav_blocker", "check_nav_carving": True},
            )
            assert critic_res.get("ok") is True and critic_res.get("passed", True) is True, critic_res
            assert critic_res.get("navmesh_carved", True) is True, critic_res

        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--pie-smoke", "--audio-hrtf-check"],
            timeout=ctx.timeout,
        ) as studio:
            rc, stdout, stderr = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe --pie-smoke failed ({rc}):\n{stdout}\n{stderr}"


@e2e_test(
    id="T4-06",
    tier=4,
    features=["F15", "F17", "F19"],
    title="Bidirectional Blueprint <-> Code scripting hot-reload (<100ms) and declarative HUD/Inventory UI in PIE",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_06_blueprint_code_hot_reload_and_pie_hud_ui(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_06_") as iso:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            bp_init = host.client.call("native_blueprint_graph", {"action": "inspect"})
            assert bp_init.get("ok") is True and int(bp_init.get("node_count", 0)) >= 3, bp_init
            base_nodes = int(bp_init["node_count"])

            add_res = host.client.call(
                "native_blueprint_graph",
                {"action": "add_node", "kind": "EmitEvent", "event": "InventoryChanged"},
            )
            assert add_res.get("ok") is True and int(add_res.get("node_count", 0)) == base_nodes + 1, add_res
            new_node_id = int(add_res["nodes"][-1]["id"])

            conn_res = host.client.call(
                "native_blueprint_graph",
                {"action": "connect", "from": 2, "to": new_node_id},
            )
            assert conn_res.get("ok") is True, conn_res

            t0 = time.perf_counter()
            reload_res = host.client.call(
                "native_blueprint_graph",
                {
                    "action": "hot_reload_and_tick",
                    "dt": 0.016,
                    "vars": {"speed": 6.5, "hp": 85.0},
                },
            )
            reload_ms = (time.perf_counter() - t0) * 1000.0
            assert reload_res.get("ok") is True and reload_res.get("hot_reloaded") is True, reload_res
            assert int(reload_res.get("executed_nodes", 0)) >= 1, reload_res

            # Exercise declarative game HUD UI layout + accessibility + inventory widget addition.
            hud_res = host.client.call(
                "native_ui_hud",
                {
                    "font_scale": 1.15,
                    "colorblind_mode": "deuteranopia",
                    "add_node": {"text": "Inventory: 3/10", "x": 24, "y": 540, "w": 220, "h": 32},
                },
            )
            assert hud_res.get("ok") is True and int(hud_res.get("quad_count", 0)) >= 4, hud_res
            assert hud_res.get("colorblind_mode") == "Deuteranopia", hud_res

            phys_step = host.client.call("native_physics_step", {"dt": 0.016, "steps": 4})
            assert isinstance(phys_step, dict), phys_step

            # Gate on M1/M4 bidirectional LogicGraph <-> source script AST compiler (<100ms) + PIE UI editor.
            if not ctx.caps.has_studio:
                raise SkipPendingImpl(
                    "M1/M4 bidirectional LogicGraph <-> Code AST compiler (<100ms hot-reload) & HUD/Inventory UI editor in PIE pending"
                )

            assert reload_ms < 100.0, f"Hot-reload RPC exceeded 100ms budget: {reload_ms:.2f}ms"

        script_path = iso.work / "player_hud_logic.aetherscript"
        script_path.write_text(
            "on_tick(dt) {\n"
            "  set_hud_text(\"hud.inventory\", \"Inventory: 4/10\");\n"
            "}\n",
            encoding="utf-8",
        )
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--blueprint-roundtrip", str(script_path), "--pie-hud-check"],
            timeout=ctx.timeout,
        ) as studio:
            rc, stdout, stderr = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe --blueprint-roundtrip failed ({rc}):\n{stdout}\n{stderr}"


@e2e_test(
    id="T4-07",
    tier=4,
    features=["F3", "F9", "F12", "F20"],
    title="Unity project -> .aetherport bundle -> AI C#/shader transpilation -> import -> side-by-side visual parity report",
    requires=("has_host",),
    milestone="M5",
)
def test_t4_07_unity_aetherport_transpile_import_parity(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_07_") as iso, MockByokServer() as mock_srv:
        unity_dir = create_unity_project_fixture(iso.work / "unity_proj")
        bundle_dir = create_aetherport_bundle(iso.work / "unity_scene.aetherport", engine="unity", as_zip=False)
        assert (bundle_dir / "manifest.json").is_file()

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            # Configure BYOK coding agent for AI-assisted C#/shader transpiler.
            sign_res = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "openai_codex",
                    "api_key": "t4_unity_transpiler_key",
                    "endpoint": mock_srv.endpoint_for("openai_codex"),
                },
            )
            assert sign_res.get("ok") is True, sign_res

            comp_res = host.client.call(
                "native_port_project",
                {"action": "companion_script", "engine": "unity"},
            )
            assert comp_res.get("ok") is True and "Unity" in str(comp_res.get("script", "")), comp_res

            port_res = host.client.call(
                "native_port_project",
                {
                    "action": "port_dir",
                    "path": str(unity_dir),
                    "engine": "unity",
                    "apply_to_scene": True,
                },
            )
            assert port_res.get("engine") == "unity", port_res
            assert len(port_res.get("entities", [])) >= 1, port_res
            assert port_res["entities"][0]["name"] == "HeroCrate", port_res["entities"]
            # Unity LH (1.5, 0.5, -2.0) -> Aether RH (1.5, 0.5, 2.0)
            assert abs(float(port_res["entities"][0]["position"][2]) - 2.0) < 1e-4, port_res["entities"][0]
            assert port_res.get("applied", {}).get("ok") is True, port_res

            export_json = (bundle_dir / "aether_unity_export.json").read_text(encoding="utf-8")
            up_res = host.client.port_upload({"aether_unity_export.json": export_json}, engine="unity")
            assert len(up_res.get("entities", [])) >= 1, up_res

            host.client.call("native_render_frame", {"frames": 2})
            ported_png = iso.work / "unity_ported.png"
            cap = host.client.call("native_capture_png", {"path": str(ported_png), "frames": 1})
            assert int(cap.get("png_bytes", 0)) > 0 and ported_png.is_file(), cap

            # Gate on M5 standalone tools/AetherExportUnity.cs + .aetherport AI transpiler + parity report + M2 capture_diagnostic.
            if not (ctx.caps.has_aetherport and ctx.caps.has_capture_diagnostic):
                raise SkipPendingImpl(
                    "M5 Unity .aetherport bundle codec, AI C#/shader transpiler & visual parity report pending"
                )

            unity_cs = ctx.engine_root / "tools" / "AetherExportUnity.cs"
            assert unity_cs.is_file(), f"Missing standalone exporter: {unity_cs}"

            parity_out = iso.work / "unity_parity"
            ap_res = host.client.call(
                "native_port_project",
                {
                    "action": "port_aetherport",
                    "path": str(bundle_dir),
                    "engine": "unity",
                    "apply_to_scene": True,
                    "parity_out_dir": str(parity_out),
                },
            )
            assert ap_res.get("ok", True) is True, ap_res
            assert len(mock_srv.requests_for("openai_codex")) >= 1, "Expected AI transpiler to call BYOK provider"
            assert (parity_out / "parity_report.json").is_file(), parity_out
            assert (parity_out / "parity_report.html").is_file(), parity_out
            report = json.loads((parity_out / "parity_report.json").read_text(encoding="utf-8"))
            assert float(report.get("ssim", 0.0)) >= 0.85, report

            diag_beauty = iso.work / "unity_diag_beauty.png"
            diag_res = host.client.call(
                "capture_diagnostic",
                {"mode": "beauty", "path": str(diag_beauty)},
            )
            assert diag_res.get("ok", True) is True and diag_beauty.is_file(), diag_res


@e2e_test(
    id="T4-08",
    tier=4,
    features=["F12", "F17", "F20"],
    title="Unreal project -> .aetherport bundle -> Blueprint transpilation -> Nav/Physics playtest critic verification",
    requires=("has_host",),
    milestone="M5",
)
def test_t4_08_unreal_aetherport_blueprint_transpile_playtest_critic(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_08_") as iso:
        unreal_dir = create_unreal_project_fixture(iso.work / "unreal_proj", project_name="T4UnrealGame")
        bundle_zip = create_aetherport_bundle(iso.work / "unreal_scene.aetherport", engine="unreal", as_zip=True)
        assert bundle_zip.is_file()

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            comp_res = host.client.call(
                "native_port_project",
                {"action": "companion_script", "engine": "unreal"},
            )
            assert comp_res.get("ok") is True, comp_res
            assert "unreal" in str(comp_res.get("filename", "")).lower(), comp_res

            port_res = host.client.call(
                "native_port_project",
                {
                    "action": "port_dir",
                    "path": str(unreal_dir),
                    "engine": "unreal",
                    "apply_to_scene": True,
                },
            )
            assert port_res.get("engine") == "unreal", port_res
            assert len(port_res.get("entities", [])) >= 1, port_res
            pillar = port_res["entities"][0]
            assert pillar["name"] == "HeroPillar", pillar
            # Unreal cm (X=200, Y=0, Z=100) -> Aether RH meters [0.0, 1.0, -2.0]
            assert abs(float(pillar["position"][1]) - 1.0) < 1e-4, pillar
            assert abs(float(pillar["position"][2]) - (-2.0)) < 1e-4, pillar
            assert port_res.get("applied", {}).get("ok") is True, port_res

            bp_res = host.client.call("native_blueprint_graph", {"action": "inspect"})
            assert bp_res.get("ok") is True and int(bp_res.get("node_count", 0)) >= 3, bp_res
            phys_res = host.client.call("native_physics_step", {"dt": 0.016, "steps": 4})
            assert isinstance(phys_res, dict), phys_res

            # Gate on M5 tools/aether_export_unreal.py + .aetherport zip Blueprint transpiler + M3 playtest_critic.
            if not (ctx.caps.has_aetherport and ctx.caps.has_playtest_critic):
                raise SkipPendingImpl(
                    "M5 Unreal .aetherport Blueprint transpiler & M3 playtest_critic verification pending"
                )

            unreal_py = ctx.engine_root / "tools" / "aether_export_unreal.py"
            assert unreal_py.is_file(), f"Missing standalone exporter: {unreal_py}"

            ap_res = host.client.call(
                "native_port_project",
                {
                    "action": "port_aetherport",
                    "path": str(bundle_zip),
                    "engine": "unreal",
                    "apply_to_scene": True,
                },
            )
            assert ap_res.get("ok", True) is True, ap_res

            hr_res = host.client.call(
                "native_blueprint_graph",
                {"action": "hot_reload_and_tick", "dt": 0.016},
            )
            assert hr_res.get("ok") is True and hr_res.get("hot_reloaded") is True, hr_res

            pt_res = host.client.call(
                "playtest_critic",
                {"goal": "verify_ported_unreal_nav_and_physics"},
            )
            assert pt_res.get("ok") is True and pt_res.get("passed", True) is True, pt_res
            assert not pt_res.get("blockers"), pt_res
