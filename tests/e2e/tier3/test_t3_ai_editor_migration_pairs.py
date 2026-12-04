"""Tier 3 pairwise cross-feature E2E tests: AI, Native Editor & Migration pairs (T3-10..T3-18, T3-27..T3-30)."""

from __future__ import annotations

import json
import sys
import urllib.parse
from pathlib import Path

E2E_ROOT = Path(__file__).resolve().parent.parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    create_aetherport_bundle,
    create_mock_forge3d_dir,
    create_unity_project_fixture,
    create_unreal_project_fixture,
    write_minimal_glb,
)
from lib.clients import (  # noqa: E402
    HostProcess,
    McpStdioClient,
    SaasProcess,
    StudioProcess,
)
from lib.inspectors import parse_license_token  # noqa: E402
from lib.mock_servers import HTTP_BYOK_PROVIDERS, MockByokServer  # noqa: E402
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402


@e2e_test(
    "T3-10",
    tier=3,
    features=["F4", "F5"],
    title="Native aether-studio.exe shell + GPU Object-ID picking & in-pass 3D Move/Rotate/Scale gizmos",
    requires=("has_host",),
    milestone="M2/M4",
)
def test_t3_10_studio_and_picking_gizmos(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_10_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            added = host.client.call(
                "native_scene_graph",
                {"action": "add", "name": "t3_10_gizmo_actor", "pos": [1.0, 0.5, -1.5]},
            )
            assert added.get("ok") is True, added
            ent_id = int(added["extra"]["spawned_id"])

            sel = host.client.call("native_scene_graph", {"action": "select", "id": ent_id})
            assert int(sel.get("selected_entity", -1)) == ent_id, sel

            moved = host.client.call(
                "native_scene_graph",
                {"action": "set_transform", "id": ent_id, "pos": [2.25, 1.0, -0.5]},
            )
            assert moved.get("ok") is True, moved

            jpg, _ = host.client.viewport_step(frames=1, look_yaw=0.15)
            assert jpg[:2] == b"\xff\xd8"

        if not (ctx.caps.has_studio and ctx.caps.has_cli_studio):
            raise SkipPendingImpl("M4 F4/F5 aether-studio.exe & GPU picking / 3D gizmos pending")

        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--smoke-test", "--headless-ui-test"],
            timeout=ctx.timeout,
        ) as studio:
            rc, out, err = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-11",
    tier=3,
    features=["F4", "F14"],
    title="Native aether-studio.exe + multi-turn in-editor agent chat & 11-provider BYOK pipeline",
    requires=("has_host",),
    milestone="M3/M4",
)
def test_t3_11_studio_and_byok_chat(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_11_") as iso, MockByokServer() as mock_srv:
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"FORGE3D_HOME": str(forge_dir)},
        ) as host:
            assert host.client is not None
            for prov in HTTP_BYOK_PROVIDERS:
                res = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"t3_11_key_{prov}",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert res.get("ok") is True, res

            for llm in ("openai_codex", "anthropic_claude"):
                chat = host.client.call(
                    "native_ai_agent_chat",
                    {"provider": llm, "prompt": "Audit scene layout", "auto_execute": False},
                )
                assert chat.get("fallback") is not True, chat
                assert "Mock " in str(chat.get("reply", "")), chat

            for gen_prov in ("meshy", "tripo", "forge3d_local"):
                gen = host.client.call(
                    "native_ai_generate_asset",
                    {"provider": gen_prov, "prompt": "Sci-fi barrier", "auto_spawn": False},
                )
                assert gen.get("ok") is True, f"{gen_prov} failed: {gen}"

            assert len(mock_srv.requests_for("openai_codex")) >= 1
            assert len(mock_srv.requests_for("meshy")) >= 1

        with McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05"
            tools = mcp.list_tools()
            assert len(tools) >= 10

        if not ctx.caps.has_studio:
            raise SkipPendingImpl("M4 F4/F14 aether-studio.exe in-editor multi-turn chat & BYOK UI pending")

        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--byok-smoke"],
            env_overrides={"FORGE3D_HOME": str(forge_dir)},
            timeout=ctx.timeout,
        ) as studio:
            rc, out, err = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-12",
    tier=3,
    features=["F4", "F23"],
    title="Native aether-studio.exe + SaaS Ed25519 aeth_lic_v2 lease & tier feature-gate enforcement",
    requires=("has_host", "has_saas"),
    milestone="M4/M6",
)
def test_t3_12_studio_and_saas_license_gates(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_12_") as iso:
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas:
            assert saas.client is not None
            st_st, co_starter = saas.client.checkout(tier="starter", email="starter@aether.local")
            assert st_st == 200 and co_starter.get("tier") == "starter", co_starter
            starter_key = urllib.parse.parse_qs(urllib.parse.urlparse(co_starter["url"]).query)["key"][0]
            st_s_lease, starter_lease_resp = saas.client.license_lease(
                api_key=starter_key, tier="starter", ttl_days=14
            )
            assert st_s_lease == 200 and starter_lease_resp.get("ok") is True, starter_lease_resp
            starter_token = str(starter_lease_resp["token"])
            starter_parsed = parse_license_token(starter_token)
            assert starter_parsed.payload.get("tier") == "starter", starter_parsed

            st_stu, co_studio = saas.client.checkout(tier="studio", email="studio@aether.local")
            assert st_stu == 200 and co_studio.get("tier") == "studio", co_studio
            studio_key = urllib.parse.parse_qs(urllib.parse.urlparse(co_studio["url"]).query)["key"][0]

            st_lease, lease_resp = saas.client.license_lease(api_key=studio_key, tier="studio", ttl_days=14)
            assert st_lease == 200 and lease_resp.get("ok") is True, lease_resp
            token = lease_resp["token"]
            parsed = parse_license_token(token)
            assert parsed.payload.get("tier") == "studio", parsed

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            act = host.client.call("native_license", {"action": "activate", "lease_token": token})
            assert act.get("active") is True and act.get("tier") == "studio", act

        if not (ctx.caps.has_lic_v2 and ctx.caps.has_studio):
            raise SkipPendingImpl("M4/M6 F4+F23 aeth_lic_v2 Ed25519 & aether-studio.exe feature gates pending")

        assert parsed.version == 2, f"Expected Ed25519 v2 license token, got v{parsed.version}"
        assert starter_parsed.version == 2, f"Expected Ed25519 v2 starter token, got v{starter_parsed.version}"
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--license-token", starter_token, "--check-feature", "encrypted_apak"],
            timeout=ctx.timeout,
        ) as studio_denied:
            rc_denied, out_denied, err_denied = studio_denied.wait(timeout=ctx.timeout)
            assert rc_denied != 0, (
                f"Expected starter tier to be rejected for encrypted_apak:\n{out_denied}\n{err_denied}"
            )

        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--license-token", token, "--check-feature", "encrypted_apak"],
            timeout=ctx.timeout,
        ) as studio:
            rc, out, err = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-13",
    tier=3,
    features=["F5", "F9"],
    title="GPU Object-ID picking / gizmo selection + live Material Graph edit & re-render",
    requires=("has_host",),
    milestone="M2/M4",
)
def test_t3_13_picking_and_material_graph(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_13_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180) as host:
            assert host.client is not None
            added = host.client.call(
                "native_scene_graph",
                {"action": "add", "name": "t3_13_mat_target", "pos": [0.0, 0.5, 0.0]},
            )
            ent_id = int(added["extra"]["spawned_id"])
            host.client.call("native_scene_graph", {"action": "select", "id": ent_id})

            p_before = iso.work / "before_mat.png"
            cap1 = host.client.call("native_capture_png", {"path": str(p_before), "frames": 1})
            assert p_before.is_file() and cap1.get("sha256"), cap1

            mut_mat = host.client.call(
                "native_scene_graph",
                {"action": "set_material_preset", "id": ent_id, "material_preset": "gold"},
            )
            assert mut_mat.get("ok") is True, mut_mat
            host.client.call(
                "native_scene_graph",
                {"action": "set_transform", "id": ent_id, "pos": [0.4, 0.7, -0.2]},
            )

            p_after = iso.work / "after_mat.png"
            cap2 = host.client.call("native_capture_png", {"path": str(p_after), "frames": 1})
            assert p_after.is_file() and cap2.get("sha256"), cap2
            assert cap1.get("sha256") != cap2.get("sha256"), (
                f"Expected rendered capture sha256 to change after material/transform edit: {cap1} vs {cap2}"
            )

            mat_tools = [t for t in ctx.caps.tools if "mat_graph" in t or "material_graph" in t]
            pick_tools = [t for t in ctx.caps.tools if t == "native_pick_object"] or [
                t for t in ctx.caps.tools if "pick" in t
            ]
            if not (ctx.caps.has_studio and mat_tools and pick_tools):
                raise SkipPendingImpl("M2/M4 F5+F9 GPU Object-ID pick & live Material Graph edit pending")

            picked = host.client.call(pick_tools[0], {"x": 160, "y": 90})
            assert isinstance(picked, dict), picked
            compiled = host.client.call(mat_tools[0], {"name": "LiveGoldGraph", "shading_model": "clearcoat"})
            assert compiled.get("ok") is True, compiled


