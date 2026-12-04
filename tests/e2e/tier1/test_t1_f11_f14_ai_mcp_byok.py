"""Tier 1 happy-path E2E tests for Features F11–F14 (AI Spatial Placement, Critics, MCP/TX, & 11-Provider BYOK)."""

from __future__ import annotations

import hashlib
import json
import math
import shutil
from pathlib import Path
from typing import Any

from fixtures.generators import create_mock_forge3d_dir, existing_public_paths
from lib.clients import HostProcess, McpStdioClient
from lib.mock_servers import HTTP_BYOK_PROVIDERS, MockByokServer
from lib.registry import E2EContext, SkipPendingImpl, e2e_test


def _tool_map(tools_payload: dict[str, Any]) -> dict[str, dict[str, Any]]:
    out: dict[str, dict[str, Any]] = {}
    for item in tools_payload.get("tools", []):
        if isinstance(item, dict) and isinstance(item.get("name"), str):
            out[item["name"]] = item
    return out


def _node_by_name(nodes: list[dict[str, Any]], name: str) -> dict[str, Any] | None:
    for node in nodes:
        if node.get("name") == name:
            return node
    return None


def _node_by_id(nodes: list[dict[str, Any]], entity_id: int) -> dict[str, Any] | None:
    for node in nodes:
        if node.get("id") == entity_id:
            return node
    return None


def _node_pos(node: dict[str, Any]) -> list[float]:
    pos = node.get("pos") or node.get("position") or node.get("local_pos") or node.get("world_pos")
    assert isinstance(pos, list) and len(pos) == 3, f"Node missing 3D position: {node!r}"
    return [float(v) for v in pos]


def _require_live_tool(tools_by_name: dict[str, dict[str, Any]], tool_name: str, reason: str) -> dict[str, Any]:
    spec = tools_by_name.get(tool_name)
    if spec is None:
        raise SkipPendingImpl(reason)
    return spec


def _assert_vec_close(actual: Any, expected: list[float], tol: float = 0.02) -> None:
    assert isinstance(actual, list) and len(actual) == len(expected), f"Expected vec{len(expected)}, got {actual!r}"
    for a, e in zip(actual, expected):
        assert math.isfinite(float(a)), f"Non-finite coordinate in {actual!r}"
        assert abs(float(a) - float(e)) <= tol, f"Expected {expected!r} +/- {tol}, got {actual!r}"


def _build_spatial_id_args(tool_spec: dict[str, Any], entity_id: int, extra: dict[str, Any] | None = None) -> dict[str, Any]:
    props = tool_spec.get("inputSchema", {}).get("properties", {})
    args: dict[str, Any] = {}
    if "entity_id" in props:
        args["entity_id"] = entity_id
    elif "actor_id" in props:
        args["actor_id"] = entity_id
    elif "target_id" in props:
        args["target_id"] = entity_id
    else:
        args["id"] = entity_id
    if extra:
        args.update(extra)
    return args


# =============================================================================
# F11: Semantic Spatial Placement API (M3)
# =============================================================================


@e2e_test(
    id="T1_F11_01",
    tier=1,
    features=["F11"],
    title="Place actor flush on ground via semantic place_on_ground tool",
    requires=("has_host", "tool:place_on_ground"),
    milestone="M3",
)
def test_f11_place_on_ground(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f11_01_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        spec = _require_live_tool(
            tools_by_name,
            "place_on_ground",
            "M3 pending: place_on_ground not yet exposed",
        )

        host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "FloorSlab", "pos": [0.0, -0.1, 0.0], "scale": [20.0, 0.2, 20.0]},
        )
        spawned = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "DropCrate", "pos": [2.0, 5.0, -3.0], "scale": [1.0, 1.0, 1.0]},
        )
        prop_id = int(spawned["extra"]["spawned_id"])

        res = host.client.call("place_on_ground", _build_spatial_id_args(spec, prop_id))
        assert isinstance(res, dict) and res.get("ok") is True, res

        sg = host.client.call("native_scene_graph", {"action": "inspect"})
        node = _node_by_id(sg["nodes"], prop_id)
        assert node is not None, sg
        y_pos = _node_pos(node)[1]
        assert 0.0 <= y_pos <= 1.5 and y_pos < 5.0, f"Expected DropCrate settled near ground, got y={y_pos}"


@e2e_test(
    id="T1_F11_02",
    tier=1,
    features=["F11"],
    title="Snap prop flush against wall via semantic snap_against_wall tool",
    requires=("has_host", "tool:snap_against_wall"),
    milestone="M3",
)
def test_f11_snap_against_wall(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f11_02_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        spec = _require_live_tool(
            tools_by_name,
            "snap_against_wall",
            "M3 pending: snap_against_wall not yet exposed",
        )

        wall = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "NorthWall", "pos": [0.0, 1.5, -5.0], "scale": [8.0, 3.0, 0.4]},
        )
        wall_id = int(wall["extra"]["spawned_id"])
        cabinet = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "Cabinet", "pos": [0.0, 0.5, -2.0], "scale": [1.2, 1.8, 0.6]},
        )
        cab_id = int(cabinet["extra"]["spawned_id"])

        props = spec.get("inputSchema", {}).get("properties", {})
        extra: dict[str, Any] = {}
        if "wall_id" in props:
            extra["wall_id"] = wall_id
        if "direction" in props:
            extra["direction"] = [0.0, 0.0, -1.0]
        elif "dir" in props:
            extra["dir"] = [0.0, 0.0, -1.0]
        res = host.client.call("snap_against_wall", _build_spatial_id_args(spec, cab_id, extra))
        assert isinstance(res, dict) and res.get("ok") is True, res

        sg = host.client.call("native_scene_graph", {"action": "inspect"})
        node = _node_by_id(sg["nodes"], cab_id)
        assert node is not None, sg
        z_pos = _node_pos(node)[2]
        assert -5.0 <= z_pos < -2.0, f"Expected Cabinet snapped toward NorthWall (-5.0), got z={z_pos}"


