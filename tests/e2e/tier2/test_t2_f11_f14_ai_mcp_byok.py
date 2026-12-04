"""Tier 2 boundary, edge, and negative E2E tests for Features F11-F14.

Covers:
- F11: Semantic Spatial Placement API (T2-F11-01 .. T2-F11-05)
- F12: Closed-Loop Visual & Playtest Critics (T2-F12-01 .. T2-F12-05)
- F13: Transactional AI Edits & Strict MCP Schemas (T2-F13-01 .. T2-F13-05)
- F14: Multi-Turn In-Editor Agent Chat & 1-Click BYOK Pipeline (T2-F14-01 .. T2-F14-07)
"""

from __future__ import annotations

import json
import math
import socket
import urllib.error
import urllib.request
from typing import Any

from lib.clients import (
    AgentStdioClient,
    HostHttpClient,
    HostProcess,
    HostRpcError,
    McpRpcError,
    McpStdioClient,
)
from lib.mock_servers import MockByokServer
from lib.registry import E2EContext, e2e_test

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _raw_http_post(
    url: str,
    raw_body: bytes,
    *,
    content_type: str = "application/json",
    method: str = "POST",
    timeout: float = 10.0,
) -> tuple[int, dict[str, str], bytes]:
    req = urllib.request.Request(
        url,
        data=raw_body if method != "GET" else None,
        headers={"Content-Type": content_type, "Accept": "*/*"},
        method=method,
    )
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            return int(resp.status), {k.lower(): v for k, v in resp.headers.items()}, resp.read()
    except urllib.error.HTTPError as exc:
        hdrs = {k.lower(): v for k, v in exc.headers.items()} if exc.headers else {}
        return int(exc.code), hdrs, exc.read() if exc.fp is not None else b""


def _call_expect_error_or_flag(
    client: HostHttpClient,
    tool: str,
    args: dict[str, Any],
    *,
    false_flag_keys: tuple[str, ...] = ("ok",),
) -> tuple[bool, dict[str, Any] | str]:
    """Invoke ``tool`` and assert either ``HostRpcError`` or structured failure dict."""
    try:
        res = client.call(tool, args)
    except HostRpcError as exc:
        msg_lower = exc.message.lower()
        assert msg_lower.strip() != "", "Empty HostRpcError message"
        assert "not implemented" not in msg_lower and "unknown tool" not in msg_lower, exc.message
        return True, exc.message
    if isinstance(res, dict):
        for key in false_flag_keys:
            if key in res and res[key] is False:
                return False, res
        if res.get("error") or res.get("issues"):
            return False, res
    raise AssertionError(
        f"Expected error or failure flag from {tool}({args!r}), got: {res!r}"
    )


def _assert_real_rpc_error(exc: HostRpcError, expected_tokens: tuple[str, ...]) -> None:
    msg = exc.message.lower()
    assert msg.strip() != "", "Empty HostRpcError message"
    assert "not implemented" not in msg and "unknown tool" not in msg, exc.message
    assert any(tok in msg for tok in expected_tokens), (
        f"Expected one of {expected_tokens!r} in error message: {exc.message!r}"
    )


def _extract_spawned_id(spawn_res: Any) -> int | None:
    if not isinstance(spawn_res, dict):
        return None
    extra = spawn_res.get("extra")
    if isinstance(extra, dict):
        sid = extra.get("spawned_id")
        if isinstance(sid, int) and not isinstance(sid, bool):
            return sid
    for key in ("id", "spawned_id"):
        val = spawn_res.get(key)
        if isinstance(val, int) and not isinstance(val, bool):
            return val
    return None


def _scene_entity_count(scene_doc: Any) -> int:
    if not isinstance(scene_doc, dict):
        return 0
    count = scene_doc.get("entity_count")
    if isinstance(count, int) and not isinstance(count, bool):
        return count
    nodes = scene_doc.get("nodes")
    if isinstance(nodes, list):
        return len(nodes)
    entities = scene_doc.get("entities")
    if isinstance(entities, list):
        return len(entities)
    return 0


def _find_entity(scene_doc: dict[str, Any], name_or_id: str | int) -> dict[str, Any] | None:
    entities = (
        scene_doc.get("nodes")
        if isinstance(scene_doc.get("nodes"), list)
        else scene_doc.get("entities", [])
    )
    if not isinstance(entities, list):
        return None
    for ent in entities:
        if not isinstance(ent, dict):
            continue
        if isinstance(name_or_id, int) and ent.get("id") == name_or_id:
            return ent
        if isinstance(name_or_id, str) and ent.get("name") == name_or_id:
            return ent
    return None


def _all_numbers_finite(value: Any) -> bool:
    if isinstance(value, bool):
        return True
    if isinstance(value, (int, float)):
        return math.isfinite(float(value))
    if isinstance(value, list):
        return all(_all_numbers_finite(v) for v in value)
    if isinstance(value, dict):
        return all(_all_numbers_finite(v) for v in value.values())
    return True


def _clear_non_root_entities(client: HostHttpClient) -> None:
    scene = client.call("native_scene_graph", {"action": "inspect"})
    entities = (
        scene.get("nodes")
        if isinstance(scene, dict) and isinstance(scene.get("nodes"), list)
        else (scene.get("entities", []) if isinstance(scene, dict) else [])
    )
    for ent in reversed(entities):
        if isinstance(ent, dict) and isinstance(ent.get("id"), int) and ent["id"] > 1:
            try:
                client.call("native_scene_graph", {"action": "delete", "id": ent["id"]})
            except HostRpcError as exc:
                msg = exc.message.lower()
                if "not implemented" in msg or "unknown tool" in msg:
                    raise
                continue