@e2e_test(
    "T3-14",
    tier=3,
    features=["F8", "F10"],
    title="GPU-skinned character + dynamic BLAS refit under Bruneton physical sky & dynamic weather",
    requires=("has_host",),
    milestone="M2",
)
def test_t3_14_gpu_skinning_blas_under_sky_weather(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_14_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, ray_shadows=True, startup_timeout=max(45.0, ctx.timeout)) as host:
            assert host.client is not None
            atmos = host.client.call("native_set_atmosphere", {"fog_density": 0.015, "godray_strength": 0.7})
            assert "godray_strength" in atmos, atmos

            weather = host.client.call("native_set_weather", {"preset": "storm", "hour": 17.5, "step_dt": 0.2})
            assert float(weather.get("wind_speed_mps", 0.0)) > 0.0, weather

            facs = host.client.call("native_anim_editor", {"action": "set_facs", "params": {"jawOpen": 0.8}})
            assert isinstance(facs, dict), facs
            eval_res = host.client.call("native_anim_editor", {"action": "evaluate", "time": 0.4})
            assert isinstance(eval_res, dict), eval_res

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert fr.get("gpu") is True, fr

            intro = host.client.introspect()
            blob = json.dumps(intro).lower()
            if not ("blas_refit" in blob and "bruneton" in blob):
                raise SkipPendingImpl("M2 F8+F10 dynamic BLAS refit under Bruneton sky LUTs pending")

            assert fr.get("ray_shadows", True) is not False