@e2e_test(
    id="T1_F11_03",
    tier=1,
    features=["F11"],
    title="Populate bounded room layout via semantic fill_room_layout tool",
    requires=("has_host", "tool:fill_room_layout"),
    milestone="M3",
)
def test_f11_fill_room_layout(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f11_03_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        spec = _require_live_tool(
            tools_by_name,
            "fill_room_layout",
            "M3 pending: fill_room_layout not yet exposed",
        )

        before_sg = host.client.call("native_scene_graph", {"action": "inspect"})
        before_count = int(before_sg["entity_count"])

        props = spec.get("inputSchema", {}).get("properties", {})
        args: dict[str, Any] = {}
        if "bounds_min" in props and "bounds_max" in props:
            args["bounds_min"] = [-6.0, 0.0, -6.0]
            args["bounds_max"] = [6.0, 3.0, 6.0]
        elif "min" in props and "max" in props:
            args["min"] = [-6.0, 0.0, -6.0]
            args["max"] = [6.0, 3.0, 6.0]
        else:
            args["center"] = [0.0, 0.0, 0.0]
            args["size"] = [12.0, 3.0, 12.0]
        if "theme" in props:
            args["theme"] = "sci_fi_corridor"
        if "count" in props:
            args["count"] = 4

        res = host.client.call("fill_room_layout", args)
        assert isinstance(res, dict) and res.get("ok") is True, res

        after_sg = host.client.call("native_scene_graph", {"action": "inspect"})
        assert int(after_sg["entity_count"]) > before_count, after_sg
        new_nodes = after_sg["nodes"][before_count:]
        assert len(new_nodes) >= 2, after_sg
        positions: list[tuple[float, float]] = []
        for n in new_nodes:
            x, y, z = _node_pos(n)
            assert -6.5 <= x <= 6.5 and -6.5 <= z <= 6.5 and y >= -0.05, n
            positions.append((round(x, 3), round(z, 3)))
        assert len(set(positions)) >= 2, f"Expected distinct room prop placements, got {positions}"


@e2e_test(
    id="T1_F11_04",
    tier=1,
    features=["F11"],
    title="Maintain walkable corridor clearance via keep_walkable_clearance",
    requires=("has_host", "tool:keep_walkable_clearance"),
    milestone="M3",
)
def test_f11_keep_walkable_clearance(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f11_04_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        spec = _require_live_tool(
            tools_by_name,
            "keep_walkable_clearance",
            "M3 pending: keep_walkable_clearance not yet exposed",
        )

        obs = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "CorridorBlocker", "pos": [0.0, 0.5, 0.0], "scale": [1.0, 1.0, 1.0]},
        )
        obs_id = int(obs["extra"]["spawned_id"])

        props = spec.get("inputSchema", {}).get("properties", {})
        args: dict[str, Any] = {"min_width": 1.2}
        if "start" in props and "end" in props:
            args["start"] = [0.0, 0.0, -3.0]
            args["end"] = [0.0, 0.0, 3.0]
        elif "from" in props and "to" in props:
            args["from"] = [0.0, 0.0, -3.0]
            args["to"] = [0.0, 0.0, 3.0]

        res = host.client.call("keep_walkable_clearance", args)
        assert isinstance(res, dict) and res.get("ok") is True, res

        sg = host.client.call("native_scene_graph", {"action": "inspect"})
        node = _node_by_id(sg["nodes"], obs_id)
        assert node is not None, sg
        x_pos = _node_pos(node)[0]
        assert abs(x_pos) >= 0.6, f"Corridor not cleared: CorridorBlocker at x={x_pos}, res={res}"


@e2e_test(
    id="T1_F11_05",
    tier=1,
    features=["F11"],
    title="Frame active viewport camera on target actor via frame_camera_on_actor",
    requires=("has_host", "tool:frame_camera_on_actor"),
    milestone="M3",
)
def test_f11_frame_camera_on_actor(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f11_05_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        spec = _require_live_tool(
            tools_by_name,
            "frame_camera_on_actor",
            "M3 pending: frame_camera_on_actor not yet exposed",
        )

        actor = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "HeroActor", "pos": [4.0, 1.0, -4.0], "scale": [1.0, 1.8, 1.0]},
        )
        actor_id = int(actor["extra"]["spawned_id"])

        res = host.client.call("frame_camera_on_actor", _build_spatial_id_args(spec, actor_id))
        assert isinstance(res, dict) and res.get("ok") is True, res

        cam_after = host.client.introspect().get("camera")
        cam_dict = cam_after if isinstance(cam_after, dict) else {}
        target = res["target"] if "target" in res else cam_dict.get("target")
        eye = res["eye"] if "eye" in res else cam_dict.get("eye")
        assert isinstance(target, list) and len(target) == 3, (res, cam_after)
        assert isinstance(eye, list) and len(eye) == 3, (res, cam_after)
        _assert_vec_close(target, [4.0, 1.0, -4.0], tol=1.5)
        dist = math.sqrt(sum((float(a) - float(b)) ** 2 for a, b in zip(eye, target)))
        assert math.isfinite(dist) and dist > 0.5, f"Expected unobstructed camera distance, got {dist}"

        png = host.client.frame_png()
        assert png.startswith(b"\x89PNG\r\n\x1a\n") and len(png) > 256


@e2e_test(
    id="T1_F11_06",
    tier=1,
    features=["F11"],
    title="Audit non-overlapping scene props cleanly via audit_overlaps",
    requires=("has_host", "tool:audit_overlaps"),
    milestone="M3",
)
def test_f11_audit_overlaps(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f11_06_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        _require_live_tool(
            tools_by_name,
            "audit_overlaps",
            "M3 pending: audit_overlaps not yet exposed",
        )

        host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "PropLeft", "pos": [-3.0, 0.5, 0.0], "scale": [1.0, 1.0, 1.0]},
        )
        host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "PropRight", "pos": [3.0, 0.5, 0.0], "scale": [1.0, 1.0, 1.0]},
        )

        res = host.client.call("audit_overlaps", {})
        assert isinstance(res, dict) and res.get("ok") is True, res
        assert "overlaps" in res or "overlap_count" in res, f"Missing overlap telemetry in audit_overlaps response: {res}"
        if "overlaps" in res:
            overlaps = res["overlaps"]
            assert isinstance(overlaps, list) and len(overlaps) == 0, res
        if "overlap_count" in res:
            overlap_count = res["overlap_count"]
            assert not isinstance(overlap_count, bool) and int(overlap_count) == 0, res