# ---------------------------------------------------------------------------
# Feature F11 — Semantic Spatial Placement API (T2-F11-01 .. T2-F11-05)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F11-01",
    tier=2,
    features=["F11"],
    title="place_on_ground rejects missing actor ID and handles scene with zero ground geometry",
    requires=("has_host", "has_semantic_placement"),
    milestone="M3",
)
def test_f11_place_on_ground_missing_actor_and_no_ground(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        # 1. Nonexistent actor ID / name must return a structured error.
        raised, info = _call_expect_error_or_flag(
            host.client,
            "place_on_ground",
            {"actor": "nonexistent_actor_999999", "entity_id": 999999},
            false_flag_keys=("ok", "placed"),
        )
        if raised:
            msg = str(info).lower()
            assert any(tok in msg for tok in ("not found", "missing", "unknown", "actor", "entity")), info

        # 2. Scene with no ground geometry: clear non-root entities, spawn floating actor, call place_on_ground.
        _clear_non_root_entities(host.client)
        spawned = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "FloatingActorF11", "pos": [0.0, 6.0, 0.0]},
        )
        ent_id = _extract_spawned_id(spawned)
        assert ent_id is not None, spawned
        try:
            res = host.client.call(
                "place_on_ground",
                {"actor": "FloatingActorF11", "entity_id": ent_id},
            )
            assert isinstance(res, dict), res
            assert (
                res.get("ok") is False
                or res.get("placed") is False
                or res.get("hit") is False
                or "error" in res
            ), res
        except HostRpcError as exc:
            _assert_real_rpc_error(exc, ("ground", "hit", "surface", "not found", "no "))

        scene_after = host.client.call("native_scene_graph", {"action": "inspect"})
        assert _all_numbers_finite(scene_after)
        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F11-02",
    tier=2,
    features=["F11"],
    title="snap_against_wall returns miss/error and preserves actor position when no wall is in radius",
    requires=("has_host", "has_semantic_placement"),
    milestone="M3",
)
def test_f11_snap_against_wall_no_wall_in_radius(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        _clear_non_root_entities(host.client)
        spawned = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "IsolatedPropF11", "pos": [1.5, 0.5, -2.5]},
        )
        ent_id = _extract_spawned_id(spawned)
        assert ent_id is not None, spawned
        before_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        before_ent = _find_entity(before_scene, ent_id)
        assert before_ent is not None, before_scene

        # Tight search radius with no walls in the cleared scene -> must fail cleanly without moving actor.
        try:
            res = host.client.call(
                "snap_against_wall",
                {
                    "actor": "IsolatedPropF11",
                    "entity_id": ent_id,
                    "max_distance": 0.25,
                    "search_radius": 0.25,
                },
            )
            assert isinstance(res, dict), res
            assert (
                res.get("snapped") is False
                or res.get("ok") is False
                or "error" in res
            ), f"Expected snapped=false/error when no wall exists, got {res!r}"
        except HostRpcError as exc:
            _assert_real_rpc_error(
                exc,
                ("wall", "no ", "not found", "miss", "radius", "distance", "hit"),
            )

        after_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        after_ent = _find_entity(after_scene, ent_id)
        assert after_ent is not None
        assert after_ent.get("pos") == before_ent.get("pos"), (before_ent, after_ent)
        assert _all_numbers_finite(after_ent)

        # Missing actor must also fail cleanly.
        _call_expect_error_or_flag(
            host.client,
            "snap_against_wall",
            {"actor": "missing_wall_actor_999", "entity_id": 999999, "max_distance": 5.0},
            false_flag_keys=("ok", "snapped"),
        )


@e2e_test(
    id="T2-F11-03",
    tier=2,
    features=["F11"],
    title="fill_room_layout rejects zero-area/negative bounds and impossible item counts",
    requires=("has_host", "has_semantic_placement"),
    milestone="M3",
)
def test_f11_fill_room_layout_invalid_bounds_and_counts(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        _clear_non_root_entities(host.client)
        before_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        before_count = _scene_entity_count(before_scene)

        invalid_payloads = [
            {
                "bounds_min": [0.0, 0.0, 0.0],
                "bounds_max": [0.0, 0.0, 0.0],
                "width": 0.0,
                "depth": 0.0,
                "count": 4,
            },
            {
                "bounds_min": [5.0, 0.0, 5.0],
                "bounds_max": [1.0, 0.0, 1.0],
                "width": -4.0,
                "depth": -4.0,
                "count": 4,
            },
            {
                "bounds_min": [0.0, 0.0, 0.0],
                "bounds_max": [0.05, 1.0, 0.05],
                "width": 0.05,
                "depth": 0.05,
                "count": 5000,
            },
        ]
        for payload in invalid_payloads:
            try:
                res = host.client.call("fill_room_layout", payload)
                assert isinstance(res, dict), res
                placed = res.get("placed_count", len(res.get("spawned", [])))
                assert (
                    res.get("ok") is False
                    or placed == 0
                    or "error" in res
                    or bool(res.get("warnings"))
                ), f"Expected validation error or 0 invalid entities for {payload!r}, got {res!r}"
            except HostRpcError as exc:
                _assert_real_rpc_error(
                    exc,
                    (
                        "bound",
                        "area",
                        "size",
                        "width",
                        "depth",
                        "count",
                        "invalid",
                        "empty",
                        "zero",
                        "negative",
                        "fit",
                        "space",
                    ),
                )

        after_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        after_count = _scene_entity_count(after_scene)
        assert after_count <= before_count + 1, f"Unexpected entity explosion: {before_count} -> {after_count}"
        assert _all_numbers_finite(after_scene)
        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F11-04",
    tier=2,
    features=["F11"],
    title="keep_walkable_clearance negative/excessive radius and frame_camera_on_actor missing actor",
    requires=("has_host", "has_semantic_placement"),
    milestone="M3",
)
def test_f11_clearance_bounds_and_frame_camera_missing_actor(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        host.client.call("native_scene_graph", {"action": "spawn", "name": "CrateA", "pos": [0.0, 0.5, 0.0]})
        host.client.call("native_scene_graph", {"action": "spawn", "name": "CrateB", "pos": [0.4, 0.5, 0.0]})

        # Negative clearance must either raise real HostRpcError or clamp safely >= 0.0 without NaN.
        try:
            neg_res = host.client.call(
                "keep_walkable_clearance",
                {
                    "clearance": -2.5,
                    "min_clearance": -2.5,
                    "min_width": -2.5,
                    "radius": -2.5,
                    "start": [0.0, 0.0, -2.0],
                    "end": [0.0, 0.0, 2.0],
                },
            )
            assert isinstance(neg_res, dict) and _all_numbers_finite(neg_res), neg_res
        except HostRpcError as exc:
            _assert_real_rpc_error(
                exc,
                ("clearance", "radius", "width", "negative", "invalid", "positive", "range"),
            )

        # Excessive clearance must remain finite and not crash host.
        try:
            huge_res = host.client.call(
                "keep_walkable_clearance",
                {
                    "clearance": 1e6,
                    "min_clearance": 1e6,
                    "min_width": 1e6,
                    "radius": 1e6,
                    "start": [0.0, 0.0, -2.0],
                    "end": [0.0, 0.0, 2.0],
                },
            )
            assert isinstance(huge_res, dict) and _all_numbers_finite(huge_res), huge_res
        except HostRpcError as exc:
            _assert_real_rpc_error(
                exc,
                ("clearance", "radius", "width", "excess", "large", "range", "invalid", "bound"),
            )

        # frame_camera_on_actor on missing actor must return a structured error.
        raised, info = _call_expect_error_or_flag(
            host.client,
            "frame_camera_on_actor",
            {"actor": "missing_camera_target_999", "entity_id": 999999},
            false_flag_keys=("ok", "framed"),
        )
        if raised:
            assert any(tok in str(info).lower() for tok in ("not found", "missing", "unknown", "actor", "entity")), info

        assert _all_numbers_finite(host.client.call("native_scene_graph", {"action": "inspect"}))
        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F11-05",
    tier=2,
    features=["F11"],
    title="audit_overlaps empty scene vs exact-touching zero-penetration vs deep-overlap boundary",
    requires=("has_host", "has_semantic_placement"),
    milestone="M3",
)
def test_f11_audit_overlaps_touching_vs_penetrating(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        _clear_non_root_entities(host.client)
        empty_res = host.client.call("audit_overlaps", {})
        assert isinstance(empty_res, dict), empty_res
        empty_count = empty_res.get("overlap_count", len(empty_res.get("overlaps", [])))
        assert empty_count == 0, f"Empty scene reported false overlaps: {empty_res!r}"

        # Spawn two 1x1x1 unit cubes touching cleanly at x=0.0 (centers at -0.5 and +0.5).
        a = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "TouchCubeA", "pos": [-0.5, 0.5, 0.0], "scale": [1.0, 1.0, 1.0]},
        )
        b = host.client.call(
            "native_scene_graph",
            {"action": "spawn", "name": "TouchCubeB", "pos": [0.5, 0.5, 0.0], "scale": [1.0, 1.0, 1.0]},
        )
        a_id = _extract_spawned_id(a)
        b_id = _extract_spawned_id(b)
        touch_res = host.client.call("audit_overlaps", {})
        assert isinstance(touch_res, dict), touch_res
        touch_count = touch_res.get("overlap_count", len(touch_res.get("overlaps", [])))
        assert touch_count == 0, f"Exact touching cubes should have 0 penetration overlaps: {touch_res!r}"

        # Move TouchCubeB to [0.0, 0.5, 0.0] -> deep penetration overlap with TouchCubeA.
        assert a_id is not None and b_id is not None, (a, b)
        host.client.call(
            "native_scene_graph",
            {"action": "transform", "id": b_id, "pos": [0.0, 0.5, 0.0]},
        )
        deep_res = host.client.call("audit_overlaps", {})
        assert isinstance(deep_res, dict), deep_res
        deep_overlaps = deep_res.get("overlaps", [])
        deep_count = deep_res.get("overlap_count", len(deep_overlaps))
        assert deep_count >= 1, f"Expected >= 1 overlap after moving cube inside another: {deep_res!r}"