@e2e_test(
    "T3-15",
    tier=3,
    features=["F11", "F12"],
    title="Semantic spatial placement API + closed-loop visual & playtest critics",
    requires=("has_host",),
    milestone="M3",
)
def test_t3_15_semantic_placement_and_critics(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_15_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            obs = host.client.call("observe", {"compact": True})
            assert isinstance(obs, dict), obs

            sp = host.client.call("spawn", {"kind": "monolith", "x": 1.0, "y": 0.5, "z": -1.0, "tag": "t3_15_crate"})
            assert isinstance(sp, dict), sp

            cap_path = iso.work / "t3_15_cap.png"
            cap = host.client.call("native_capture_png", {"path": str(cap_path), "frames": 1})
            assert cap_path.is_file() and cap.get("png_bytes", 0) > 100, cap

            play = host.client.call("boot_playable", {"goal": "explore"})
            assert play.get("playable") is True and int(play.get("entity_count", 0)) >= 1, play

            if not (
                ctx.caps.has_semantic_placement
                and ctx.caps.has_capture_diagnostic
                and ctx.caps.has_playtest_critic
            ):
                raise SkipPendingImpl(
                    "M3 F11+F12 semantic placement + capture_diagnostic + playtest_critic pending"
                )

            placed = host.client.call("place_on_ground", {"actor": "t3_15_crate"})
            assert isinstance(placed, dict) and placed.get("ok") is not False, placed
            clearance = host.client.call("keep_walkable_clearance", {"min_clearance_m": 1.0})
            assert isinstance(clearance, dict) and clearance.get("ok") is not False, clearance
            overlaps = host.client.call("audit_overlaps", {})
            assert isinstance(overlaps, dict) and len(overlaps.get("overlaps", [])) == 0, overlaps

            diag = host.client.call("capture_diagnostic", {"mode": "beauty", "angle": "overview"})
            assert isinstance(diag, dict) and diag.get("ok") is not False, diag
            critic = host.client.call("playtest_critic", {})
            assert isinstance(critic, dict) and critic.get("ok") is not False, critic


@e2e_test(
    "T3-16",
    tier=3,
    features=["F11", "F13"],
    title="Semantic spatial placement inside MCP transactions (begin_tx / audit_overlaps / rollback / commit)",
    requires=("has_host",),
    milestone="M3",
)
def test_t3_16_semantic_placement_in_mcp_transactions(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_16_") as iso:
        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05"
            assert mcp.ping() == {}

            wh0, err_wh = mcp.call_tool("world_hash", {})
            assert not err_wh and "hash" in wh0, wh0

            add_res, err_add = mcp.call_tool(
                "native_scene_graph",
                {"action": "add", "name": "t3_16_prop", "pos": [0.0, 0.5, 0.0]},
            )
            assert not err_add and add_res.get("ok") is True, add_res
            undo_res, err_undo = mcp.call_tool("native_scene_graph", {"action": "undo"})
            assert not err_undo and undo_res.get("ok") is True, undo_res

            if not (ctx.caps.has_tx_tools and ctx.caps.has_semantic_placement):
                raise SkipPendingImpl("M3 F11+F13 MCP begin_tx/commit/rollback + semantic placement pending")

            h0 = wh0["hash"]
            tx_rb, err1 = mcp.call_tool("begin_tx", {"label": "room_layout_rb"})
            assert not err1
            _, err_fill = mcp.call_tool("fill_room_layout", {"width": 6.0, "depth": 6.0, "count": 4})
            assert not err_fill
            _, err_rb = mcp.call_tool("rollback", {"tx_id": tx_rb.get("tx_id")})
            assert not err_rb
            wh_rb, _ = mcp.call_tool("world_hash", {})
            assert wh_rb["hash"] == h0, (wh_rb, h0)

            tx_cm, err2 = mcp.call_tool("begin_tx", {"label": "place_and_commit"})
            assert not err2
            _, err_fl = mcp.call_tool(
                "native_scene_graph",
                {"action": "spawn", "name": "t3_16_floor", "pos": [0.0, -0.5, 0.0], "scale": [12.0, 1.0, 12.0]},
            )
            assert not err_fl
            _, err_re = mcp.call_tool(
                "native_scene_graph",
                {"action": "spawn", "name": "t3_16_prop", "pos": [0.0, 1.5, 0.0]},
            )
            assert not err_re
            _, err_pg = mcp.call_tool("place_on_ground", {"actor": "t3_16_prop"})
            assert not err_pg
            audit, err_aud = mcp.call_tool("audit_overlaps", {})
            assert not err_aud and len(audit.get("overlaps", [])) == 0, audit
            _, err_cm = mcp.call_tool("commit", {"tx_id": tx_cm.get("tx_id")})
            assert not err_cm


@e2e_test(
    "T3-17",
    tier=3,
    features=["F12", "F20"],
    title="Unity/Unreal .aetherport migration + closed-loop visual & playtest critic parity",
    requires=("has_host",),
    milestone="M3/M5",
)
def test_t3_17_migration_and_critic_parity(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_17_") as iso:
        unity_dir = create_unity_project_fixture(iso.work / "unity_src")
        unreal_dir = create_unreal_project_fixture(iso.work / "unreal_src")
        bundle_dir = create_aetherport_bundle(iso.work / "sample.aetherport", engine="unity", as_zip=False)
        assert (bundle_dir / "parity" / "parity_report.json").is_file()

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            port_u = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unity_dir), "engine": "unity", "apply_to_scene": True},
            )
            assert len(port_u.get("entities", [])) >= 1, port_u

            port_ue = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unreal_dir), "engine": "unreal", "apply_to_scene": True},
            )
            assert len(port_ue.get("entities", [])) >= 1, port_ue

            fr = host.client.call("native_render_frame", {"frames": 2})
            assert fr.get("gpu") is True, fr
            cap = host.client.call(
                "native_capture_png",
                {"path": str(iso.work / "t3_17_ported.png"), "frames": 1},
            )
            assert cap.get("png_bytes", 0) > 100, cap

            if not (
                ctx.caps.has_aetherport
                and ctx.caps.has_capture_diagnostic
                and ctx.caps.has_playtest_critic
            ):
                raise SkipPendingImpl("M3/M5 F12+F20 .aetherport bundle + visual/playtest critic parity pending")

            imp_bundle = host.client.call(
                "native_port_project",
                {"action": "port_aetherport", "path": str(bundle_dir), "apply_to_scene": True},
            )
            assert isinstance(imp_bundle, dict), imp_bundle
            diag = host.client.call("capture_diagnostic", {"mode": "beauty", "angle": "front"})
            assert diag.get("ok") is not False, diag
            critic = host.client.call("playtest_critic", {})
            assert critic.get("ok") is not False, critic