# =============================================================================
# F12: Closed-Loop Visual & Playtest Critics
# =============================================================================


@e2e_test(
    id="T1_F12_01",
    tier=1,
    features=["F12"],
    title="Beauty render capture and automated image quality telemetry gates via native_capture_png",
    requires=("has_host",),
)
def test_f12_beauty_capture_and_quality_gates(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f12_01_") as iso, HostProcess(
        ctx.binaries.aether_host, iso, width=320, height=180
    ) as host:
        assert host.client is not None
        pub = existing_public_paths(ctx.engine_root)
        lantern = pub["lantern_glb"]
        if lantern.is_file():
            lantern_copy = iso.path("Lantern.glb")
            shutil.copy2(lantern, lantern_copy)
            host.client.call("native_import_asset", {"path": str(lantern_copy), "normalize_extent": 4.0})
        else:
            host.client.call("boot_playable", {"goal": "visual critic beauty check"})

        host.client.call("native_render_config", {"rt_gi": True, "tone_map": "aces", "exposure": 1.1})
        out_png = iso.path("captures", "beauty_critic.png")
        cap = host.client.call("native_capture_png", {"frames": 4, "path": str(out_png)})

        assert out_png.is_file(), "Expected PNG written to scratch path"
        raw_png = out_png.read_bytes()
        assert raw_png.startswith(b"\x89PNG\r\n\x1a\n"), "Invalid PNG signature"
        assert int(cap["width"]) == 320 and int(cap["height"]) == 180, cap
        assert int(cap["frames_rendered"]) == 4, cap
        assert int(cap["png_bytes"]) == len(raw_png) and len(raw_png) > 512, cap
        assert isinstance(cap["sha256"], str) and len(cap["sha256"]) == 64, cap

        quality = cap["quality"]
        assert int(quality["unique_rgb_bins"]) >= 12, quality
        assert float(quality["mean_luma"]) > 8.0, quality
        assert float(quality["luma_variance"]) >= 40.0, quality
        assert quality["gates_pass"] is True, quality


@e2e_test(
    id="T1_F12_02",
    tier=1,
    features=["F12"],
    title="Viewport camera orbit step and fast JPEG stream headers via /api/viewport/step",
    requires=("has_host",),
)
def test_f12_viewport_step_and_fast_jpeg_stream(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f12_02_") as iso, HostProcess(
        ctx.binaries.aether_host, iso, width=320, height=180
    ) as host:
        assert host.client is not None
        host.client.call("boot_playable", {"goal": "viewport orbit test"})

        step_jpg, step_hdrs = host.client.viewport_step(orbit_yaw=0.4, frames=2, quality=85)
        assert step_jpg.startswith(b"\xff\xd8\xff"), "Expected JPEG SOI+APP marker from /api/viewport/step"
        assert int(step_hdrs["x-aether-width"]) == 320, step_hdrs
        assert int(step_hdrs["x-aether-height"]) == 180, step_hdrs
        assert float(step_hdrs["x-aether-ms"]) >= 0.0, step_hdrs
        assert float(step_hdrs["x-aether-fps"]) >= 0.0, step_hdrs

        fast_jpg, fast_hdrs = host.client.frame_fast()
        assert fast_jpg.startswith(b"\xff\xd8\xff"), "Expected JPEG from /frame.fast"
        assert int(fast_hdrs["x-aether-width"]) == 320, fast_hdrs


@e2e_test(
    id="T1_F12_03",
    tier=1,
    features=["F12"],
    title="Closed-loop multi-mode diagnostic captures (beauty, albedo, heatmap, depth, wireframe)",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M3",
)
def test_f12_diagnostic_capture_modes(ctx: E2EContext) -> None:
    modes = ("beauty", "albedo", "lighting_heatmap", "depth", "wireframe")
    with ctx.new_isolated_env("t1_f12_03_") as iso, HostProcess(
        ctx.binaries.aether_host, iso, width=320, height=180
    ) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        _require_live_tool(
            tools_by_name,
            "capture_diagnostic",
            "M3 pending: capture_diagnostic not yet exposed",
        )

        host.client.call("boot_playable", {"goal": "diagnostic capture scene"})
        cam_before = host.client.introspect().get("camera")

        digests_angle_1: dict[str, str] = {}
        for mode in modes:
            out_path = iso.path("diag", f"{mode}_a1.png")
            res = host.client.call(
                "capture_diagnostic",
                {"mode": mode, "path": str(out_path)},
            )
            assert isinstance(res, dict) and res.get("ok") is True, res
            assert out_path.is_file(), (mode, res)
            raw_png = out_path.read_bytes()
            assert raw_png.startswith(b"\x89PNG\r\n\x1a\n") and len(raw_png) > 256, (mode, res)
            actual_sha = hashlib.sha256(raw_png).hexdigest()
            if "sha256" in res and res["sha256"] is not None:
                assert res["sha256"] == actual_sha, (mode, res, actual_sha)
            digests_angle_1[mode] = actual_sha

        # At least distinct render passes must differ visually from beauty
        assert len(set(digests_angle_1.values())) >= 3, digests_angle_1

        # Second camera angle
        out_a2 = iso.path("diag", "beauty_a2.png")
        res_a2 = host.client.call(
            "capture_diagnostic",
            {"mode": "beauty", "eye": [3.5, 2.5, 5.0], "target": [0.0, 0.5, 0.0], "path": str(out_a2)},
        )
        assert isinstance(res_a2, dict) and res_a2.get("ok") is True, res_a2
        assert out_a2.is_file(), res_a2
        raw_a2 = out_a2.read_bytes()
        assert raw_a2.startswith(b"\x89PNG\r\n\x1a\n") and len(raw_a2) > 256, res_a2

        if cam_before is not None:
            cam_after = host.client.introspect().get("camera")
            assert cam_after == cam_before, f"Camera state leaked across diagnostic capture: {cam_before} vs {cam_after}"