# ---------------------------------------------------------------------------
# Feature F12 — Closed-Loop Visual & Playtest Critics (T2-F12-01 .. T2-F12-05)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F12-01",
    tier=2,
    features=["F12"],
    title="capture_diagnostic rejects invalid mode string and lists valid diagnostic modes",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M3",
)
def test_f12_capture_diagnostic_invalid_mode(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        raised, info = _call_expect_error_or_flag(
            host.client,
            "capture_diagnostic",
            {"mode": "infrared_xray"},
        )
        msg = str(info).lower()
        assert raised or ("error" in msg or "mode" in msg), info
        assert any(
            m in msg for m in ("beauty", "albedo", "lighting_heatmap", "depth", "wireframe", "mode", "invalid", "unknown")
        ), info
        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F12-02",
    tier=2,
    features=["F12"],
    title="capture_diagnostic handles zero/invalid resolution and missing camera without GPU crash",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M3",
)
def test_f12_capture_diagnostic_zero_res_and_missing_camera(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        # Zero resolution: either clamped >= 1x1 cleanly or real RPC error, never GPU panic.
        try:
            zero_res = host.client.call(
                "capture_diagnostic",
                {"mode": "beauty", "width": 0, "height": 0},
            )
            assert isinstance(zero_res, dict) and _all_numbers_finite(zero_res), zero_res
            if "width" in zero_res:
                assert int(zero_res["width"]) >= 1, zero_res
            if "height" in zero_res:
                assert int(zero_res["height"]) >= 1, zero_res
        except HostRpcError as exc:
            _assert_real_rpc_error(
                exc,
                ("width", "height", "resolution", "dimension", "size", "positive", "invalid", "zero"),
            )

        # Missing named camera: structured error or clean default camera fallback, no panic.
        try:
            cam_res = host.client.call(
                "capture_diagnostic",
                {"mode": "depth", "camera": "nonexistent_camera_f12_999"},
            )
            assert isinstance(cam_res, dict) and _all_numbers_finite(cam_res), cam_res
        except HostRpcError as exc:
            _assert_real_rpc_error(exc, ("camera", "not found", "missing", "invalid"))

        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F12-03",
    tier=2,
    features=["F12"],
    title="capture_diagnostic multi-angle capture on empty scene returns finite results without panic",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M3",
)
def test_f12_capture_diagnostic_empty_scene_multi_angle(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        _clear_non_root_entities(host.client)
        for mode in ("beauty", "albedo", "lighting_heatmap", "depth", "wireframe"):
            res = host.client.call(
                "capture_diagnostic",
                {
                    "mode": mode,
                    "angles": [
                        {"pos": [0.0, 2.0, 5.0], "target": [0.0, 0.0, 0.0]},
                        {"pos": [5.0, 2.0, 0.0], "target": [0.0, 0.0, 0.0]},
                    ],
                },
            )
            assert isinstance(res, dict), f"{mode}: {res!r}"
            assert res.get("ok") is not False and "error" not in res, f"{mode}: {res!r}"
            assert _all_numbers_finite(res), f"{mode} produced non-finite metrics: {res!r}"

        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F12-04",
    tier=2,
    features=["F12"],
    title="playtest_critic reports structured unreachable issue when goal is outside sealed room",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_f12_playtest_critic_sealed_unreachable_goal(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        _clear_non_root_entities(host.client)
        # Build a sealed box enclosure around origin so goal at [20, 0.5, 0] is blocked on all 4 sides.
        host.client.call("native_scene_graph", {"action": "spawn", "name": "Floor", "pos": [0.0, -0.5, 0.0], "scale": [6.0, 1.0, 6.0]})
        host.client.call("native_scene_graph", {"action": "spawn", "name": "WallN", "pos": [0.0, 1.5, -3.0], "scale": [6.0, 4.0, 0.5]})
        host.client.call("native_scene_graph", {"action": "spawn", "name": "WallS", "pos": [0.0, 1.5, 3.0], "scale": [6.0, 4.0, 0.5]})
        host.client.call("native_scene_graph", {"action": "spawn", "name": "WallE", "pos": [3.0, 1.5, 0.0], "scale": [0.5, 4.0, 6.0]})
        host.client.call("native_scene_graph", {"action": "spawn", "name": "WallW", "pos": [-3.0, 1.5, 0.0], "scale": [0.5, 4.0, 6.0]})

        res = host.client.call(
            "playtest_critic",
            {"spawn": [0.0, 0.5, 0.0], "goal": [20.0, 0.5, 0.0]},
        )
        assert isinstance(res, dict), res
        issues = res.get("issues", [])
        assert (
            res.get("reachable") is False
            or res.get("passed") is False
            or res.get("ok") is False
            or (isinstance(issues, list) and len(issues) >= 1)
        ), f"Expected unreachability/blocked issue for sealed room, got: {res!r}"
        assert _all_numbers_finite(res)
        assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F12-05",
    tier=2,
    features=["F12"],
    title="playtest_critic handles missing spawn/empty NavMesh geometry cleanly",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_f12_playtest_critic_empty_navmesh_and_missing_spawn(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        _clear_non_root_entities(host.client)
        try:
            res = host.client.call("playtest_critic", {})
            assert isinstance(res, dict), res
            issues = res.get("issues", [])
            assert (
                res.get("reachable") is False
                or res.get("passed") is False
                or res.get("ok") is False
                or "error" in res
                or (isinstance(issues, list) and len(issues) >= 1)
            ), f"Expected structured diagnostic on empty NavMesh/missing spawn, got: {res!r}"
            assert _all_numbers_finite(res)
        except HostRpcError as exc:
            msg = exc.message.lower()
            assert exc.message.strip() != "", exc.message
            assert "not implemented" not in msg and "unknown tool" not in msg, exc.message

        assert isinstance(host.client.health(), dict)


# ---------------------------------------------------------------------------
# Feature F13 — Transactional AI Edits & Strict MCP Schemas (T2-F13-01 .. 05)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F13-01",
    tier=2,
    features=["F13"],
    title="MCP JSON-RPC protocol errors (-32700 parse, -32601 method, -32602 URI) and silent notification",
    requires=("has_host",),
    milestone="M3",
)
def test_f13_mcp_protocol_errors_and_silent_notification(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
        init = mcp.initialize()
        assert init.get("protocolVersion") == "2024-11-05", init

        # Notification must NOT emit a stdout response; immediate ping proves stream alignment.
        mcp.notify("notifications/initialized")
        assert mcp.ping() == {}

        # 1) Parse error (-32700) on malformed JSON line.
        assert mcp.proc is not None and mcp.proc.stdin is not None
        mcp.proc.stdin.write(b"{not valid json\n")
        mcp.proc.stdin.flush()
        parse_err = mcp._recv_json()
        assert parse_err.get("jsonrpc") == "2.0", parse_err
        assert parse_err.get("id") is None, parse_err
        assert isinstance(parse_err.get("error"), dict), parse_err
        assert parse_err["error"].get("code") == -32700, parse_err
        assert "parse error" in str(parse_err["error"].get("message", "")).lower(), parse_err

        # 2) Unknown method (-32601).
        try:
            mcp.request("nonexistent/method", {})
            raise AssertionError("Expected McpRpcError -32601 for unknown method")
        except McpRpcError as exc:
            assert exc.code == -32601, exc
            assert "method not found" in exc.message.lower(), exc.message

        # 3) Unknown resource URI (-32602).
        try:
            mcp.read_resource("aether://engine/does_not_exist")
            raise AssertionError("Expected McpRpcError -32602 for unknown resource URI")
        except McpRpcError as exc:
            assert exc.code == -32602, exc
            assert "unknown resource uri" in exc.message.lower(), exc.message

        # Stream remains healthy after all protocol errors.
        assert mcp.ping() == {}


@e2e_test(
    id="T2-F13-02",
    tier=2,
    features=["F13"],
    title="MCP tools/call returns isError:true (not JSON-RPC error) and Agent-Stdio handles malformed JSON",
    requires=("has_host",),
    milestone="M3",
)
def test_f13_mcp_tool_is_error_and_stdio_malformed_json(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
            mcp.initialize()

            # Unknown tool must return (text, is_error=True) rather than raising McpRpcError.
            text_unknown, is_err_unknown = mcp.call_tool("nonexistent_tool_xyz_f13", {})
            assert is_err_unknown is True, (text_unknown, is_err_unknown)
            err_lower = str(text_unknown).lower()
            assert ("unknown tool" in err_lower) or ("not implemented" in err_lower), text_unknown

            # Failing tool argument (delete root entity 1) also surfaces as isError=True.
            text_root, is_err_root = mcp.call_tool("native_scene_graph", {"action": "delete", "id": 1})
            assert is_err_root is True, (text_root, is_err_root)
            assert "cannot delete root" in str(text_root).lower(), text_root

            # Subsequent valid tool call must still succeed.
            inspect_res, inspect_err = mcp.call_tool("native_scene_graph", {"action": "inspect"})
            assert inspect_err is False and isinstance(inspect_res, dict), (inspect_res, inspect_err)

        with AgentStdioClient(ctx.binaries.aether_host, iso) as agent:
            assert agent.proc is not None and agent.proc.stdin is not None
            agent.proc.stdin.write(b"{broken_json_line\n")
            agent.proc.stdin.flush()
            bad_resp = agent._recv_json()
            assert bad_resp.get("id") is None, bad_resp
            assert bad_resp.get("ok") is False, bad_resp
            assert "invalid json" in str(bad_resp.get("error", "")).lower(), bad_resp

            try:
                agent.call("nonexistent_tool_xyz_f13", {})
                raise AssertionError("Expected HostRpcError for unknown tool in agent-stdio")
            except HostRpcError as exc:
                msg_lower = exc.message.lower()
                assert ("unknown tool" in msg_lower) or ("not implemented" in msg_lower), exc.message

            ok_resp = agent.call("native_scene_graph", {"action": "inspect"})
            assert isinstance(ok_resp, dict), ok_resp


@e2e_test(
    id="T2-F13-03",
    tier=2,
    features=["F13"],
    title="HTTP /aether/call malformed JSON, unknown tool, 404 route, and >16 MiB body cap",
    requires=("has_host",),
    milestone="M3",
)
def test_f13_http_negative_and_16mib_body_cap(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        # 1) Malformed JSON on POST /aether/call -> 400 {ok: false, error: ...}
        st, _, raw = _raw_http_post(f"{host.base_url}/aether/call", b"{malformed_json")
        assert st == 400, (st, raw)
        parsed = json.loads(raw.decode("utf-8"))
        assert parsed.get("ok") is False and parsed.get("error"), parsed

        # 2) Unknown tool on POST /aether/call -> HostRpcError
        try:
            host.client.call("nonexistent_http_tool_f13", {})
            raise AssertionError("Expected HostRpcError for unknown tool")
        except HostRpcError as exc:
            msg_lower = exc.message.lower()
            assert ("unknown tool" in msg_lower) or ("not implemented" in msg_lower), exc.message

        # 3) Unknown HTTP route -> 404
        st404, _, raw404 = _raw_http_post(
            f"{host.base_url}/nonexistent/route/f13",
            b"",
            method="GET",
        )
        assert st404 == 404, (st404, raw404)
        parsed404 = json.loads(raw404.decode("utf-8"))
        assert parsed404.get("ok") is False and "not found" in str(parsed404.get("error", "")).lower(), parsed404

        # 4) >16 MiB Content-Length cap enforcement (16 MiB + 4096 bytes)
        cap_bytes = 16 * 1024 * 1024
        prefix = b'{"tool":"native_scene_graph","args":{"action":"inspect","pad":"'
        suffix = b'"}}'
        pad_len = (cap_bytes + 4096) - len(prefix) - len(suffix)
        total_len = len(prefix) + pad_len + len(suffix)
        assert total_len > cap_bytes

        header = (
            f"POST /aether/call HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{host.port}\r\n"
            f"Content-Type: application/json\r\n"
            f"Content-Length: {total_len}\r\n"
            f"Connection: close\r\n\r\n"
        ).encode("ascii")

        resp_chunks: list[bytes] = []
        reset_observed = False
        with socket.create_connection(("127.0.0.1", host.port), timeout=10.0) as sock:
            sock.settimeout(10.0)
            try:
                sock.sendall(header)
                sock.sendall(prefix)
                chunk = b"a" * 65536
                remaining = pad_len
                while remaining > 0:
                    send_n = min(remaining, len(chunk))
                    sock.sendall(chunk[:send_n])
                    remaining -= send_n
                sock.sendall(suffix)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, OSError):
                reset_observed = True

            try:
                while True:
                    data = sock.recv(4096)
                    if not data:
                        break
                    resp_chunks.append(data)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, TimeoutError, OSError):
                reset_observed = True

        raw_resp = b"".join(resp_chunks)
        if raw_resp:
            status_line = raw_resp.split(b"\r\n", 1)[0].decode("ascii", errors="replace")
            assert not status_line.startswith("HTTP/1.1 200"), f">16 MiB request unexpectedly accepted: {status_line}"
            assert (" 400 " in status_line) or (" 413 " in status_line), status_line
        else:
            assert reset_observed is True, "Expected 400/413 HTTP response or connection reset on >16 MiB payload"

        # Host must remain alive and responsive immediately after oversized request.
        health = host.client.health()
        assert isinstance(health, dict), health


@e2e_test(
    id="T2-F13-04",
    tier=2,
    features=["F13"],
    title="begin_tx/commit/rollback out-of-order commit, double-commit, unknown tx, and rollback state restoration",
    requires=("has_host", "has_tx_tools"),
    milestone="M3",
)
def test_f13_transaction_boundaries_and_rollback_restore(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        base_hash = host.client.call("world_hash", {})
        base_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        base_count = _scene_entity_count(base_scene)

        # Nested transactions: outer tx1 then inner tx2.
        tx1_resp = host.client.call("begin_tx", {"label": "outer_tx"})
        tx1 = tx1_resp.get("tx_id") if isinstance(tx1_resp, dict) else tx1_resp
        assert tx1 is not None, tx1_resp

        host.client.call("native_scene_graph", {"action": "spawn", "name": "TxEntityA", "pos": [1.0, 0.0, 0.0]})

        tx2_resp = host.client.call("begin_tx", {"label": "inner_tx"})
        tx2 = tx2_resp.get("tx_id") if isinstance(tx2_resp, dict) else tx2_resp
        assert tx2 is not None and tx2 != tx1, (tx1_resp, tx2_resp)

        host.client.call("native_scene_graph", {"action": "spawn", "name": "TxEntityB", "pos": [2.0, 0.0, 0.0]})

        # Out-of-order commit of outer tx1 while inner tx2 is topmost must fail cleanly.
        raised, info = _call_expect_error_or_flag(host.client, "commit", {"tx_id": tx1})
        if raised:
            assert any(tok in str(info).lower() for tok in ("topmost", "nested", "expected", "order")), info

        # Rollback inner tx2: TxEntityB disappears, TxEntityA remains.
        host.client.call("rollback", {"tx_id": tx2})
        mid_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        assert _find_entity(mid_scene, "TxEntityB") is None, mid_scene
        assert _find_entity(mid_scene, "TxEntityA") is not None, mid_scene

        # Rollback outer tx1: TxEntityA disappears and world_hash / entity count matches baseline.
        host.client.call("rollback", {"tx_id": tx1})
        restored_scene = host.client.call("native_scene_graph", {"action": "inspect"})
        assert _find_entity(restored_scene, "TxEntityA") is None, restored_scene
        assert _scene_entity_count(restored_scene) == base_count, (base_count, restored_scene)
        assert host.client.call("world_hash", {}) == base_hash

        # Double-commit / rollback after commit / unknown tx_id must all fail cleanly.
        tx3_resp = host.client.call("begin_tx", {"label": "double_commit_tx"})
        tx3 = tx3_resp.get("tx_id") if isinstance(tx3_resp, dict) else tx3_resp
        host.client.call("commit", {"tx_id": tx3})

        _call_expect_error_or_flag(host.client, "commit", {"tx_id": tx3})
        _call_expect_error_or_flag(host.client, "rollback", {"tx_id": tx3})
        _call_expect_error_or_flag(host.client, "rollback", {"tx_id": 9999999})


@e2e_test(
    id="T2-F13-05",
    tier=2,
    features=["F13"],
    title="aether://engine/schemas MCP resource returns valid JSON Schemas matching tools/list",
    requires=("has_host", "has_schemas_resource"),
    milestone="M3",
)
def test_f13_mcp_schemas_resource_matches_tools_list(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, McpStdioClient(ctx.binaries.aether_host, iso) as mcp:
        mcp.initialize()
        resources = mcp.list_resources()
        uris = {r.get("uri") for r in resources if isinstance(r, dict)}
        assert "aether://engine/schemas" in uris, uris

        schemas_doc = mcp.read_resource("aether://engine/schemas")
        assert isinstance(schemas_doc, dict) and schemas_doc, schemas_doc

        tools_list = mcp.list_tools()
        assert len(tools_list) > 0
        tool_names = set()
        for tool in tools_list:
            assert isinstance(tool, dict)
            name = tool.get("name")
            assert isinstance(name, str) and name
            tool_names.add(name)
            input_schema = tool.get("inputSchema")
            assert isinstance(input_schema, dict), f"Tool {name} missing inputSchema: {tool!r}"
            assert input_schema.get("type") == "object" or "$schema" in input_schema or "properties" in input_schema, tool

        # Extract tool schemas map from schemas_doc (supports {"tools": {...}} or {"schemas": {...}} or flat map).
        schema_map = schemas_doc.get("tools") or schemas_doc.get("schemas") or schemas_doc
        assert isinstance(schema_map, dict), schemas_doc
        for key, schema_obj in schema_map.items():
            if not isinstance(schema_obj, dict):
                continue
            assert (
                "type" in schema_obj
                or "properties" in schema_obj
                or "$schema" in schema_obj
                or "$defs" in schema_obj
                or "definitions" in schema_obj
                or "anyOf" in schema_obj
                or "oneOf" in schema_obj
            ), f"Invalid JSON Schema entry for {key}: {schema_obj!r}"

        # If schemas_doc indexes by tool name, verify overlap with tools/list.
        matching_keys = set(schema_map.keys()) & tool_names
        if matching_keys:
            assert len(matching_keys) >= min(5, len(tool_names))


# ---------------------------------------------------------------------------
# Feature F14 — Multi-Turn Agent Chat & 1-Click BYOK Pipeline (T2-F14-01 .. 07)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F14-01",
    tier=2,
    features=["F14"],
    title="Unsigned cloud asset providers return structured needs_signin prompt without crashing",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_unsigned_cloud_asset_providers_prompt_signin(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(ctx.binaries.aether_host, iso) as host:
        assert host.client is not None

        for prov in ("meshy", "tripo", "rodin", "elevenlabs", "skybox"):
            res = host.client.call(
                "native_ai_generate_asset",
                {"provider": prov, "prompt": "ornate brass compass", "auto_spawn": False},
            )
            assert isinstance(res, dict), f"{prov}: {res!r}"
            assert res.get("ok") is False, f"{prov}: {res!r}"
            assert res.get("needs_signin") is True, f"{prov}: {res!r}"
            assert res.get("provider") == prov, f"{prov}: {res!r}"
            assert str(res.get("signin_url", "")).startswith("https://"), f"{prov}: {res!r}"
            assert res.get("env_var"), f"{prov}: {res!r}"

        bal = host.client.call("native_ai_accounts", {"action": "check_balance", "provider": "tripo"})
        assert isinstance(bal, dict)
        assert bal.get("ok") is False and bal.get("needs_signin") is True and bal.get("provider") == "tripo", bal


@e2e_test(
    id="T2-F14-02",
    tier=2,
    features=["F14"],
    title="native_ai_generate_asset rejects empty/whitespace prompt, unknown provider, and coding-agent IDs",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_generate_asset_invalid_prompt_and_coding_agent_ids(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, HostProcess(
        ctx.binaries.aether_host,
        iso,
        env_overrides={
            "OPENAI_API_KEY": "sk-dummy-coding-agent-check",
            "ANTHROPIC_API_KEY": "sk-ant-dummy-coding-agent-check",
            "GEMINI_API_KEY": "gm-dummy-coding-agent-check",
        },
    ) as host:
        assert host.client is not None

        # Explicit whitespace / empty prompt (omitted prompt defaults to "tactical prop").
        for bad_prompt in ("", "   \t\n  "):
            try:
                host.client.call(
                    "native_ai_generate_asset",
                    {"provider": "local_procedural", "prompt": bad_prompt, "auto_spawn": False},
                )
                raise AssertionError(f"Expected HostRpcError for empty prompt {bad_prompt!r}")
            except HostRpcError as exc:
                assert "prompt must not be empty" in exc.message.lower(), exc.message

        # Coding-agent IDs cannot be passed as asset generators (with keys configured for key-requiring agents).
        for agent_id in ("openai_codex", "anthropic_claude", "google_gemini", "antigravity", "local_ollama"):
            try:
                host.client.call(
                    "native_ai_generate_asset",
                    {"provider": agent_id, "prompt": "wooden crate", "auto_spawn": False},
                )
                raise AssertionError(f"Expected HostRpcError for coding agent {agent_id}")
            except HostRpcError as exc:
                assert "coding agent" in exc.message.lower(), exc.message

        # Unknown asset provider ID.
        try:
            host.client.call(
                "native_ai_generate_asset",
                {"provider": "nonexistent_asset_gen_999", "prompt": "wooden crate", "auto_spawn": False},
            )
            raise AssertionError("Expected HostRpcError for unknown asset provider")
        except HostRpcError as exc:
            assert "unknown asset provider" in exc.message.lower(), exc.message


@e2e_test(
    id="T2-F14-03",
    tier=2,
    features=["F14"],
    title="native_ai_accounts unknown provider, empty key, masked-key safety, vault-vs-env precedence, and trailing-slash endpoint",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_accounts_security_precedence_and_endpoint_normalization(ctx: E2EContext) -> None:
    env_openai_key = "sk-env-secret-11112222"
    env_meshy_key = "msy-env-secret-33334444"
    vault_openai_key = "sk-vault-secret-88889999"

    with ctx.new_isolated_env() as iso, MockByokServer() as mock_srv:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"OPENAI_API_KEY": env_openai_key, "MESHY_API_KEY": env_meshy_key},
        ) as host:
            assert host.client is not None

            # 1) Unknown action and unknown provider errors.
            try:
                host.client.call("native_ai_accounts", {"action": "purge_all"})
                raise AssertionError("Expected error for unknown native_ai_accounts action")
            except HostRpcError as exc:
                assert "unknown native_ai_accounts action" in exc.message.lower(), exc.message

            for action in ("sign_in", "sign_out", "check_balance"):
                try:
                    host.client.call(
                        "native_ai_accounts",
                        {"action": action, "provider": "bogus_provider_f14", "api_key": "abc"},
                    )
                    raise AssertionError(f"Expected unknown provider error on {action}")
                except HostRpcError as exc:
                    assert "unknown ai provider" in exc.message.lower(), exc.message

            # 2) Empty / whitespace API key on key-requiring provider.
            try:
                host.client.call(
                    "native_ai_accounts",
                    {"action": "sign_in", "provider": "openai_codex", "api_key": "   "},
                )
                raise AssertionError("Expected empty API key error")
            except HostRpcError as exc:
                assert "non-empty api key" in exc.message.lower(), exc.message

            # 3) Env key resolution & masked key non-leakage before vault sign-in.
            listed_env = host.client.call("native_ai_accounts", {"action": "list"})
            serialized_env = json.dumps(listed_env)
            assert env_openai_key not in serialized_env, "Raw OPENAI_API_KEY leaked in list output!"
            assert env_meshy_key not in serialized_env, "Raw MESHY_API_KEY leaked in list output!"
            meshy_entry = next(p for p in listed_env["providers"] if p["id"] == "meshy")
            assert meshy_entry["signed_in"] is True and meshy_entry["source"] == "env", meshy_entry
            assert "4444" in meshy_entry["masked_key"] and "••••" in meshy_entry["masked_key"], meshy_entry

            # 4) Vault sign-in with trailing slashes normalizes endpoint and overrides env key.
            expected_ep = mock_srv.endpoint_for("openai_codex")
            signed = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "openai_codex",
                    "api_key": vault_openai_key,
                    "endpoint": expected_ep + "///",
                },
            )
            assert vault_openai_key not in json.dumps(signed), "Raw vault API key leaked in sign_in output!"
            prov = signed["provider"]
            assert prov["signed_in"] is True and prov["source"] == "vault", prov
            assert prov["verified"] is True, prov
            assert prov["endpoint"] == expected_ep, prov

            # Verify live call uses normalized URL and vault key (not env key).
            mock_srv.clear_requests()
            chat = host.client.call(
                "native_ai_agent_chat",
                {"provider": "openai_codex", "prompt": "Inspect scene", "auto_execute": False},
            )
            assert chat.get("fallback") is not True, chat
            reqs = mock_srv.requests_for("openai_codex")
            assert any(
                r.method == "POST"
                and r.path.endswith("/chat/completions")
                and r.headers.get("authorization") == f"Bearer {vault_openai_key}"
                for r in reqs
            ), reqs

            # 5) Check balance & list never leak raw secret; sign_out removes vault entry.
            bal = host.client.call("native_ai_accounts", {"action": "check_balance", "provider": "openai_codex"})
            assert vault_openai_key not in json.dumps(bal)
            assert bal.get("verified") is True, bal

            out = host.client.call("native_ai_accounts", {"action": "sign_out", "provider": "openai_codex"})
            assert out.get("removed_from_vault") is True, out


@e2e_test(
    id="T2-F14-04",
    tier=2,
    features=["F14"],
    title="MockByokServer fault injection (401, 500, invalid JSON, malformed schema) falls back to deterministic planner",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_agent_chat_fault_injection_fallback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            for prov in ("openai_codex", "anthropic_claude", "google_gemini"):
                res = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"e2e_fault_key_{prov}",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert res.get("ok") is True and res["provider"]["verified"] is True, res

            # 1) 401 Unauthorized on openai_codex -> fallback to deterministic_planner
            mock_srv.set_fault("openai_codex", status=401, body={"error": "invalid_api_key"})
            r401 = host.client.call(
                "native_ai_agent_chat",
                {"provider": "openai_codex", "prompt": "add dramatic warm point lights", "auto_execute": False},
            )
            assert r401.get("ok") is True and r401.get("fallback") is True, r401
            assert r401.get("mode") == "deterministic_planner", r401
            assert r401.get("requested_provider") == "openai_codex", r401
            assert "401" in str(r401.get("fallback_reason", "")), r401
            assert len(r401.get("tool_calls", [])) >= 1, r401

            # 2) 500 Internal Server Error on anthropic_claude -> fallback
            mock_srv.set_fault("anthropic_claude", status=500)
            r500 = host.client.call(
                "native_ai_agent_chat",
                {"provider": "anthropic_claude", "prompt": "build a stormy medieval courtyard", "auto_execute": False},
            )
            assert r500.get("ok") is True and r500.get("fallback") is True, r500
            assert r500.get("mode") == "deterministic_planner", r500
            assert "500" in str(r500.get("fallback_reason", "")), r500

            # 3) Malformed JSON body (200 OK with invalid JSON) on google_gemini -> fallback
            mock_srv.set_fault("google_gemini", status=200, invalid_json=True)
            rmal = host.client.call(
                "native_ai_agent_chat",
                {"provider": "google_gemini", "prompt": "spawn a wooden cabin and campfire", "auto_execute": False},
            )
            assert rmal.get("ok") is True and rmal.get("fallback") is True, rmal
            assert rmal.get("mode") == "deterministic_planner", rmal
            assert str(rmal.get("fallback_reason", "")).strip() != "", rmal

            # 4) Valid JSON missing expected LLM schema fields on openai_codex -> fallback
            mock_srv.set_fault("openai_codex", status=200, body={"unexpected": 123})
            rschema = host.client.call(
                "native_ai_agent_chat",
                {"provider": "openai_codex", "prompt": "Inspect scene", "auto_execute": False},
            )
            assert rschema.get("ok") is True and rschema.get("fallback") is True, rschema
            assert rschema.get("mode") == "deterministic_planner", rschema


@e2e_test(
    id="T2-F14-05",
    tier=2,
    features=["F14"],
    title="MockByokServer fault injection (401, 500, 6s check_balance timeout, elevenlabs raw WAV) on asset/probe endpoints",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_asset_gen_and_probe_fault_injection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=20.0) as host:
            assert host.client is not None

            for prov in ("meshy", "tripo", "elevenlabs"):
                res = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"e2e_asset_key_{prov}",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert res.get("ok") is True and res["provider"]["verified"] is True, res

            # 1) 401 on meshy asset gen -> HostRpcError containing HTTP 401
            mock_srv.set_fault("meshy", status=401, body={"error": "unauthorized"})
            try:
                host.client.call(
                    "native_ai_generate_asset",
                    {"provider": "meshy", "prompt": "sci-fi crate", "auto_spawn": False},
                )
                raise AssertionError("Expected HostRpcError on meshy 401")
            except HostRpcError as exc:
                assert "401" in exc.message, exc.message

            # 2) 500 on tripo asset gen -> HostRpcError containing HTTP 500
            mock_srv.set_fault("tripo", status=500, body={"error": "server_error"})
            try:
                host.client.call(
                    "native_ai_generate_asset",
                    {"provider": "tripo", "prompt": "sci-fi crate", "auto_spawn": False},
                )
                raise AssertionError("Expected HostRpcError on tripo 500")
            except HostRpcError as exc:
                assert "500" in exc.message, exc.message

            # 3) Timeout fault injection on check_balance (probe_provider uses 6s curl timeout -> delay_s=7.5)
            mock_srv.set_fault("tripo", delay_s=7.5)
            bal_timeout = host.client.call(
                "native_ai_accounts",
                {"action": "check_balance", "provider": "tripo"},
                timeout=20.0,
            )
            assert bal_timeout.get("ok") is False, bal_timeout
            assert bal_timeout.get("verified") is False, bal_timeout
            assert str(bal_timeout.get("note", "")).strip() != "", bal_timeout

            # 4) Clear faults and verify elevenlabs non-JSON raw binary WAV response succeeds cleanly.
            mock_srv.clear_faults()
            mock_srv.set_elevenlabs_json_mode(False)
            wav_res = host.client.call(
                "native_ai_generate_asset",
                {"provider": "elevenlabs", "prompt": "laser blast", "mode": "sfx", "auto_spawn": False},
            )
            assert wav_res.get("ok") is True, wav_res
            assert wav_res.get("provider") == "elevenlabs", wav_res
            assert wav_res.get("status") == "completed", wav_res
            resp_obj = wav_res.get("response", {})
            assert isinstance(resp_obj, dict) and "raw" in resp_obj, wav_res
            assert "RIFF" in str(resp_obj["raw"]), resp_obj


@e2e_test(
    id="T2-F14-06",
    tier=2,
    features=["F14"],
    title="Corrupt ai_accounts.json recovery and multi-turn agent chat history boundary",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_corrupt_vault_recovery_and_multiturn_chat_boundary(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso, MockByokServer() as mock_srv:
        # Pre-populate isolated vault paths with corrupted JSON before launching host.
        win_vault = iso.localappdata / "AetherEngine" / "ai_accounts.json"
        win_vault.parent.mkdir(parents=True, exist_ok=True)
        win_vault.write_bytes(b"{corrupt_vault_json_not_valid[[[\x00\xff")

        xdg_vault = iso.xdg_config / "aether-engine" / "ai_accounts.json"
        xdg_vault.parent.mkdir(parents=True, exist_ok=True)
        xdg_vault.write_bytes(b"{corrupt_vault_json_not_valid[[[")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Corrupt vault must load cleanly as empty without crashing host.
            listed = host.client.call("native_ai_accounts", {"action": "list"})
            assert listed.get("ok") is True and listed.get("total_providers") == 11, listed
            openai_entry = next(p for p in listed["providers"] if p["id"] == "openai_codex")
            assert openai_entry["signed_in"] is False, openai_entry

            # Signing in overwrites corrupt vault with valid JSON on disk.
            signed = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "openai_codex",
                    "api_key": "sk-recovered-vault-9999",
                    "endpoint": mock_srv.endpoint_for("openai_codex"),
                },
            )
            assert signed.get("ok") is True and signed["provider"]["verified"] is True, signed
            reparsed_vault = json.loads(win_vault.read_text(encoding="utf-8"))
            assert "openai_codex" in reparsed_vault.get("accounts", {}), reparsed_vault

            # Multi-turn chat boundary: 12 sequential turns including empty & oversized 4KB prompts.
            prompts = [
                "",
                "   ",
                "Inspect the scene and report entity count",
                "add dramatic warm point lights",
                "enable 4-bounce path tracer and golden hour god-rays",
                "spawn a wooden cabin and campfire",
                "build a stormy medieval courtyard",
                "load biped shooter animation and play sprint",
                "port my unity project scenes/Main.unity",
                "X" * 4096,
                "Check lighting & shadows again",
                "Final turn summary",
            ]
            for idx, prompt in enumerate(prompts):
                turn_res = host.client.call(
                    "native_ai_agent_chat",
                    {
                        "provider": "builtin_planner" if idx % 2 == 0 else "openai_codex",
                        "prompt": prompt,
                        "auto_execute": False,
                    },
                )
                assert turn_res.get("ok") is True, (idx, turn_res)
                assert isinstance(turn_res.get("tool_calls"), list), (idx, turn_res)
                assert isinstance(turn_res.get("reply"), str) and turn_res["reply"], (idx, turn_res)

            assert isinstance(host.client.health(), dict)


@e2e_test(
    id="T2-F14-07",
    tier=2,
    features=["F14"],
    title="FORGE3D_HOME missing/empty path fallback and forge3d_local probe boundaries",
    requires=("has_host",),
    milestone="M3",
)
def test_f14_forge3d_home_missing_and_local_probe(ctx: E2EContext) -> None:
    # 1) Nonexistent FORGE3D_HOME path must never crash generate_asset or check_balance.
    with ctx.new_isolated_env() as iso_missing:
        missing_dir = iso_missing.work / "nonexistent_forge3d_dir"
        assert not missing_dir.exists()
        with HostProcess(
            ctx.binaries.aether_host,
            iso_missing,
            env_overrides={"FORGE3D_HOME": str(missing_dir)},
        ) as host:
            assert host.client is not None
            gen_res = host.client.call(
                "native_ai_generate_asset",
                {"provider": "forge3d_local", "prompt": "mossy stone pillar", "auto_spawn": False},
            )
            assert gen_res.get("ok") is True, gen_res
            assert gen_res.get("provider") == "forge3d_local", gen_res
            assert gen_res.get("status") == "ready_local", gen_res
            assert gen_res.get("estimated_credits") == 0, gen_res
            detected = gen_res.get("forge3d_detected")
            assert isinstance(detected, bool), gen_res

            bal = host.client.call("native_ai_accounts", {"action": "check_balance", "provider": "forge3d_local"})
            assert bal.get("provider") == "forge3d_local", bal
            assert bal.get("verified") is detected, (gen_res, bal)

            # Empty api_key sign_in on requires_key=false local provider must succeed cleanly.
            si = host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "forge3d_local", "api_key": ""},
            )
            assert si.get("ok") is True and si["provider"]["id"] == "forge3d_local", si

    # 2) Existing empty FORGE3D_HOME directory inside IsolatedEnv overrides default and is reported cleanly.
    with ctx.new_isolated_env() as iso_present:
        assert iso_present.forge3d.is_dir()
        with HostProcess(ctx.binaries.aether_host, iso_present) as host:
            assert host.client is not None
            gen_res = host.client.call(
                "native_ai_generate_asset",
                {"provider": "forge3d_local", "prompt": "steel crate", "auto_spawn": False},
            )
            assert gen_res.get("ok") is True, gen_res
            assert gen_res.get("forge3d_detected") is True, gen_res
            assert gen_res.get("forge3d_path") == str(iso_present.forge3d), gen_res