@e2e_test(
    "T3-18",
    tier=3,
    features=["F14", "F20"],
    title="BYOK AI coding agent transpiler + Unity/Unreal .aetherport C#/Blueprint/shader migration",
    requires=("has_host",),
    milestone="M3/M5",
)
def test_t3_18_byok_transpiler_and_aetherport_migration(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_18_") as iso, MockByokServer() as mock_srv:
        unity_dir = create_unity_project_fixture(iso.work / "unity_transpile")
        bundle_dir = create_aetherport_bundle(iso.work / "transpile.aetherport", engine="unity", as_zip=False)
        assert (bundle_dir / "scripts" / "hero_logic.json").is_file()

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            si = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "openai_codex",
                    "api_key": "t3_18_codex_key",
                    "endpoint": mock_srv.endpoint_for("openai_codex"),
                },
            )
            assert si.get("ok") is True, si

            comp = host.client.call("native_port_project", {"action": "companion_script", "engine": "unity"})
            assert comp.get("ok") is True and "AetherExportUnity" in str(comp.get("script", "")), comp

            port_u = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unity_dir), "engine": "unity", "apply_to_scene": False},
            )
            assert len(port_u.get("entities", [])) >= 1, port_u

            chat = host.client.call(
                "native_ai_agent_chat",
                {
                    "provider": "openai_codex",
                    "prompt": "Transpile HeroController.cs movement logic to Aether LogicGraph",
                    "auto_execute": False,
                },
            )
            assert chat.get("fallback") is not True, chat
            assert len(mock_srv.requests_for("openai_codex")) >= 1

            if not ctx.caps.has_aetherport:
                raise SkipPendingImpl("M5 F20 .aetherport AI-assisted C#/Blueprint/shader transpiler pending")

            pre_port_reqs = len(mock_srv.requests_for("openai_codex"))
            transpiled = host.client.call(
                "native_port_project",
                {"action": "port_aetherport", "path": str(bundle_dir), "apply_to_scene": True},
            )
            assert isinstance(transpiled, dict), transpiled
            assert len(mock_srv.requests_for("openai_codex")) > pre_port_reqs, (
                f"Expected port_aetherport to invoke openai_codex transpiler "
                f"(before={pre_port_reqs}, after={len(mock_srv.requests_for('openai_codex'))})"
            )