@e2e_test(
    id="T1_F12_04",
    tier=1,
    features=["F12"],
    title="Baseline playtest_critic failure-to-repair plan generation over HTTP and MCP",
    requires=("has_host",),
)
def test_f12_baseline_playtest_critic_repair_plan(ctx: E2EContext) -> None:
    failures_payload = {
        "failures": [
            {"error": "entity 99 not found"},
            {"error": "unknown mood: fog"},
        ]
    }
    with ctx.new_isolated_env("t1_f12_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call("playtest_critic", failures_payload)
            assert res.get("ok") is True, res
            assert int(res["failures"]) == 2, res
            assert int(res["matched"]) == 2, res
            assert float(res["repair_rate"]) == 1.0, res
            plans = res["plans"]
            assert len(plans) == 2, res
            assert plans[0]["matched"] is True and plans[0]["kind"] == "missing_entity", plans[0]
            assert len(plans[0]["steps"]) >= 1 and plans[0]["tip"], plans[0]
            assert plans[1]["matched"] is True and plans[1]["kind"] == "unknown_mood", plans[1]
            assert isinstance(res.get("critic_hash"), str) and len(res["critic_hash"]) > 0, res

        with McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
            mcp.initialize()
            mcp_res, is_err = mcp.call_tool("playtest_critic", failures_payload)
            assert not is_err and isinstance(mcp_res, dict), mcp_res
            assert mcp_res.get("ok") is True and int(mcp_res["matched"]) == 2, mcp_res


@e2e_test(
    id="T1_F12_05",
    tier=1,
    features=["F12"],
    title="Physics and NavMesh-wired live scene audit via playtest_critic",
    requires=("has_host",),
    milestone="M3",
)
def test_f12_physics_navmesh_wired_playtest_critic(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f12_05_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None
        tools_by_name = _tool_map(host.client.tools_json())
        critic_spec = tools_by_name.get("playtest_critic")
        if critic_spec is None:
            raise SkipPendingImpl("M3 pending: playtest_critic schema not yet wired to PhysicsWorld/NavMesh")
        props = critic_spec.get("inputSchema", {}).get("properties", {})
        if not any(k in props for k in ("check_navmesh", "check_physics", "scene", "goal", "audit_scene")):
            raise SkipPendingImpl("M3 pending: playtest_critic does not expose live PhysicsWorld/NavMesh audit args")

        host.client.call("boot_playable", {"goal": "reach target orb"})
        host.client.call("rebuild_nav", {})
        res = host.client.call(
            "playtest_critic",
            {"check_navmesh": True, "check_physics": True, "failures": []},
        )
        assert isinstance(res, dict) and res.get("ok") is True, res
        assert (
            res.get("navmesh_checked") is True
            or (
                res.get("navmesh_checked") is not False
                and (res.get("path_reachable") is True or res.get("reachable") is True)
            )
        ), res
        assert res.get("reachable") is not False and res.get("path_reachable") is not False, res
        assert (
            res.get("physics_checked") is True
            or (
                res.get("physics_checked") is not False
                and "fall_through_count" in res
                and not isinstance(res["fall_through_count"], bool)
                and int(res["fall_through_count"]) == 0
            )
        ), res
        if "fall_through_count" in res:
            assert not isinstance(res["fall_through_count"], bool) and int(res["fall_through_count"]) == 0, res
        issues = res.get("issues")
        if issues is not None:
            assert isinstance(issues, list) and len(issues) == 0, res


# =============================================================================
# F13: Transactional AI Edits & Strict MCP Schemas
# =============================================================================


@e2e_test(
    id="T1_F13_01",
    tier=1,
    features=["F13"],
    title="MCP Stdio handshake, ping, prompts, resources, and tool schema catalog",
    requires=("has_host",),
)
def test_f13_mcp_stdio_handshake_and_catalogs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f13_01_") as iso, McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
        init = mcp.initialize("2024-11-05")
        assert init.get("protocolVersion") == "2024-11-05", init
        assert init.get("serverInfo", {}).get("name") == "aether-engine", init
        caps = init.get("capabilities", {})
        assert "tools" in caps and "resources" in caps and "prompts" in caps, init

        mcp.notify("notifications/initialized")
        assert mcp.ping() == {}

        prompts = mcp.list_prompts()
        prompt_names = {p.get("name") for p in prompts}
        assert len(prompts) >= 3, prompts
        assert "build_aaa_game_slice" in prompt_names, prompt_names

        prompt_res = mcp.get_prompt("build_aaa_game_slice", {"genre": "sci_fi"})
        assert prompt_res.get("messages"), prompt_res

        resources = mcp.list_resources()
        uris = {r.get("uri") for r in resources}
        for expected_uri in (
            "aether://engine/state",
            "aether://engine/scene",
            "aether://engine/animation",
            "aether://engine/tools-guide",
        ):
            assert expected_uri in uris, uris

        tools = mcp.list_tools()
        assert len(tools) >= 62, f"Expected >= 62 MCP tools, got {len(tools)}"
        for tool in tools:
            assert isinstance(tool.get("name"), str) and tool["name"], tool
            assert isinstance(tool.get("description"), str) and tool["description"], tool
            schema = tool.get("inputSchema")
            assert isinstance(schema, dict) and schema.get("type") == "object", tool


@e2e_test(
    id="T1_F13_02",
    tier=1,
    features=["F13"],
    title="MCP resources/read returns valid JSON documents for all live engine URIs",
    requires=("has_host",),
)
def test_f13_mcp_read_live_resources(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f13_02_") as iso, McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
        mcp.initialize()

        raw_state = mcp.request("resources/read", {"uri": "aether://engine/state"})
        contents = raw_state.get("contents", [])
        assert len(contents) == 1, raw_state
        assert contents[0].get("uri") == "aether://engine/state", contents[0]
        assert contents[0].get("mimeType") == "application/json", contents[0]
        state_doc = json.loads(contents[0]["text"])
        assert state_doc.get("protocol") == "aether.agent.v1", state_doc

        scene_doc = mcp.read_resource("aether://engine/scene")
        assert isinstance(scene_doc, dict) and scene_doc.get("ok") is True, scene_doc
        assert isinstance(scene_doc.get("nodes"), list) and int(scene_doc.get("entity_count", 0)) >= 1, scene_doc

        anim_doc = mcp.read_resource("aether://engine/animation")
        assert isinstance(anim_doc, dict) and anim_doc.get("ok") is True, anim_doc

        guide_doc = mcp.read_resource("aether://engine/tools-guide")
        assert isinstance(guide_doc, dict) and len(guide_doc) >= 1, guide_doc


@e2e_test(
    id="T1_F13_03",
    tier=1,
    features=["F13"],
    title="Deterministic scene graph and runtime undo/redo round-trip preserves transforms and world_hash",
    requires=("has_host",),
)
def test_f13_deterministic_undo_redo_and_world_hash(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f13_03_") as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        # 1) Editor SceneGraph spawn -> transform -> undo -> redo
        sg0 = host.client.call("native_scene_graph", {"action": "inspect"})
        base_count = int(sg0["entity_count"])
        base_undo = int(sg0["undo_depth"])

        spawned = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "TxCrate", "pos": [1.0, 2.0, 3.0]},
        )
        crate_id = int(spawned["extra"]["spawned_id"])
        assert int(spawned["entity_count"]) == base_count + 1, spawned
        assert int(spawned["undo_depth"]) == base_undo + 1, spawned

        moved = host.client.call(
            "native_scene_graph",
            {"action": "transform", "id": crate_id, "pos": [4.0, 5.0, 6.0]},
        )
        moved_node = _node_by_id(moved["nodes"], crate_id)
        assert moved_node is not None
        _assert_vec_close(_node_pos(moved_node), [4.0, 5.0, 6.0])

        undone = host.client.call("native_scene_graph", {"action": "undo"})
        assert undone["extra"]["undone"] is True, undone
        assert int(undone["redo_depth"]) >= 1, undone
        undone_node = _node_by_id(undone["nodes"], crate_id)
        assert undone_node is not None
        _assert_vec_close(_node_pos(undone_node), [1.0, 2.0, 3.0])

        redone = host.client.call("native_scene_graph", {"action": "redo"})
        assert redone["extra"]["redone"] is True, redone
        redone_node = _node_by_id(redone["nodes"], crate_id)
        assert redone_node is not None
        _assert_vec_close(_node_pos(redone_node), [4.0, 5.0, 6.0])

        # 2) Agent ToolRuntime undo_checkpoint -> spawn -> world_hash -> undo
        h0 = host.client.call("world_hash", {})["hash"]
        cp = host.client.call("undo_checkpoint", {"label": "before_monolith"})
        assert int(cp["depth"]) >= 1, cp
        host.client.call("spawn", {"kind": "monolith", "x": 3.0, "y": 1.0, "z": -2.0, "tag": "tx_monolith"})
        h1 = host.client.call("world_hash", {})["hash"]
        assert h1 != h0, "Expected world_hash to change after spawn"
        undo_res = host.client.call("undo", {})
        assert undo_res.get("undone") is True, undo_res
        h2 = host.client.call("world_hash", {})["hash"]
        assert h2 == h0, f"Expected world_hash restored to {h0}, got {h2}"


@e2e_test(
    id="T1_F13_04",
    tier=1,
    features=["F13"],
    title="Explicit atomic transaction commit and rollback via begin_tx, commit, and rollback",
    requires=("has_host", "has_tx_tools"),
    milestone="M3",
)
def test_f13_explicit_begin_tx_commit_and_rollback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f13_04_") as iso, McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
        mcp.initialize()

        base_scene, err0 = mcp.call_tool("native_scene_graph", {"action": "inspect"})
        assert not err0 and isinstance(base_scene, dict), base_scene
        base_count = int(base_scene["entity_count"])
        base_hash, err_h0 = mcp.call_tool("world_hash", {})
        assert not err_h0 and isinstance(base_hash, dict) and base_hash.get("hash"), base_hash

        # Rollback discards staged mutations atomically
        tx_abort, err_tx1 = mcp.call_tool("begin_tx", {"label": "e2e_rollback_tx"})
        assert not err_tx1 and isinstance(tx_abort, dict) and tx_abort.get("ok") is not False, tx_abort
        tx1_id = tx_abort["tx_id"] if "tx_id" in tx_abort else tx_abort.get("id")
        assert tx1_id is not None, tx_abort
        sp_rb, err_sp_rb = mcp.call_tool(
            "native_scene_graph", {"action": "spawn", "name": "TempTxProp", "pos": [2.0, 1.0, 0.0]}
        )
        assert not err_sp_rb and isinstance(sp_rb, dict) and sp_rb.get("ok") is True, sp_rb
        rb_res, err_rb = mcp.call_tool("rollback", {"tx_id": tx1_id})
        assert not err_rb and isinstance(rb_res, dict) and rb_res.get("ok") is not False, rb_res

        after_rb, err_rb_sg = mcp.call_tool("native_scene_graph", {"action": "inspect"})
        assert not err_rb_sg and isinstance(after_rb, dict), after_rb
        assert int(after_rb["entity_count"]) == base_count, after_rb
        assert _node_by_name(after_rb["nodes"], "TempTxProp") is None, after_rb
        hash_after_rb, err_h1 = mcp.call_tool("world_hash", {})
        assert not err_h1 and hash_after_rb == base_hash, (base_hash, hash_after_rb)

        # Commit persists grouped mutations as one undoable unit
        tx_commit, err_tx2 = mcp.call_tool("begin_tx", {"label": "e2e_commit_tx"})
        assert not err_tx2 and isinstance(tx_commit, dict) and tx_commit.get("ok") is not False, tx_commit
        tx2_id = tx_commit["tx_id"] if "tx_id" in tx_commit else tx_commit.get("id")
        assert tx2_id is not None and tx2_id != tx1_id, (tx_abort, tx_commit)
        sp_commit, err_sp_cm = mcp.call_tool(
            "native_scene_graph",
            {"action": "spawn", "name": "CommittedTxProp", "pos": [1.0, 0.5, 1.0]},
        )
        assert not err_sp_cm and isinstance(sp_commit, dict) and sp_commit.get("ok") is True, sp_commit
        cid = int(sp_commit["extra"]["spawned_id"])
        tr_commit, err_tr_cm = mcp.call_tool(
            "native_scene_graph", {"action": "transform", "id": cid, "pos": [3.0, 0.5, 2.0]}
        )
        assert not err_tr_cm and isinstance(tr_commit, dict) and tr_commit.get("ok") is True, tr_commit
        cm_res, err_cm = mcp.call_tool("commit", {"tx_id": tx2_id})
        assert not err_cm and isinstance(cm_res, dict) and cm_res.get("ok") is not False, cm_res

        after_cm, err_cm_sg = mcp.call_tool("native_scene_graph", {"action": "inspect"})
        assert not err_cm_sg and isinstance(after_cm, dict), after_cm
        cnode = _node_by_name(after_cm["nodes"], "CommittedTxProp")
        assert cnode is not None, after_cm
        _assert_vec_close(_node_pos(cnode), [3.0, 0.5, 2.0])


@e2e_test(
    id="T1_F13_05",
    tier=1,
    features=["F13"],
    title="Strict JSON Schemas resource served at aether://engine/schemas",
    requires=("has_host", "has_schemas_resource"),
    milestone="M3",
)
def test_f13_strict_mcp_schemas_resource(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f13_05_") as iso, McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
        mcp.initialize()
        resources = mcp.list_resources()
        assert any(r.get("uri") == "aether://engine/schemas" for r in resources), resources

        schemas_doc = mcp.read_resource("aether://engine/schemas")
        assert isinstance(schemas_doc, dict), schemas_doc
        if "ok" in schemas_doc:
            assert schemas_doc["ok"] is True, schemas_doc
        tools_map = schemas_doc.get("tools") or schemas_doc.get("schemas") or schemas_doc.get("$defs")
        assert isinstance(tools_map, dict) and len(tools_map) >= 62, schemas_doc
        assert "native_scene_graph" in tools_map, list(tools_map.keys())[:10]
        nsg_schema = tools_map["native_scene_graph"]
        assert isinstance(nsg_schema, dict) and any(
            k in nsg_schema for k in ("properties", "type", "$schema", "$defs", "anyOf", "oneOf")
        ), nsg_schema


# =============================================================================
# F14: Multi-Turn In-Editor Agent Chat & 11-Provider BYOK Pipeline
# =============================================================================


@e2e_test(
    id="T1_F14_01",
    tier=1,
    features=["F14"],
    title="11-provider BYOK catalog, masked isolated sign-in, balance probe, and sign-out",
    requires=("has_host",),
)
def test_f14_byok_11_provider_catalog_signin_and_signout(ctx: E2EContext) -> None:
    expected_providers = {
        "openai_codex",
        "anthropic_claude",
        "google_gemini",
        "antigravity",
        "local_ollama",
        "meshy",
        "tripo",
        "rodin",
        "elevenlabs",
        "skybox",
        "forge3d_local",
    }
    probed_http_providers = {
        "openai_codex",
        "anthropic_claude",
        "google_gemini",
        "local_ollama",
        "meshy",
        "tripo",
        "elevenlabs",
    }
    with ctx.new_isolated_env("t1_f14_01_") as iso, MockByokServer() as mock_srv:
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"FORGE3D_HOME": str(forge_dir)},
        ) as host:
            assert host.client is not None

            initial = host.client.call("native_ai_accounts", {"action": "list"})
            assert initial.get("ok") is True, initial
            assert int(initial["total_providers"]) == 11, initial
            assert len(initial["coding_agents"]) == 5, initial
            assert len(initial["asset_providers"]) == 6, initial
            listed_ids = {p["id"] for p in initial["providers"]}
            assert listed_ids == expected_providers, listed_ids

            antigravity_entry = next(p for p in initial["providers"] if p["id"] == "antigravity")
            assert antigravity_entry["signed_in"] is True and antigravity_entry["verified"] is True
            assert "mcpServers" in antigravity_entry.get("mcp_snippet", {}), antigravity_entry

            # Sign in all 9 HTTP BYOK providers against MockByokServer + forge3d_local + antigravity
            secrets: dict[str, str] = {}
            for prov in HTTP_BYOK_PROVIDERS:
                raw_key = f"e2e-test-key-{prov}-9999"
                secrets[prov] = raw_key
                res = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": raw_key,
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert res.get("ok") is True, res
                res_dump = json.dumps(res)
                assert raw_key not in res_dump, f"Raw API key leaked in sign_in response for {prov}"
                pstatus = res["provider"]
                assert pstatus["id"] == prov and pstatus["signed_in"] is True, pstatus
                assert "••••" in pstatus["masked_key"], pstatus
                if prov in probed_http_providers:
                    assert pstatus["verified"] is True, pstatus

            forge_res = host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "forge3d_local", "api_key": ""},
            )
            assert forge_res.get("ok") is True and forge_res["provider"]["verified"] is True, forge_res

            # Verify full list keeps all 11 signed-in and never leaks raw secrets
            listed = host.client.call("native_ai_accounts", {"action": "list"})
            listed_dump = json.dumps(listed)
            for prov, secret in secrets.items():
                assert secret not in listed_dump, f"Raw API key leaked in list response for {prov}"
            assert int(listed["summary"]["connected_providers"]) == 11, listed["summary"]

            # Live credit balance checks against MockByokServer
            tripo_bal = host.client.call("native_ai_accounts", {"action": "check_balance", "provider": "tripo"})
            assert tripo_bal.get("ok") is True and tripo_bal.get("credit_balance") == 250, tripo_bal

            el_bal = host.client.call("native_ai_accounts", {"action": "check_balance", "provider": "elevenlabs"})
            assert el_bal.get("ok") is True and el_bal["credit_balance"]["remaining_characters"] == 9880, el_bal

            # Sign out removes vault entry cleanly
            out = host.client.call("native_ai_accounts", {"action": "sign_out", "provider": "meshy"})
            assert out.get("ok") is True and out.get("removed_from_vault") is True, out
            assert out["status"]["signed_in"] is False, out


