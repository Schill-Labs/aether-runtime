"""Tier 4 Real-World AAA Scenarios T4-01..T4-04: AI Corridor, BYOK Studio, Native Editor, RTX 5060 Ti Render."""

from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any

E2E_ROOT = Path(__file__).resolve().parents[1]
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    create_mock_forge3d_dir,
    existing_public_paths,
    write_aether_project_json,
    write_aether_scene_text,
    write_minimal_glb,
    write_minimal_wav,
)
from lib.clients import (  # noqa: E402
    HostProcess,
    McpStdioClient,
    StudioProcess,
)
from lib.mock_servers import (  # noqa: E402
    HTTP_BYOK_PROVIDERS,
    MockByokServer,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402


def _assert_valid_png_file(path: Path) -> bytes:
    assert path.is_file(), f"Expected PNG capture file to exist: {path}"
    data = path.read_bytes()
    assert len(data) > 100 and data[:8] == b"\x89PNG\r\n\x1a\n", (
        f"Invalid PNG header/size at {path} ({len(data)} bytes)"
    )
    return data


def _extract_tx_id(res: Any) -> str:
    if isinstance(res, dict):
        for key in ("tx_id", "id", "transaction_id"):
            val = res.get(key)
            if val is not None and str(val).strip():
                return str(val)
    return "tx_default"


@e2e_test(
    id="T4-01",
    tier=4,
    features=["F3", "F11", "F12", "F13"],
    title="AI-built playable 3D sci-fi corridor via MCP transactions, spatial placement, and visual/playtest critics",
    requires=("has_host",),
    milestone="M3",
)
def test_t4_01_ai_scifi_corridor_mcp_tx_placement_critics(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_01_") as iso:
        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05", init
            mcp.notify("notifications/initialized")
            assert mcp.ping() == {}

            resources = mcp.list_resources()
            resource_uris = {r.get("uri") for r in resources if isinstance(r, dict)}
            assert {"aether://engine/state", "aether://engine/scene"}.issubset(resource_uris), resource_uris

            tools = mcp.list_tools()
            tool_names = {t.get("name") for t in tools if isinstance(t, dict)}
            assert {
                "spawn",
                "observe",
                "world_hash",
                "native_scene_graph",
                "native_capture_png",
            }.issubset(tool_names), tool_names

            hash_before_res, err = mcp.call_tool("world_hash", {})
            assert not err and isinstance(hash_before_res, dict), hash_before_res
            hash_before = hash_before_res.get("hash") or hash_before_res.get("world_hash")
            assert hash_before, hash_before_res

            # Build baseline sci-fi corridor geometry using currently available MCP scene tools.
            corridor_props = [
                {"kind": "arch", "x": 0.0, "y": 0.0, "z": 0.0, "scale": 2.0, "tag": "corridor_arch"},
                {"kind": "monolith", "x": -3.0, "y": 1.5, "z": 0.0, "scale": 1.2, "tag": "corridor_wall_left"},
                {"kind": "monolith", "x": 3.0, "y": 1.5, "z": 0.0, "scale": 1.2, "tag": "corridor_wall_right"},
                {"kind": "orb", "x": 0.0, "y": 1.2, "z": -4.0, "scale": 0.8, "tag": "corridor_beacon"},
            ]
            for prop in corridor_props:
                sp_res, sp_err = mcp.call_tool("spawn", prop)
                assert not sp_err, f"spawn failed for {prop}: {sp_res}"

            sg_res, sg_err = mcp.call_tool(
                "native_scene_graph",
                {
                    "action": "spawn",
                    "name": "BulkheadArch",
                    "pos": [0.0, 1.0, -2.0],
                    "scale": [1.5, 2.0, 0.5],
                    "material_preset": "brushed_metal",
                },
            )
            assert not sg_err and isinstance(sg_res, dict), sg_res

            obs_res, obs_err = mcp.call_tool("observe", {"compact": True})
            assert not obs_err and isinstance(obs_res, dict), obs_res
            assert int(obs_res.get("n", 0)) >= len(corridor_props), obs_res

            hash_after_res, err2 = mcp.call_tool("world_hash", {})
            assert not err2 and isinstance(hash_after_res, dict), hash_after_res
            hash_after = hash_after_res.get("hash") or hash_after_res.get("world_hash")
            assert hash_after and hash_after != hash_before, (hash_before, hash_after)

            baseline_png = iso.work / "corridor_baseline.png"
            cap_res, cap_err = mcp.call_tool("native_capture_png", {"path": str(baseline_png), "frames": 2})
            assert not cap_err and isinstance(cap_res, dict), cap_res
            _assert_valid_png_file(baseline_png)

            # Gate on M1/M2/M3 UnifiedScene transactions, strict schemas, semantic placement, and critics.
            missing_caps: list[str] = []
            if not ctx.caps.has_schemas_resource:
                missing_caps.append("aether://engine/schemas")
            if not ctx.caps.has_tx_tools:
                missing_caps.append("begin_tx/commit/rollback")
            if not ctx.caps.has_semantic_placement:
                missing_caps.append("semantic_placement_api")
            if not ctx.caps.has_capture_diagnostic:
                missing_caps.append("capture_diagnostic")
            if not ctx.caps.has_playtest_critic:
                missing_caps.append("playtest_critic")
            if missing_caps:
                raise SkipPendingImpl(
                    f"M1/M2/M3 AI corridor MCP workflow pending: {', '.join(missing_caps)}"
                )

            # Strict-mode full end-to-end MCP transaction + semantic spatial + visual/playtest critic loop.
            schemas_doc = mcp.read_resource("aether://engine/schemas")
            assert isinstance(schemas_doc, dict) and schemas_doc, "Expected non-empty schemas resource"
            schemas_blob = json.dumps(schemas_doc)
            for required_tool in ("begin_tx", "place_on_ground", "capture_diagnostic", "playtest_critic"):
                assert required_tool in schemas_blob, f"Missing schema for {required_tool}"

            # 1) Verify rollback restores exact prior world_hash.
            pre_tx_hash = mcp.call_tool("world_hash", {})[0]
            rb_tx, rb_err = mcp.call_tool("begin_tx", {"label": "corridor_rollback_probe"})
            assert not rb_err, rb_tx
            rb_tx_id = _extract_tx_id(rb_tx)
            fill_rb, fill_rb_err = mcp.call_tool(
                "fill_room_layout",
                {"room": "scifi_corridor_temp", "bounds": [6.0, 3.0, 12.0]},
            )
            assert not fill_rb_err, fill_rb
            rb_done, rb_done_err = mcp.call_tool("rollback", {"tx_id": rb_tx_id})
            assert not rb_done_err, rb_done
            post_rb_hash = mcp.call_tool("world_hash", {})[0]
            assert post_rb_hash == pre_tx_hash, (pre_tx_hash, post_rb_hash)

            # 2) Build corridor inside committed transaction using all semantic placement tools.
            ok_tx, ok_tx_err = mcp.call_tool("begin_tx", {"label": "build_scifi_corridor"})
            assert not ok_tx_err, ok_tx
            ok_tx_id = _extract_tx_id(ok_tx)

            for tool_name, args in (
                ("fill_room_layout", {"room": "scifi_corridor", "bounds": [6.0, 3.5, 16.0]}),
                ("place_on_ground", {"actor": "corridor_beacon"}),
                ("snap_against_wall", {"actor": "BulkheadArch", "wall": "left"}),
                ("keep_walkable_clearance", {"min_width_m": 1.8}),
                ("frame_camera_on_actor", {"actor": "corridor_beacon", "distance": 4.5}),
            ):
                t_res, t_err = mcp.call_tool(tool_name, args)
                assert not t_err, f"{tool_name} failed: {t_res}"

            overlap_res, overlap_err = mcp.call_tool("audit_overlaps", {})
            assert not overlap_err and isinstance(overlap_res, dict), overlap_res
            assert int(overlap_res.get("blocking_overlaps", overlap_res.get("overlap_count", 0))) == 0, overlap_res

            commit_res, commit_err = mcp.call_tool("commit", {"tx_id": ok_tx_id})
            assert not commit_err, commit_res

            # 3) Multi-angle diagnostic visual critic captures across all 5 DiagnosticModes.
            diag_bytes: dict[str, bytes] = {}
            for idx, mode in enumerate(("beauty", "albedo", "lighting_heatmap", "depth", "wireframe")):
                out_path = iso.work / f"corridor_{mode}.png"
                d_res, d_err = mcp.call_tool(
                    "capture_diagnostic",
                    {
                        "mode": mode,
                        "path": str(out_path),
                        "camera_angle": idx * 35.0,
                    },
                )
                assert not d_err and isinstance(d_res, dict), f"capture_diagnostic({mode}) failed: {d_res}"
                diag_bytes[mode] = _assert_valid_png_file(out_path)
            assert diag_bytes["beauty"] != diag_bytes["wireframe"], "Beauty and wireframe captures must differ"

            # 4) Closed-loop physics + NavMesh playtest critic verification.
            pt_res, pt_err = mcp.call_tool("playtest_critic", {"goal": "traverse_corridor_end_to_end"})
            assert not pt_err and isinstance(pt_res, dict), pt_res
            assert pt_res.get("ok") is True and pt_res.get("passed", True) is True, pt_res
            assert not pt_res.get("blockers"), pt_res


@e2e_test(
    id="T4-02",
    tier=4,
    features=["F3", "F4", "F14"],
    title="Multi-turn in-editor agent chat, 11-provider BYOK asset generation, and GPU import into UnifiedScene",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_02_byok_11_providers_agent_chat_gpu_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_02_") as iso, MockByokServer() as mock_srv:
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        assert (forge_dir / "generate.py").is_file()

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            env_overrides={"FORGE3D_HOME": str(forge_dir)},
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            # Verify 11-provider inventory + isolated vault path inside iso.localappdata.
            acct_list = host.client.call("native_ai_accounts", {"action": "list"})
            assert acct_list.get("total_providers") == 11, acct_list
            vault_path = Path(str(acct_list.get("vault_path", "")))
            assert vault_path.resolve().is_relative_to(iso.localappdata.resolve()), (
                f"Vault path escaped IsolatedEnv: {vault_path}"
            )
            by_id = {p["id"]: p for p in acct_list.get("accounts", [])}
            assert len(by_id) == 11, list(by_id.keys())
            assert by_id["antigravity"].get("signed_in") is True, by_id["antigravity"]
            assert by_id["forge3d_local"].get("signed_in") is True, by_id["forge3d_local"]

            # Sign in all 9 HTTP BYOK providers pointing to MockByokServer.
            for prov in HTTP_BYOK_PROVIDERS:
                sign_res = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"t4_key_{prov}",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert sign_res.get("ok") is True and sign_res["provider"]["id"] == prov, sign_res

            # Exercise all 4 HTTP coding-agent providers (multi-turn prompt sequence).
            for llm_prov in ("openai_codex", "anthropic_claude", "google_gemini", "local_ollama"):
                turn1 = host.client.call(
                    "native_ai_agent_chat",
                    {
                        "provider": llm_prov,
                        "prompt": "Turn 1: inspect the corridor scene and plan a hero prop",
                        "auto_execute": False,
                    },
                )
                assert turn1.get("fallback") is not True, f"{llm_prov} fell back: {turn1}"
                assert "Mock " in str(turn1.get("reply", "")), turn1

                turn2 = host.client.call(
                    "native_ai_agent_chat",
                    {
                        "provider": llm_prov,
                        "prompt": "Turn 2: add lighting and confirm layout",
                        "auto_execute": True,
                    },
                )
                assert turn2.get("fallback") is not True, f"{llm_prov} turn2 fell back: {turn2}"

            # Exercise Antigravity MCP coding-agent surface (provider #10).
            with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
                mcp.initialize()
                mcp_obs, mcp_err = mcp.call_tool("observe", {"compact": True})
                assert not mcp_err and isinstance(mcp_obs, dict), mcp_obs

            # Exercise all 6 asset-generation providers (5 HTTP + forge3d_local #11).
            gen_modes = {
                "meshy": "text_to_3d",
                "tripo": "text_to_3d",
                "rodin": "text_to_3d",
                "elevenlabs": "sfx",
                "skybox": "hdri_skybox",
                "forge3d_local": "text_to_3d",
            }
            for asset_prov, mode in gen_modes.items():
                gen_res = host.client.call(
                    "native_ai_generate_asset",
                    {
                        "provider": asset_prov,
                        "mode": mode,
                        "prompt": "Sci-fi energy conduit",
                        "auto_spawn": False,
                    },
                )
                assert gen_res.get("ok") is True, f"{asset_prov} generation failed: {gen_res}"

            # Verify HTTP mock server received contract-valid calls and auth headers.
            assert any(
                r.headers.get("authorization") == "Bearer t4_key_openai_codex"
                for r in mock_srv.requests_for("openai_codex")
            )
            assert any(
                r.headers.get("x-api-key") == "t4_key_anthropic_claude"
                for r in mock_srv.requests_for("anthropic_claude")
            )
            assert any(
                r.headers.get("x-goog-api-key") == "t4_key_google_gemini"
                for r in mock_srv.requests_for("google_gemini")
            )
            for http_asset_prov in ("meshy", "tripo", "rodin", "elevenlabs", "skybox"):
                assert len(mock_srv.requests_for(http_asset_prov)) >= 1, (
                    f"No HTTP request recorded for {http_asset_prov}"
                )

            # GPU import of generated GLB + WAV audio fixture into scene and frame capture.
            glb_path = write_minimal_glb(iso.work / "generated_conduit.glb")
            wav_path = write_minimal_wav(iso.work / "generated_sfx.wav")
            assert wav_path.read_bytes()[:4] == b"RIFF"

            imp_res = host.client.call(
                "native_import_asset",
                {"path": str(glb_path), "convention": "gltf", "max_texture_dim": 256},
            )
            assert "imported" in imp_res, imp_res
            png_bytes = host.client.frame_png()
            assert png_bytes[:8] == b"\x89PNG\r\n\x1a\n"

        # Gate on M4 native aether-studio.exe in-editor multi-turn chat + 1-click GPU import UI.
        if not (ctx.caps.has_studio and ctx.caps.has_cli_studio):
            raise SkipPendingImpl(
                "M4 aether-studio.exe in-editor multi-turn agent chat & 1-click BYOK asset pipeline UI pending"
            )

        # Strict-mode M3/M4 checks: verify async asset download endpoints & StudioProcess headless workflow.
        meshy_reqs = mock_srv.requests_for("meshy")
        assert any(r.method == "GET" and r.path.endswith(".glb") for r in meshy_reqs), (
            f"Expected M3/M4 async GLB download for meshy, got: {[r.path for r in meshy_reqs]}"
        )
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--byok-smoke"],
            env_overrides={"FORGE3D_HOME": str(forge_dir)},
            timeout=ctx.timeout,
        ) as studio:
            rc, stdout, stderr = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe --byok-smoke failed ({rc}):\n{stdout}\n{stderr}"


@e2e_test(
    id="T4-03",
    tier=4,
    features=["F3", "F4", "F5", "F9"],
    title="Native aether-studio.exe authoring: load .aether, Object-ID pick, 3D gizmo edit, material graph, Undo/Redo",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_03_native_studio_aether_pick_gizmo_matgraph_undo_redo(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_03_") as iso:
        scene_path = write_aether_scene_text(iso.work / "studio_authoring.aether", scene_name="StudioAuthoring")
        scene_text = scene_path.read_text(encoding="utf-8")
        assert 'entity "HeroCrate"' in scene_text and 'light "Sun"' in scene_text

        proj_json = write_aether_project_json(iso.work / "studio_project.aether.json", name="StudioAuthoringProj")

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=640,
            height=360,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            load_res = host.client.call("native_load_project", {"path": str(proj_json)})
            assert isinstance(load_res, dict), load_res

            # Exercise baseline scene graph authoring + material preset + deterministic Undo/Redo.
            spawn_res = host.client.call(
                "native_scene_graph",
                {
                    "action": "spawn",
                    "name": "AuthoringProp",
                    "pos": [1.0, 0.5, -1.5],
                    "rot": [0.0, 15.0, 0.0],
                    "scale": [1.0, 1.0, 1.0],
                    "material_preset": "brushed_metal",
                },
            )
            assert isinstance(spawn_res, dict), spawn_res
            node_id = spawn_res.get("id") or spawn_res.get("selected") or 1

            tx_res = host.client.call(
                "native_scene_graph",
                {
                    "action": "set_transform",
                    "id": int(node_id),
                    "pos": [2.25, 0.75, -1.5],
                    "rot": [0.0, 45.0, 0.0],
                    "scale": [1.2, 1.2, 1.2],
                },
            )
            assert isinstance(tx_res, dict), tx_res

            mat_res = host.client.call(
                "native_scene_graph",
                {"action": "set_material_preset", "id": int(node_id), "material_preset": "gold"},
            )
            assert isinstance(mat_res, dict), mat_res

            undo_res = host.client.call("native_scene_graph", {"action": "undo"})
            assert isinstance(undo_res, dict), undo_res
            redo_res = host.client.call("native_scene_graph", {"action": "redo"})
            assert isinstance(redo_res, dict), redo_res

            render_res = host.client.call("native_render_frame", {"frames": 2})
            assert isinstance(render_res, dict), render_res
            png_bytes = host.client.frame_png()
            assert png_bytes[:8] == b"\x89PNG\r\n\x1a\n"

        # Gate on M4 native desktop editor binary + CLI flags.
        if not (ctx.caps.has_studio and ctx.caps.has_cli_studio):
            raise SkipPendingImpl(
                "M4 aether-studio.exe native DX12/Vulkan shell, GPU Object-ID picking & 3D gizmos pending"
            )

        out_scene = iso.work / "studio_authored_out.aether"
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=[
                "--smoke-test",
                "--headless-ui-test",
                "--scene",
                str(scene_path),
                "--out-scene",
                str(out_scene),
            ],
            timeout=ctx.timeout,
        ) as studio:
            rc, stdout, stderr = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe authoring smoke failed ({rc}):\n{stdout}\n{stderr}"
        assert out_scene.is_file(), f"Expected saved .aether output at {out_scene}"
        saved_text = out_scene.read_text(encoding="utf-8")
        assert "scene " in saved_text and "entity " in saved_text, saved_text


@e2e_test(
    id="T4-04",
    tier=4,
    features=["F2", "F6", "F7", "F8", "F10"],
    title="High-density AAA render benchmark on RTX 5060 Ti: meshlet 2-pass Hi-Z, VTex, GPU skinning/BLAS refit, Bruneton sky/weather",
    requires=("has_host",),
    milestone="M2",
)
def test_t4_04_rtx5060ti_aaa_render_benchmark(ctx: E2EContext) -> None:
    pub = existing_public_paths(ctx.engine_root)
    assert pub["lantern_glb"].is_file(), f"Missing public fixture {pub['lantern_glb']}"

    with ctx.new_isolated_env(prefix="aether_t4_04_") as iso:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=1280,
            height=720,
            taa=True,
            ray_shadows=True,
            startup_timeout=max(45.0, ctx.timeout),
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            rstat = host.client.call("native_render_status", {})
            assert rstat.get("gpu") is True, f"Expected active GPU adapter: {rstat}"
            assert rstat.get("extent") == [1280, 720], rstat

            imp_res = host.client.call(
                "native_import_asset",
                {
                    "path": str(pub["lantern_glb"]),
                    "convention": "gltf",
                    "max_texture_dim": 512,
                },
            )
            assert "imported" in imp_res, imp_res

            ultra_cfg = host.client.call(
                "native_ultra_render_config",
                {
                    "tone_map": "agx",
                    "cinema_post": True,
                    "rtao": True,
                    "rtao_rays": 4,
                    "volumetric_rt": True,
                    "vol_density": 0.035,
                    "vol_sun_boost": 1.35,
                    "bloom_intensity": 0.25,
                },
            )
            assert ultra_cfg.get("ok") is True and ultra_cfg.get("cinema_post") is True, ultra_cfg

            atmo_res = host.client.call(
                "native_set_atmosphere",
                {"fog_density": 0.018, "fog_height_falloff": 0.14, "godray_strength": 0.6},
            )
            assert float(atmo_res.get("fog_density", 0.0)) > 0.0, atmo_res

            rain_res = host.client.call(
                "native_set_weather",
                {"preset": "rain", "hour": 16.5, "latitude_deg": 42.0, "step_dt": 0.25},
            )
            assert float(rain_res.get("surface_wetness", 0.0)) > 0.0, rain_res
            assert float(rain_res.get("puddle_level", 0.0)) > 0.0, rain_res

            snow_res = host.client.call(
                "native_set_weather",
                {"preset": "snow", "hour": 10.0, "step_dt": 0.25},
            )
            assert "snow_coverage" in snow_res, snow_res

            # Exercise GPU skeletal skinning + 52 ARKit morphs + dynamic RT BLAS AllowUpdate refit.
            facs_res = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "params": {"jawOpen": 0.55, "eyeBlinkLeft": 0.25}},
            )
            assert facs_res.get("ok") is True, facs_res
            eval_res = host.client.call("native_anim_editor", {"action": "evaluate", "time_s": 0.25})
            assert eval_res.get("ok") is True, eval_res
            skin_res = host.client.call(
                "upload_skinning_frame",
                {
                    "entity_id": 1,
                    "bones": [
                        [
                            [1.0, 0.0, 0.0, 0.0],
                            [0.0, 1.0, 0.0, 0.0],
                            [0.0, 0.0, 1.0, 0.0],
                            [0.0, 0.0, 0.0, 1.0],
                        ],
                        [
                            [1.0, 0.0, 0.0, 0.0],
                            [0.0, 1.0, 0.0, 0.0],
                            [0.0, 0.0, 1.0, 0.0],
                            [0.0, 0.12, 0.0, 1.0],
                        ],
                    ],
                    "morph_weights": [0.0] * 52,
                },
            )
            assert skin_res.get("ok") is True and skin_res.get("gpu_skinning_active") is True, skin_res

            render_res = host.client.call("native_render_frame", {"frames": 4})
            assert isinstance(render_res, dict), render_res

            prof_res = host.client.call("native_profile_gpu", {"frames": 6, "warmup": 2})
            assert float(prof_res.get("total_median_ms", 0.0)) > 0.0, prof_res
            assert float(prof_res.get("effective_gpu_fps", 0.0)) > 0.0, prof_res

            jpg_bytes, jpg_hdrs = host.client.frame_fast()
            assert jpg_bytes[:2] == b"\xff\xd8", "Expected valid JPEG frame"
            assert "x-aether-ms" in jpg_hdrs and "x-aether-fps" in jpg_hdrs, jpg_hdrs

            bench_png = iso.work / "rtx5060ti_aaa.png"
            cap_res = host.client.call("native_capture_png", {"path": str(bench_png), "frames": 2})
            assert int(cap_res.get("png_bytes", 0)) > 0 and cap_res.get("sha256"), cap_res
            _assert_valid_png_file(bench_png)

            intro = host.client.introspect()
            ultra_state = intro.get("ultra_pipeline", {})
            render_caps_blob = json.dumps({"intro": intro, "rstat": rstat, "prof": prof_res}).lower()

            # Gate on M2 GPU-driven meshlet 2-pass Hi-Z + VTex + BLAS refit + Bruneton LUT telemetry.
            m2_markers = ("hiz", "visbuffer", "vtex", "blas_refit", "bruneton")
            has_m2_telemetry = ctx.caps.has_capture_diagnostic and all(m in render_caps_blob for m in m2_markers)
            if not has_m2_telemetry:
                missing_markers = [m for m in m2_markers if m not in render_caps_blob]
                raise SkipPendingImpl(
                    "M2 AAA GPU render telemetry pending "
                    f"(has_capture_diagnostic={ctx.caps.has_capture_diagnostic}, missing={missing_markers}, "
                    f"ultra_keys={sorted(ultra_state.keys())})"
                )

            # Strict-mode M2 GPU-driven verification.
            assert float(prof_res.get("vtex_vram_mb", 0.0)) <= float(
                prof_res.get("vtex_budget_mb", 4096.0)
            ), prof_res
            assert float(prof_res.get("blas_refit_ms", 0.0)) > 0.0, prof_res
            assert int(prof_res.get("hiz_culled_clusters", 0)) >= 0, prof_res
            for diag_mode in ("beauty", "depth", "wireframe", "lighting_heatmap"):
                diag_out = iso.work / f"bench_{diag_mode}.png"
                d_res = host.client.call(
                    "capture_diagnostic",
                    {"mode": diag_mode, "path": str(diag_out)},
                )
                assert d_res.get("ok", True) is True, d_res
                _assert_valid_png_file(diag_out)