@e2e_test(
    "T3-27",
    tier=3,
    features=["F12", "F13"],
    title="MCP begin_tx/commit/rollback + closed-loop visual critic (capture_diagnostic) & playtest_critic",
    requires=("has_host",),
    milestone="M3",
)
def test_t3_27_mcp_transactions_and_closed_loop_critics(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_27_") as iso:
        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05"

            obs, err_obs = mcp.call_tool("observe", {"compact": True})
            assert not err_obs and isinstance(obs, dict), obs
            sp, err_sp = mcp.call_tool("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": -3.0, "tag": "tx_critic_box"})
            assert not err_sp and isinstance(sp, dict), sp
            cap_p = iso.work / "t3_27_tx.png"
            cap, err_cap = mcp.call_tool("native_capture_png", {"path": str(cap_p), "frames": 1})
            assert not err_cap and cap_p.is_file() and cap.get("png_bytes", 0) > 100, cap
            play, err_play = mcp.call_tool("boot_playable", {"goal": "explore"})
            assert not err_play and play.get("playable") is True, play

            if not (
                ctx.caps.has_tx_tools
                and ctx.caps.has_capture_diagnostic
                and ctx.caps.has_playtest_critic
            ):
                raise SkipPendingImpl(
                    "M3 F12+F13 MCP begin_tx/commit/rollback + capture_diagnostic + playtest_critic loop pending"
                )

            wh0, _ = mcp.call_tool("world_hash", {})
            h0 = wh0["hash"]

            tx_bad, err1 = mcp.call_tool("begin_tx", {"label": "blocking_spawn"})
            assert not err1
            _, _ = mcp.call_tool("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": 0.0, "tag": "blocker"})
            _, err_crit = mcp.call_tool("playtest_critic", {})
            assert not err_crit
            _, err_rb = mcp.call_tool("rollback", {"tx_id": tx_bad.get("tx_id")})
            assert not err_rb
            wh_rb, _ = mcp.call_tool("world_hash", {})
            assert wh_rb["hash"] == h0

            tx_good, err2 = mcp.call_tool("begin_tx", {"label": "clean_spawn"})
            assert not err2
            _, _ = mcp.call_tool("spawn", {"kind": "monolith", "x": 4.0, "y": 0.5, "z": -2.0, "tag": "side_prop"})
            diag, err_diag = mcp.call_tool("capture_diagnostic", {"mode": "lighting_heatmap", "angle": "overview"})
            assert not err_diag and isinstance(diag, dict)
            critic_ok, err_cok = mcp.call_tool("playtest_critic", {})
            assert not err_cok and critic_ok.get("ok") is not False
            _, err_cm = mcp.call_tool("commit", {"tx_id": tx_good.get("tx_id")})
            assert not err_cm