@e2e_test(
    id="T1_F14_02",
    tier=1,
    features=["F14"],
    title="BYOK asset generation contracts across all 6 generators (Meshy, Tripo, Rodin, ElevenLabs, Skybox, Forge3D)",
    requires=("has_host",),
)
def test_f14_byok_asset_generation_all_6_generators(ctx: E2EContext) -> None:
    cloud_generators = (
        ("meshy", "text_to_3d", "Sci-fi energy crate"),
        ("tripo", "text_to_3d", "Industrial cargo crate"),
        ("rodin", "text_to_3d", "Weathered steel barrel"),
        ("elevenlabs", "sfx", "Heavy metallic door slam"),
        ("skybox", "hdri_skybox", "Clear alpine sunset"),
    )
    with ctx.new_isolated_env("t1_f14_02_") as iso, MockByokServer() as mock_srv:
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"FORGE3D_HOME": str(forge_dir)},
        ) as host:
            assert host.client is not None

            for prov, _, _ in cloud_generators:
                host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"e2e-test-key-{prov}-1234",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
            mock_srv.clear_requests()

            for prov, mode, prompt in cloud_generators:
                res = host.client.call(
                    "native_ai_generate_asset",
                    {"provider": prov, "prompt": prompt, "mode": mode, "auto_spawn": False},
                )
                assert res.get("ok") is True, (prov, res)
                assert res.get("provider") == prov, res
                if prov != "elevenlabs":
                    assert res.get("task_id"), (prov, res)
                    poll_url = str(res.get("poll_url", ""))
                    assert poll_url.startswith(mock_srv.endpoint_for(prov)), (prov, poll_url)
                    assert '"' not in poll_url, (prov, poll_url)

            # Verify exact contract headers and payloads captured by MockByokServer
            meshy_reqs = [r for r in mock_srv.requests_for("meshy") if r.method == "POST"]
            assert len(meshy_reqs) == 1
            assert meshy_reqs[0].headers.get("authorization") == "Bearer e2e-test-key-meshy-1234"
            assert meshy_reqs[0].body_json["prompt"] == "Sci-fi energy crate"

            tripo_reqs = [r for r in mock_srv.requests_for("tripo") if r.method == "POST"]
            assert len(tripo_reqs) == 1
            assert tripo_reqs[0].headers.get("authorization") == "Bearer e2e-test-key-tripo-1234"
            assert tripo_reqs[0].body_json["type"] == "text_to_model"

            rodin_reqs = [r for r in mock_srv.requests_for("rodin") if r.method == "POST"]
            assert len(rodin_reqs) == 1
            assert rodin_reqs[0].headers.get("authorization") == "Bearer e2e-test-key-rodin-1234"
            assert rodin_reqs[0].body_json["prompt"] == "Weathered steel barrel"

            el_reqs = [r for r in mock_srv.requests_for("elevenlabs") if r.method == "POST"]
            assert len(el_reqs) == 1
            assert el_reqs[0].headers.get("xi-api-key") == "e2e-test-key-elevenlabs-1234"
            assert el_reqs[0].body_json["text"] == "Heavy metallic door slam"

            sky_reqs = [r for r in mock_srv.requests_for("skybox") if r.method == "POST"]
            assert len(sky_reqs) == 1
            assert sky_reqs[0].headers.get("x-api-key") == "e2e-test-key-skybox-1234"
            assert sky_reqs[0].body_json["prompt"] == "Clear alpine sunset"

            # Zero-credit local Forge3D path with auto_spawn=True
            forge_res = host.client.call(
                "native_ai_generate_asset",
                {
                    "provider": "forge3d_local",
                    "prompt": "wooden cabin shelter",
                    "mode": "text_to_3d",
                    "auto_spawn": True,
                },
            )
            assert forge_res.get("ok") is True, forge_res
            assert forge_res.get("status") == "ready_local", forge_res
            assert int(forge_res.get("estimated_credits", -1)) == 0, forge_res
            assert forge_res.get("forge3d_detected") is True, forge_res
            assert forge_res["suggested_tool_call"]["tool"] == "native_generate_pbr_building", forge_res
            assert forge_res["spawned"]["ok"] is True, forge_res