@e2e_test(
    "T3-28",
    tier=3,
    features=["F9", "F20"],
    title=".aetherport Unity/Unreal shader/material import + node-based mat_graph compiler (WGSL/HLSL/DXIL/SPIR-V)",
    requires=("has_host",),
    milestone="M2/M5",
)
def test_t3_28_aetherport_material_and_mat_graph(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_28_") as iso:
        unity_dir = create_unity_project_fixture(iso.work / "unity_mat")
        bundle_dir = create_aetherport_bundle(iso.work / "mat_bundle.aetherport", engine="unity", as_zip=False)

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            port_u = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unity_dir), "engine": "unity", "apply_to_scene": True},
            )
            assert len(port_u.get("entities", [])) >= 1, port_u

            export_json = (bundle_dir / "aether_unity_export.json").read_text(encoding="utf-8")
            up_res = host.client.port_upload({"aether_unity_export.json": export_json}, engine="unity")
            assert len(up_res.get("entities", [])) >= 1, up_res

            fr = host.client.call("native_render_frame", {"frames": 1})
            assert fr.get("gpu") is True, fr

            mat_tools = [t for t in ctx.caps.tools if "mat_graph" in t or "material_graph" in t]
            if not (ctx.caps.has_aetherport and mat_tools):
                raise SkipPendingImpl(
                    "M2/M5 F9+F20 .aetherport shader/material import + mat_graph compiler pending"
                )

            compiled = host.client.call(
                mat_tools[0],
                {"name": "PortedMetalGraph", "targets": ["wgsl", "hlsl", "dxil", "spirv"]},
            )
            assert compiled.get("ok") is True, compiled


@e2e_test(
    "T3-29",
    tier=3,
    features=["F8", "F14"],
    title="Mock BYOK asset generation (tripo/meshy/rodin) + GPU import + bindless/GPU skinning & dynamic BLAS refit",
    requires=("has_host",),
    milestone="M2/M3",
)
def test_t3_29_byok_asset_gen_import_and_gpu_skinning(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_29_") as iso, MockByokServer() as mock_srv:
        glb_path = write_minimal_glb(iso.work / "byok_rig.glb")
        with HostProcess(ctx.binaries.aether_host, iso, ray_shadows=True, startup_timeout=max(45.0, ctx.timeout)) as host:
            assert host.client is not None
            for prov in ("tripo", "meshy", "rodin"):
                si = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"t3_29_key_{prov}",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert si.get("ok") is True, si

                gen = host.client.call(
                    "native_ai_generate_asset",
                    {"provider": prov, "prompt": "Rigged mech sentinel", "auto_spawn": False},
                )
                assert gen.get("ok") is True, f"{prov} failed: {gen}"
                assert len(mock_srv.requests_for(prov)) >= 1, prov

            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert "imported" in imp, imp

            ed = host.client.call("native_anim_editor", {"action": "inspect"})
            assert int(ed.get("bone_count", 0)) >= 20, ed
            fr = host.client.call("native_render_frame", {"frames": 1})
            assert fr.get("gpu") is True, fr

            intro = host.client.introspect()
            if "blas_refit" not in json.dumps(intro).lower():
                raise SkipPendingImpl(
                    "M2/M3 F8+F14 BYOK async GLB GPU-import + GPU skinning & dynamic BLAS refit pending"
                )

            dl_reqs = mock_srv.requests_for("tripo") + mock_srv.requests_for("meshy")
            assert any(r.method == "GET" and r.path.endswith(".glb") for r in dl_reqs), (
                f"Expected async BYOK GET .glb download for tripo/meshy, got: "
                f"{[(r.provider, r.method, r.path) for r in dl_reqs]}"
            )
            facs = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "params": {"jawOpen": 0.7, "eyeBlinkLeft": 0.3}},
            )
            assert isinstance(facs, dict), facs
            eval_res = host.client.call("native_anim_editor", {"action": "evaluate", "time": 0.25})
            assert isinstance(eval_res, dict), eval_res

            prof = host.client.call("native_profile_gpu", {"frames": 3, "warmup": 1})
            assert float(prof.get("blas_refit_ms", 0.0)) > 0.0, prof

            cap_path = iso.work / "t3_29_skinned.png"
            cap = host.client.call("native_capture_png", {"path": str(cap_path), "frames": 1})
            assert cap_path.is_file() and cap_path.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", cap
            assert int(cap.get("png_bytes", 0)) > 100, cap


@e2e_test(
    "T3-30",
    tier=3,
    features=["F12", "F14"],
    title="Multi-turn agent chat (native_ai_agent_chat) + playtest_critic + NavMesh repair loop",
    requires=("has_host",),
    milestone="M3",
)
def test_t3_30_agent_chat_and_playtest_critic_repair_loop(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_30_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            si = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "openai_codex",
                    "api_key": "t3_30_codex_key",
                    "endpoint": mock_srv.endpoint_for("openai_codex"),
                },
            )
            assert si.get("ok") is True, si

            turn1 = host.client.call(
                "native_ai_agent_chat",
                {"provider": "openai_codex", "prompt": "Turn 1: Check walkable path", "auto_execute": False},
            )
            assert turn1.get("fallback") is not True and "Mock " in str(turn1.get("reply", "")), turn1

            turn2 = host.client.call(
                "native_ai_agent_chat",
                {"provider": "openai_codex", "prompt": "Turn 2: Repair NavMesh blockage", "auto_execute": False},
            )
            assert turn2.get("fallback") is not True and "Mock " in str(turn2.get("reply", "")), turn2
            assert len(mock_srv.requests_for("openai_codex")) >= 2

            char_ai = host.client.call(
                "native_character_ai",
                {"dt": 0.016, "desired_move": [1.0, 0.0, 0.0], "speed": 3.0},
            )
            assert char_ai.get("ok") is True, char_ai
            human_ai = host.client.call("native_human_ai_step", {"steps": 2, "dt_s": 0.016})
            assert human_ai.get("ok") is True and len(human_ai.get("agents", [])) >= 1, human_ai

            if not ctx.caps.has_playtest_critic:
                raise SkipPendingImpl("M3 F12+F14 agent chat + playtest_critic NavMesh repair loop pending")

            critic = host.client.call("playtest_critic", {})
            assert isinstance(critic, dict) and critic.get("ok") is not False, critic