@e2e_test(
    id="T1_F14_03",
    tier=1,
    features=["F14"],
    title="BYOK live LLM and deterministic agent turn planning & execution via native_ai_agent_chat",
    requires=("has_host",),
)
def test_f14_byok_llm_agent_chat_and_execution(ctx: E2EContext) -> None:
    live_llms = ("openai_codex", "anthropic_claude", "google_gemini", "local_ollama")
    with ctx.new_isolated_env("t1_f14_03_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            for prov in live_llms:
                host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"e2e-test-key-{prov}-5678",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
            mock_srv.clear_requests()

            for prov in live_llms:
                chat_res = host.client.call(
                    "native_ai_agent_chat",
                    {
                        "provider": prov,
                        "prompt": "Inspect the active world state",
                        "auto_execute": True,
                    },
                )
                assert chat_res.get("ok") is True, (prov, chat_res)
                assert chat_res.get("mode") == "live_llm", (prov, chat_res)
                assert chat_res.get("fallback") is False, (prov, chat_res)
                assert "Mock " in str(chat_res.get("reply", "")), (prov, chat_res)
                assert len(chat_res.get("tool_calls", [])) >= 1, (prov, chat_res)
                executed = chat_res.get("executed_tools", [])
                assert len(executed) >= 1 and all(item.get("ok") is True for item in executed), (prov, executed)

            # Verify exact request payloads sent to each LLM API dialect
            oa_posts = [r for r in mock_srv.requests_for("openai_codex") if r.method == "POST"]
            assert len(oa_posts) == 1 and oa_posts[0].path.endswith("/chat/completions")
            assert oa_posts[0].headers.get("authorization") == "Bearer e2e-test-key-openai_codex-5678"
            assert len(oa_posts[0].body_json["messages"]) == 2

            cl_posts = [r for r in mock_srv.requests_for("anthropic_claude") if r.method == "POST"]
            assert len(cl_posts) == 1 and cl_posts[0].path.endswith("/messages")
            assert cl_posts[0].headers.get("x-api-key") == "e2e-test-key-anthropic_claude-5678"
            assert cl_posts[0].headers.get("anthropic-version") == "2023-06-01"
            assert "system" in cl_posts[0].body_json

            gm_posts = [r for r in mock_srv.requests_for("google_gemini") if r.method == "POST"]
            assert len(gm_posts) == 1 and ":generateContent" in gm_posts[0].path
            assert gm_posts[0].headers.get("x-goog-api-key") == "e2e-test-key-google_gemini-5678"
            assert "contents" in gm_posts[0].body_json

            ol_posts = [r for r in mock_srv.requests_for("local_ollama") if r.method == "POST"]
            assert len(ol_posts) == 1 and ol_posts[0].path.endswith("/chat/completions")

            # Built-in deterministic planners (antigravity + builtin_planner)
            for det_prov in ("antigravity", "builtin_planner"):
                det_res = host.client.call(
                    "native_ai_agent_chat",
                    {
                        "provider": det_prov,
                        "prompt": "add dramatic warm point lights",
                        "auto_execute": True,
                    },
                )
                assert det_res.get("ok") is True, (det_prov, det_res)
                assert det_res.get("mode") == "deterministic_planner", (det_prov, det_res)
                executed = det_res.get("executed_tools", [])
                assert len(executed) >= 1 and all(item.get("ok") is True for item in executed), (det_prov, executed)


@e2e_test(
    id="T1_F14_04",
    tier=1,
    features=["F14"],
    title="DPAPI encrypted credential vault and async asset poll/download/GPU-import",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_dpapi_vault_and_async_asset_poll_gpu_import(ctx: E2EContext) -> None:
    secret_key = "e2e-test-key-meshy-dpapi-sentinel-8844"
    with ctx.new_isolated_env("t1_f14_04_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools_by_name = _tool_map(host.client.tools_json())

            sign_in_res = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "meshy",
                    "api_key": secret_key,
                    "endpoint": mock_srv.endpoint_for("meshy"),
                },
            )
            assert isinstance(sign_in_res, dict) and sign_in_res.get("ok") is True, sign_in_res
            listed = host.client.call("native_ai_accounts", {"action": "list"})
            assert isinstance(listed, dict) and listed.get("ok") is True, listed
            vault_path = Path(listed["vault_path"])
            assert vault_path.is_file(), f"Vault file missing at {vault_path}"
            vault_text = vault_path.read_text(encoding="utf-8", errors="replace")

            gen_props = tools_by_name.get("native_ai_generate_asset", {}).get("inputSchema", {}).get("properties", {})
            has_poll_or_import = (
                "native_ai_poll_asset" in tools_by_name
                or "wait_and_import" in gen_props
                or "download_and_import" in gen_props
            )
            if not has_poll_or_import:
                raise SkipPendingImpl(
                    "M3 pending: DPAPI vault encryption and async poll/download/GPU-import not yet implemented"
                )

            assert secret_key not in vault_text, "API key must not be stored in plaintext in vault"

            gen_args: dict[str, Any] = {
                "provider": "meshy",
                "prompt": "Sci-fi crate",
                "mode": "text_to_3d",
                "auto_spawn": True,
            }
            if "wait_and_import" in gen_props:
                gen_args["wait_and_import"] = True
            if "download_and_import" in gen_props:
                gen_args["download_and_import"] = True

            mock_srv.clear_requests()
            gen_res = host.client.call("native_ai_generate_asset", gen_args)
            if "native_ai_poll_asset" in tools_by_name and gen_res.get("status") != "SUCCEEDED":
                gen_res = host.client.call(
                    "native_ai_poll_asset",
                    {"provider": "meshy", "task_id": gen_res["task_id"], "import_gpu": True},
                )
            assert isinstance(gen_res, dict) and gen_res.get("ok") is True, gen_res
            assert gen_res.get("imported") or gen_res.get("downloaded_path"), gen_res
            if gen_res.get("downloaded_path"):
                assert Path(str(gen_res["downloaded_path"])).is_file(), gen_res
            meshy_reqs = mock_srv.requests_for("meshy")
            assert any(r.method == "POST" for r in meshy_reqs), meshy_reqs
            assert any(r.method == "GET" and "/text-to-3d/" in r.path for r in meshy_reqs), meshy_reqs


@e2e_test(
    id="T1_F14_05",
    tier=1,
    features=["F14"],
    title="Multi-turn stateful in-editor chat session preserves conversation context across turns",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_multi_turn_stateful_agent_chat_session(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f14_05_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools_by_name = _tool_map(host.client.tools_json())
            chat_props = tools_by_name.get("native_ai_agent_chat", {}).get("inputSchema", {}).get("properties", {})
            if not any(k in chat_props for k in ("session_id", "conversation_id", "history", "messages")):
                raise SkipPendingImpl(
                    "M3/M4 pending: multi-turn stateful session_id/history not yet supported in native_ai_agent_chat"
                )

            sign_in_res = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "openai_codex",
                    "api_key": "e2e-test-key-openai-multiturn-001",
                    "endpoint": mock_srv.endpoint_for("openai_codex"),
                },
            )
            assert isinstance(sign_in_res, dict) and sign_in_res.get("ok") is True, sign_in_res
            mock_srv.clear_requests()

            session_key = "session_id" if "session_id" in chat_props else "conversation_id"
            t1 = host.client.call(
                "native_ai_agent_chat",
                {
                    "provider": "openai_codex",
                    session_key: "e2e-chat-session-1",
                    "prompt": "Spawn a stone tower at the origin",
                    "auto_execute": True,
                },
            )
            assert isinstance(t1, dict) and t1.get("ok") is True, t1
            assert t1.get("mode") == "live_llm" and t1.get("fallback") is False, t1

            t2 = host.client.call(
                "native_ai_agent_chat",
                {
                    "provider": "openai_codex",
                    session_key: "e2e-chat-session-1",
                    "prompt": "Now inspect the tower we just spawned",
                    "auto_execute": True,
                },
            )
            assert isinstance(t2, dict) and t2.get("ok") is True, t2
            assert t2.get("mode") == "live_llm" and t2.get("fallback") is False, t2

            posts = [r for r in mock_srv.requests_for("openai_codex") if r.method == "POST"]
            assert len(posts) == 2, posts
            assert len(posts[1].body_json["messages"]) > len(posts[0].body_json["messages"]), (
                "Turn 2 LLM request must carry Turn 1 conversation history"
            )
            assert any("stone tower" in json.dumps(m).lower() for m in posts[1].body_json["messages"]), (
                "Turn 2 LLM messages must include Turn 1 prompt context"
            )
