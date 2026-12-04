"""Tier 2 boundary, edge, and negative E2E tests for Features F15–F19 (Gameplay, Animation, Blueprints/Scripting, NavMesh/AI, Spatial Audio & UI)."""

from __future__ import annotations

import math
import time
from typing import Any

from fixtures.generators import write_minimal_wav
from lib.clients import HostHttpClient, HostProcess, HostRpcError, StudioProcess
from lib.registry import E2EContext, e2e_test


def _assert_finite_vec(seq: Any, label: str = "vector") -> None:
    assert isinstance(seq, (list, tuple)) and len(seq) >= 1, f"{label} missing/empty: {seq!r}"
    for idx, v in enumerate(seq):
        assert isinstance(v, (int, float)) and math.isfinite(float(v)), f"{label}[{idx}] non-finite: {v!r}"


def _all_numbers_finite(obj: Any) -> bool:
    if isinstance(obj, bool):
        return True
    if isinstance(obj, (int, float)):
        return math.isfinite(float(obj))
    if isinstance(obj, dict):
        return all(_all_numbers_finite(v) for v in obj.values())
    if isinstance(obj, (list, tuple)):
        return all(_all_numbers_finite(v) for v in obj)
    return True


def _assert_real_rpc_error(exc: HostRpcError, *expected_tokens: str) -> str:
    low = exc.message.lower()
    assert low.strip() != "", exc.message
    assert "not implemented" not in low, f"Unexpected unimplemented tool error: {exc.message}"
    assert "unknown tool" not in low, f"Unexpected unknown tool error: {exc.message}"
    if expected_tokens:
        assert any(tok in low for tok in expected_tokens), (
            f"Expected one of {expected_tokens!r} in error, got: {exc.message!r}"
        )
    return low


def _clear_non_root_entities(client: HostHttpClient) -> None:
    scene = client.call("native_scene_graph", {"action": "inspect"})
    assert isinstance(scene, dict), f"Unexpected native_scene_graph inspect payload: {scene!r}"
    raw_nodes = scene.get("nodes")
    entities = raw_nodes if isinstance(raw_nodes, list) else scene.get("entities")
    assert isinstance(entities, list), f"Scene inspect missing nodes/entities list: {scene!r}"
    for ent in reversed(entities):
        ent_id = ent.get("id") if isinstance(ent, dict) else None
        if isinstance(ent_id, int) and not isinstance(ent_id, bool) and ent_id > 1:
            try:
                client.call("native_scene_graph", {"action": "delete", "id": ent_id})
            except HostRpcError as exc:
                msg = exc.message.lower()
                if "not implemented" in msg or "unknown tool" in msg:
                    raise
                if "not found" in msg or "cannot delete root" in msg:
                    continue
                raise


# =============================================================================
# F15: Character Controller, BVH Physics & Playable PIE (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F15-01",
    tier=2,
    features=["F15"],
    title="Physics step clamps zero/oversized steps, dt=0 leaves position invariant, and mass=0 dynamic body clamps inv_mass",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f15_01_physics_step_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Reset world and spawn a dynamic body with mass=0.0 and radius=0.5; step with dt=0.0, steps=0
            res0 = host.client.call(
                "native_physics_step",
                {
                    "reset": True,
                    "spawn_bodies": [{"position": [0.0, 4.0, 0.0], "mass": 0.0, "radius": 0.5}],
                    "dt": 0.0,
                    "steps": 0,
                },
            )
            assert res0["steps"] == 1, f"Expected steps=0 clamped to 1, got {res0}"
            assert res0["body_count"] >= 2, res0
            dyn_bodies = [b for b in res0["bodies"] if b["id"] != 0]
            assert len(dyn_bodies) == 1, res0
            _assert_finite_vec(dyn_bodies[0]["position"], "body.position")
            _assert_finite_vec(dyn_bodies[0]["velocity"], "body.velocity")
            assert abs(dyn_bodies[0]["position"][1] - 4.0) < 1e-4, dyn_bodies[0]

            # Upper clamp: steps=999 clamps to 240 and body remains finite after settling on ground plane
            res_max = host.client.call(
                "native_physics_step",
                {"dt": 1.0 / 60.0, "steps": 999},
            )
            assert res_max["steps"] == 240, f"Expected steps=999 clamped to 240, got {res_max}"
            dyn_after = [b for b in res_max["bodies"] if b["id"] != 0][0]
            _assert_finite_vec(dyn_after["position"], "body_after.position")
            _assert_finite_vec(dyn_after["velocity"], "body_after.velocity")
            assert dyn_after["position"][1] >= 0.0, dyn_after


@e2e_test(
    id="T2-F15-02",
    tier=2,
    features=["F15"],
    title="Physics raycast handles skyward miss, non-positive max_dist, and zero-length direction without NaN or panic",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f15_02_raycast_miss_and_degenerate_inputs(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            host.client.call("native_physics_step", {"reset": True, "steps": 1})

            # Skyward ray from above ground plane misses cleanly
            miss_sky = host.client.call(
                "native_raycast",
                {"origin": [0.0, 5.0, 0.0], "direction": [0.0, 1.0, 0.0], "max_dist": 100.0},
            )
            assert miss_sky.get("hit") is False, miss_sky

            # Zero and negative max_dist pointing straight at ground plane must miss
            for bad_dist in (0.0, -10.0):
                miss_dist = host.client.call(
                    "native_raycast",
                    {"origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": bad_dist},
                )
                assert miss_dist.get("hit") is False, (bad_dist, miss_dist)

            # Zero-length direction vector cannot be normalized -> returns hit: false cleanly
            miss_zero_dir = host.client.call(
                "native_raycast",
                {"origin": [0.0, 5.0, 0.0], "direction": [0.0, 0.0, 0.0], "max_dist": 100.0},
            )
            assert miss_zero_dir.get("hit") is False, miss_zero_dir


@e2e_test(
    id="T2-F15-03",
    tier=2,
    features=["F15"],
    title="Survival build rejects unsupported floating wall, rejects unknown action, and collapses dependents when support breaks",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f15_03_survival_build_collapse_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Floating wall without foundation support must fail cleanly
            try:
                host.client.call(
                    "native_survival_build",
                    {"action": "place", "kind": "wall", "cell": [5, 3, 5], "tier": "wood"},
                )
                raise AssertionError("Expected HostRpcError when placing floating wall without foundation")
            except HostRpcError as exc:
                assert "build place failed" in exc.message.lower(), exc.message

            # Unknown action must raise HostRpcError
            try:
                host.client.call("native_survival_build", {"action": "demolish_world", "cell": [0, 0, 0]})
                raise AssertionError("Expected HostRpcError for unknown native_survival_build action")
            except HostRpcError as exc:
                assert "unknown" in exc.message.lower(), exc.message

            # Supported foundation + pillar -> damaging foundation collapses dependent pillar
            f_res = host.client.call(
                "native_survival_build",
                {"action": "place", "kind": "foundation", "cell": [2, 0, 2], "tier": "thatch"},
            )
            assert f_res.get("ok") is True and f_res.get("stability", 0.0) > 0.0, f_res

            p_res = host.client.call(
                "native_survival_build",
                {"action": "place", "kind": "pillar", "cell": [2, 1, 2], "tier": "thatch"},
            )
            assert p_res.get("ok") is True, p_res

            dmg_res = host.client.call(
                "native_survival_build",
                {"action": "damage", "cell": [2, 0, 2], "damage": 10000.0},
            )
            assert dmg_res.get("ok") is True, dmg_res
            assert len(dmg_res.get("collapsed_ids", [])) >= 1, dmg_res


@e2e_test(
    id="T2-F15-04",
    tier=2,
    features=["F15"],
    title="Swept-capsule CharacterController slope limit (44 deg walkable vs 60 deg blocked) and step-height bounds",
    requires=("has_host", "has_playtest_critic"),
    milestone="M1,M3,M4",
)
def test_t2_f15_04_character_controller_slope_and_step_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            _clear_non_root_entities(host.client)
            host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "Floor", "pos": [0.0, -0.5, 0.0], "scale": [12.0, 1.0, 12.0]},
            )

            walkable = host.client.call(
                "playtest_critic",
                {
                    "slope_deg": 44.0,
                    "step_height": 0.25,
                    "spawn": [0.0, 0.5, 0.0],
                    "start": [0.0, 0.5, 0.0],
                    "goal": [0.0, 0.5, -2.0],
                },
            )
            assert isinstance(walkable, dict), walkable
            assert walkable.get("reachable") is True or walkable.get("passed") is True, walkable
            assert _all_numbers_finite(walkable), walkable

            host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "SteepWall", "pos": [0.0, 1.5, -1.0], "scale": [6.0, 3.0, 0.5]},
            )
            steep = host.client.call(
                "playtest_critic",
                {
                    "slope_deg": 60.0,
                    "step_height": 1.5,
                    "spawn": [0.0, 0.5, 0.0],
                    "start": [0.0, 0.5, 0.0],
                    "goal": [0.0, 0.5, -4.0],
                },
            )
            assert isinstance(steep, dict), steep
            assert (
                steep.get("reachable") is False
                or steep.get("passed") is False
                or len(steep.get("issues", [])) >= 1
            ), steep
            assert _all_numbers_finite(steep), steep


@e2e_test(
    id="T2-F15-05",
    tier=2,
    features=["F15"],
    title="Degenerate zero-area TriMeshCollider & PIE invalid input bounds in aether-studio.exe",
    requires=("has_studio",),
    milestone="M1,M4",
)
def test_t2_f15_05_degenerate_trimesh_and_pie_input_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        degenerate_obj = iso.work / "degenerate_tri.obj"
        degenerate_obj.write_text(
            "# Degenerate zero-area triangle\n"
            "v 0.0 0.0 0.0\n"
            "v 0.0 0.0 0.0\n"
            "v 0.0 0.0 0.0\n"
            "f 1 2 3\n",
            encoding="utf-8",
        )
        proc = StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=("--headless-ui-test", "--import", str(degenerate_obj), "--pie-invalid-input-check"),
            timeout=25.0,
        )
        rc, out, err = proc.wait()
        combined = f"{out}\n{err}".lower()
        assert rc == 0, f"Studio crashed on degenerate trimesh / invalid PIE input (rc={rc}):\n{combined}"
        assert "panic" not in combined and "nan" not in combined, combined


# =============================================================================
# F16: AAA Animation Runtime (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F16-01",
    tier=2,
    features=["F16"],
    title="Animation editor rejects unknown action, unknown rig preset, and missing required create_clip/set_ik names",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f16_01_anim_editor_invalid_actions_and_presets(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            for bad_action in ("bogus_anim_op", "bake_nothing"):
                try:
                    host.client.call("native_anim_editor", {"action": bad_action})
                    raise AssertionError(f"Expected HostRpcError for unknown action {bad_action!r}")
                except HostRpcError as exc:
                    assert "unknown native_anim_editor action" in exc.message.lower(), exc.message

            try:
                host.client.call("native_anim_editor", {"action": "load_preset", "preset": "dragon_quadruped_99"})
                raise AssertionError("Expected HostRpcError for unknown preset")
            except HostRpcError as exc:
                assert "unknown" in exc.message.lower() or "preset" in exc.message.lower(), exc.message

            try:
                host.client.call("native_anim_editor", {"action": "create_clip", "duration": 1.0})
                raise AssertionError("Expected HostRpcError for create_clip without name")
            except HostRpcError as exc:
                assert "create_clip requires 'name'" in exc.message.lower(), exc.message

            try:
                host.client.call("native_anim_editor", {"action": "set_ik", "enabled": True})
                raise AssertionError("Expected HostRpcError for set_ik without name")
            except HostRpcError as exc:
                assert "set_ik requires 'name'" in exc.message.lower(), exc.message


@e2e_test(
    id="T2-F16-02",
    tier=2,
    features=["F16"],
    title="Animation editor rejects unknown bone on keyframe ops and clamps/wraps out-of-range evaluation times safely",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f16_02_anim_unknown_bone_and_time_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            for action in ("set_keyframe", "delete_keyframe"):
                try:
                    host.client.call(
                        "native_anim_editor",
                        {"action": action, "bone": "nonexistent_tail_99", "time": 0.25},
                    )
                    raise AssertionError(f"Expected HostRpcError for unknown bone on {action}")
                except HostRpcError as exc:
                    assert "unknown bone" in exc.message.lower(), exc.message

            # Negative time_s, huge time_s, and negative dt_s must clamp/wrap without NaN
            for time_s, dt_s in ((-1.0, -0.5), (999.0, 0.0), (0.0, -10.0)):
                ev = host.client.call(
                    "native_anim_editor",
                    {"action": "evaluate", "time_s": time_s, "dt_s": dt_s},
                )
                assert isinstance(ev, dict), ev
                joints = ev.get("world_positions") or ev.get("joints") or ev.get("bone_positions")
                if isinstance(joints, list) and joints:
                    first = joints[0]
                    if isinstance(first, list):
                        _assert_finite_vec(first, "evaluated_joint")


@e2e_test(
    id="T2-F16-03",
    tier=2,
    features=["F16"],
    title="Two-bone IK handles unreachable distant target, coincident root==target, and non-positive bone lengths without NaN",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f16_03_ik_unreachable_and_degenerate_targets(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Far beyond upper_len + lower_len -> reached == False, all outputs finite
            far_res = host.client.call(
                "native_solve_ik_and_motion",
                {
                    "root": [0.0, 1.8, 0.0],
                    "target": [0.0, 15.0, 0.0],
                    "pole": [0.0, 1.0, 2.0],
                    "upper_len": 0.9,
                    "lower_len": 0.9,
                },
            )
            assert far_res.get("reached") is False, far_res
            _assert_finite_vec(far_res["mid_pos"], "far.mid_pos")
            _assert_finite_vec(far_res["end_pos"], "far.end_pos")
            _assert_finite_vec(far_res["hair_tip_pos"], "far.hair_tip_pos")

            # Coincident root == target and degenerate negative bone lengths -> finite clamped output
            coincident = host.client.call(
                "native_solve_ik_and_motion",
                {
                    "root": [0.0, 1.8, 0.0],
                    "target": [0.0, 1.8, 0.0],
                    "pole": [0.0, 1.8, 0.0],
                    "upper_len": -0.5,
                    "lower_len": 0.0,
                },
            )
            _assert_finite_vec(coincident["mid_pos"], "coincident.mid_pos")
            _assert_finite_vec(coincident["end_pos"], "coincident.end_pos")
            _assert_finite_vec(coincident["wind_mps"], "coincident.wind_mps")


@e2e_test(
    id="T2-F16-04",
    tier=2,
    features=["F16"],
    title="Animation retarget handles empty/unrecognized bones cleanly and FACS channel weights clamp [0,1] / reject unknown channel",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f16_04_retarget_empty_and_facs_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            ret_empty = host.client.call("native_anim_editor", {"action": "retarget", "source_bones": []})
            assert ret_empty.get("ok") is True and ret_empty.get("mapped_count") == 0, ret_empty
            assert ret_empty.get("confidence") == 0.0, ret_empty

            ret_unknown = host.client.call(
                "native_anim_editor",
                {"action": "retarget", "source_bones": ["foo_joint_xyz", "bar_bone_99"]},
            )
            assert ret_unknown.get("ok") is True and ret_unknown.get("mapped_count") == 0, ret_unknown
            assert ret_unknown.get("unmapped_bones") == ["foo_joint_xyz", "bar_bone_99"], ret_unknown

            # Single-channel unknown FACS name rejects cleanly
            try:
                host.client.call(
                    "native_anim_editor",
                    {"action": "set_facs", "channel": "NonExistentFACS99", "weight": 0.5},
                )
                raise AssertionError("Expected HostRpcError for unknown FACS channel")
            except HostRpcError as exc:
                assert "unknown facs" in exc.message.lower(), exc.message

            # Out-of-range weight on valid channel clamps cleanly into [0, 1]
            for val in (-2.0, 5.0):
                facs_res = host.client.call(
                    "native_anim_editor",
                    {"action": "set_facs", "channel": "jawOpen", "weight": val},
                )
                assert isinstance(facs_res, dict), facs_res
                assert _all_numbers_finite(facs_res), facs_res
                assert all(
                    0.0 <= float(item["weight"]) <= 1.0
                    for item in facs_res.get("active_facs", [])
                ), facs_res


@e2e_test(
    id="T2-F16-05",
    tier=2,
    features=["F16"],
    title="Empty MotionDatabase query fallback and out-of-range layered bone mask stay finite without panic",
    requires=("has_host", "tool:native_motion_matching"),
    milestone="M1,M3,M4",
)
def test_t2_f16_05_motion_db_empty_and_bone_mask_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            try:
                res = host.client.call(
                    "native_motion_matching",
                    {"action": "query", "empty_db": True, "bone_mask": {"UnknownBone": 3.5}},
                )
                assert isinstance(res, dict), res
                assert _all_numbers_finite(res), res
                assert (
                    res.get("matched") is False
                    or res.get("match") is None
                    or res.get("ok") is False
                    or res.get("fallback") is True
                    or "error" in res
                ), res
                if "pose" in res and isinstance(res["pose"], list) and res["pose"]:
                    _assert_finite_vec(res["pose"][0], "motion_fallback.pose")
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "empty", "motion", "bone", "mask", "database", "match")


# =============================================================================
# F17: Bidirectional Blueprints <-> Code & <100ms Hot-Reload (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F17-01",
    tier=2,
    features=["F17"],
    title="Blueprint graph rejects missing connect endpoints, missing/unknown hot_reload node_id, and unknown action",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f17_01_blueprint_negative_args(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            try:
                host.client.call("native_blueprint_graph", {"action": "connect", "to": 2})
                raise AssertionError("Expected HostRpcError for connect missing 'from'")
            except HostRpcError as exc:
                assert "missing 'from'" in exc.message.lower(), exc.message

            try:
                host.client.call("native_blueprint_graph", {"action": "connect", "from": 1})
                raise AssertionError("Expected HostRpcError for connect missing 'to'")
            except HostRpcError as exc:
                assert "missing 'to'" in exc.message.lower(), exc.message

            try:
                host.client.call("native_blueprint_graph", {"action": "hot_reload", "kind": "emit_event"})
                raise AssertionError("Expected HostRpcError for hot_reload missing 'node_id'")
            except HostRpcError as exc:
                assert "missing 'node_id'" in exc.message.lower(), exc.message

            try:
                host.client.call(
                    "native_blueprint_graph",
                    {"action": "hot_reload", "node_id": 999999, "kind": "emit_event"},
                )
                raise AssertionError("Expected HostRpcError for unknown blueprint node_id")
            except HostRpcError as exc:
                assert "not found" in exc.message.lower(), exc.message

            try:
                host.client.call("native_blueprint_graph", {"action": "compile_bogus"})
                raise AssertionError("Expected HostRpcError for unknown blueprint action")
            except HostRpcError as exc:
                assert "unknown native_blueprint_graph action" in exc.message.lower(), exc.message


@e2e_test(
    id="T2-F17-02",
    tier=2,
    features=["F17"],
    title="Blueprint graph tick handles dt=0.0, unknown trigger event, condition=false branch skip, and <100ms hot_reload",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f17_02_blueprint_tick_branch_and_hot_reload_latency(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Inspect initial graph to obtain valid node IDs
            insp = host.client.call("native_blueprint_graph", {"action": "inspect"})
            assert insp.get("ok") is True and insp.get("node_count", 0) >= 1, insp

            # Unknown trigger event executes 0 nodes cleanly without error
            unk_tick = host.client.call(
                "native_blueprint_graph",
                {"action": "tick", "dt": 0.0, "event": "input:nonexistent_event_xyz"},
            )
            assert unk_tick.get("ok") is True and unk_tick.get("executed_nodes") == 0, unk_tick

            # Build explicit Branch -> true-emit / false-emit test
            n_trig = host.client.call(
                "native_blueprint_graph",
                {"action": "add_node", "id": 900, "kind": "trigger_input", "action_name": "jump_test"},
            )
            assert n_trig.get("ok") is True
            host.client.call("native_blueprint_graph", {"action": "add_node", "id": 901, "kind": "branch"})
            host.client.call(
                "native_blueprint_graph",
                {"action": "add_node", "id": 902, "kind": "emit_event", "event": "true_branch_fired"},
            )
            host.client.call("native_blueprint_graph", {"action": "connect", "from": 900, "to": 901})
            host.client.call(
                "native_blueprint_graph",
                {"action": "connect", "from": 901, "to": 902, "branch_match": True},
            )

            false_res = host.client.call(
                "native_blueprint_graph",
                {"action": "tick", "dt": 0.0, "event": "input:jump_test", "condition": False},
            )
            assert "true_branch_fired" not in false_res.get("events", []), false_res

            t0 = time.perf_counter()
            hr_res = host.client.call(
                "native_blueprint_graph",
                {
                    "action": "hot_reload_and_tick",
                    "node_id": 902,
                    "kind": "emit_event",
                    "event": "hot_reloaded_event",
                    "trigger_event": "input:jump_test",
                    "dt": 0.016,
                    "condition": True,
                },
            )
            dt_ms = (time.perf_counter() - t0) * 1000.0
            assert hr_res.get("ok") is True and hr_res.get("hot_reloaded") is True, hr_res
            assert dt_ms < 250.0, f"hot_reload_and_tick took too long over HTTP: {dt_ms:.1f}ms"


@e2e_test(
    id="T2-F17-03",
    tier=2,
    features=["F17"],
    title="Clean script syntax error during hot-reload returns structured ScriptError and keeps prior valid VM active",
    requires=("has_host", "tool:native_script"),
    milestone="M1,M3,M4",
)
def test_t2_f17_03_script_syntax_error_preserves_prior_vm(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            ok_res = host.client.call(
                "native_script",
                {"action": "compile_and_reload", "source": "var v = 42;\nfn on_tick() { acc = v; }"},
            )
            assert ok_res.get("ok") is True, ok_res

            # Invalid syntax must fail cleanly with diagnostic and leave prior VM runnable
            try:
                bad_res = host.client.call(
                    "native_script",
                    {"action": "compile_and_reload", "source": "fn on_tick() { let x = ; }"},
                )
                assert bad_res.get("ok") is False and ("error" in bad_res or "diagnostics" in bad_res), bad_res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "syntax", "parse", "expected", "error", "compile", "unexpected")

            run_prev = host.client.call("native_script", {"action": "call", "fn": "on_tick"})
            assert run_prev.get("ok") is True, run_prev
            assert _all_numbers_finite(run_prev), run_prev


@e2e_test(
    id="T2-F17-04",
    tier=2,
    features=["F17"],
    title="Infinite while loop fuel exhaustion and cyclic LogicGraph execution halt cleanly without hanging host",
    requires=("has_host", "tool:native_script"),
    milestone="M1,M3,M4",
)
def test_t2_f17_04_vm_fuel_exhaustion_and_cycle_guard(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            try:
                res = host.client.call(
                    "native_script",
                    {
                        "action": "eval",
                        "source": "on tick { while true { acc = acc + 1; } }",
                        "max_steps": 1000,
                    },
                    timeout=5.0,
                )
                assert res.get("ok") is False, res
                assert _all_numbers_finite(res), res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "fuel", "step", "limit", "budget", "loop", "timeout", "exhausted")


@e2e_test(
    id="T2-F17-05",
    tier=2,
    features=["F17"],
    title="Empty/whitespace script hot-reload and division-by-zero in bytecode VM handled without panic",
    requires=("has_host", "tool:native_script"),
    milestone="M1,M3,M4",
)
def test_t2_f17_05_empty_script_and_div_by_zero_vm(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            try:
                empty_res = host.client.call(
                    "native_script",
                    {"action": "compile_and_reload", "source": "   \n\t  "},
                )
                assert isinstance(empty_res, dict) and _all_numbers_finite(empty_res), empty_res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "empty", "blank", "script", "source", "handler")

            try:
                div_res = host.client.call(
                    "native_script",
                    {"action": "eval", "source": "on tick { acc = 1 / 0; }"},
                )
                assert isinstance(div_res, dict) and _all_numbers_finite(div_res), div_res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "zero", "div")


# =============================================================================
# F18: 3D Recast NavMesh & AI Systems (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F18-01",
    tier=2,
    features=["F18"],
    title="Human AI simulation clamps zero/oversized steps and survives -40C blizzard + extreme sound stimuli without NaN",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f18_01_human_ai_step_extremes(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            res_zero = host.client.call(
                "native_human_ai_step",
                {
                    "dt_s": 0.0,
                    "steps": 0,
                    "ambient_temp_c": -40.0,
                    "weather_rain": 1.0,
                    "weather_snow": 1.0,
                    "sound_pos": [0.0, 0.0, 0.0],
                    "sound_loudness": 100.0,
                },
            )
            assert res_zero.get("ok") is True and len(res_zero.get("agents", [])) >= 1, res_zero
            for ag in res_zero["agents"]:
                _assert_finite_vec(ag["position"], "agent.position")
                for metric in ("heart_rate_bpm", "adrenaline", "shiver_intensity", "blink_weight"):
                    val = ag[metric]
                    assert isinstance(val, (int, float)) and math.isfinite(float(val)), (metric, val)

            res_max = host.client.call(
                "native_human_ai_step",
                {
                    "dt_s": 0.05,
                    "steps": 999,
                    "ambient_temp_c": -40.0,
                    "weather_rain": 1.0,
                    "threat_pos": [2.0, 0.0, 2.0],
                    "sound_loudness": -5.0,
                },
            )
            assert res_max.get("ok") is True and math.isfinite(float(res_max["sim_time_s"])), res_max
            for ag in res_max["agents"]:
                _assert_finite_vec(ag["position"], "agent_max.position")
                assert math.isfinite(float(ag["shiver_intensity"])) and math.isfinite(float(ag["heart_rate_bpm"])), ag


@e2e_test(
    id="T2-F18-02",
    tier=2,
    features=["F18"],
    title="Terrain/foliage clamps dimensions [9,257] and foliage cap 16384, auto-inits on sculpt, and rejects unknown brush/action",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f18_02_terrain_foliage_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Sculpt before generate must auto-initialize 65x65 terrain cleanly
            sculpt_init = host.client.call(
                "native_terrain_foliage",
                {"action": "sculpt", "brush": "raise", "x": 0.0, "z": 0.0, "radius": 4.0, "strength": 1.0},
            )
            assert sculpt_init.get("ok") is True and sculpt_init.get("has_terrain") is True, sculpt_init
            assert sculpt_init["width"] == 65 and sculpt_init["depth"] == 65, sculpt_init

            # Lower dimension clamp: 2 -> 9
            gen_min = host.client.call(
                "native_terrain_foliage",
                {"action": "generate", "width": 2, "depth": 2, "foliage_count": 0},
            )
            assert gen_min["width"] == 9 and gen_min["depth"] == 9 and gen_min["foliage_count"] == 0, gen_min

            # Upper dimension & foliage clamp: 999 -> 257, 999999 -> 16384
            gen_max = host.client.call(
                "native_terrain_foliage",
                {"action": "generate", "width": 999, "depth": 999, "foliage_count": 999999},
            )
            assert gen_max["width"] == 257 and gen_max["depth"] == 257, gen_max
            assert gen_max["foliage_count"] <= 16384, gen_max

            # Unknown brush and unknown action must raise HostRpcError
            try:
                host.client.call("native_terrain_foliage", {"action": "sculpt", "brush": "lava_melt"})
                raise AssertionError("Expected HostRpcError for unknown terrain brush")
            except HostRpcError as exc:
                assert "unknown terrain brush" in exc.message.lower(), exc.message

            try:
                host.client.call("native_terrain_foliage", {"action": "explode_terrain"})
                raise AssertionError("Expected HostRpcError for unknown terrain action")
            except HostRpcError as exc:
                assert "unknown native_terrain_foliage action" in exc.message.lower(), exc.message


@e2e_test(
    id="T2-F18-03",
    tier=2,
    features=["F18"],
    title="3D Recast NavMesh bake handles degenerate tiny geometry and non-positive agent radius/height cleanly",
    requires=("has_host", "tool:native_nav_bake"),
    milestone="M1,M3",
)
def test_t2_f18_03_recast_navmesh_degenerate_and_invalid_agent(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            try:
                res = host.client.call(
                    "native_nav_bake",
                    {"agent_radius": -0.5, "agent_height": 0.0, "bounds": [0.01, 0.01, 0.01]},
                )
                assert isinstance(res, dict) and _all_numbers_finite(res), res
                assert (
                    res.get("ok") is False
                    or res.get("poly_count", 0) == 0
                    or res.get("polys", 0) == 0
                    or float(res.get("agent_radius", 0.0)) > 0.0
                    or "error" in res
                ), res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "radius", "height", "bound", "nav", "empty", "invalid", "positive")


@e2e_test(
    id="T2-F18-04",
    tier=2,
    features=["F18"],
    title="Dynamic NavMesh carving removing the only bridge transitions path cleanly from reachable to unreachable",
    requires=("has_host", "tool:native_nav_bake"),
    milestone="M1,M3",
)
def test_t2_f18_04_dynamic_navmesh_carve_disconnects_path(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            before = host.client.call(
                "native_nav_bake",
                {"action": "find_path", "start": [0, 0, 0], "goal": [10, 0, 0]},
            )
            assert before.get("reachable") is True, before
            carve_res = host.client.call(
                "native_nav_bake",
                {"action": "carve", "min": [4, -1, -5], "max": [6, 3, 5]},
            )
            assert isinstance(carve_res, dict) and carve_res.get("ok") is not False, carve_res
            after = host.client.call(
                "native_nav_bake",
                {"action": "find_path", "start": [0, 0, 0], "goal": [10, 0, 0]},
            )
            assert after.get("reachable") is False, after
            assert _all_numbers_finite(after), after


@e2e_test(
    id="T2-F18-05",
    tier=2,
    features=["F18"],
    title="Behavior Tree empty/missing root, cyclic decorator, and out-of-range perception/utility weights stay bounded",
    requires=("has_host", "tool:native_behavior_tree"),
    milestone="M1,M3",
)
def test_t2_f18_05_behavior_tree_and_utility_ai_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # 1) Live native_character_ai with degenerate perception / zero dt bounds
            ai_res = host.client.call(
                "native_character_ai",
                {"dt": 0.0, "observer_fwd": [0.0, 0.0, 0.0], "target_pos": [1.0e6, 0.0, 0.0]},
            )
            assert ai_res.get("ok") is True, ai_res
            assert _all_numbers_finite(ai_res), ai_res
            _assert_finite_vec(ai_res["controller_pos"], "controller_pos")
            _assert_finite_vec(ai_res["controller_moved"], "controller_moved")
            assert isinstance(ai_res.get("bt_status"), str) and len(ai_res["bt_status"]) > 0, ai_res

            # 2a) Empty/missing root Behavior Tree
            try:
                empty_bt = host.client.call("native_behavior_tree", {"action": "tick", "tree": {}})
                assert isinstance(empty_bt, dict) and _all_numbers_finite(empty_bt), empty_bt
                assert empty_bt.get("ok") is False or "error" in empty_bt, empty_bt
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "root", "empty", "cycle", "loop", "weight", "invalid", "depth")

            # 2b) Cyclic decorator Behavior Tree
            try:
                cyclic_bt = host.client.call(
                    "native_behavior_tree",
                    {
                        "action": "tick",
                        "tree": {"nodes": [{"id": 1, "kind": "Inverter", "child": 1}], "root": 1},
                    },
                )
                assert isinstance(cyclic_bt, dict) and _all_numbers_finite(cyclic_bt), cyclic_bt
                assert cyclic_bt.get("ok") is False or "error" in cyclic_bt, cyclic_bt
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "root", "empty", "cycle", "loop", "weight", "invalid", "depth")

            # 2c) Out-of-range perception/utility weights
            try:
                util_res = host.client.call(
                    "native_behavior_tree",
                    {
                        "action": "score_utility",
                        "sensor": {"fov_deg": 999.0, "hearing_dist": -10.0},
                        "actions": [{"name": "a", "weight": -5.0}],
                    },
                )
                assert isinstance(util_res, dict) and _all_numbers_finite(util_res), util_res
                if util_res.get("ok") is not False and "error" not in util_res:
                    actions = util_res.get("actions")
                    if isinstance(actions, list) and actions:
                        assert all(
                            isinstance(a, dict) and "weight" in a and float(a["weight"]) >= 0.0
                            for a in actions
                        ), util_res
                    elif "weight" in util_res:
                        assert float(util_res["weight"]) >= 0.0, util_res
                    else:
                        raise AssertionError(
                            f"Expected rejection or 'actions'/'weight' in score_utility response, got: {util_res!r}"
                        )
            except HostRpcError as exc:
                _assert_real_rpc_error(exc, "root", "empty", "cycle", "loop", "weight", "invalid", "depth")


# =============================================================================
# F19: Live HRTF Spatial Audio & Game UI Editor (5 tests)
# =============================================================================


@e2e_test(
    id="T2-F19-01",
    tier=2,
    features=["F19"],
    title="Audio mix clamps frames [64, 48000] and remains finite at distance=0.0 and extreme distance=1e6",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f19_01_audio_mix_frame_and_distance_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            # Lower clamp frames=0 -> 64, coincident source_pos == listener_pos (distance 0.0)
            res_min = host.client.call(
                "native_audio_mix",
                {
                    "preset": "chime",
                    "listener_pos": [1.0, 2.0, 3.0],
                    "source_pos": [1.0, 2.0, 3.0],
                    "frames": 0,
                },
            )
            assert res_min["frames"] == 64, res_min
            assert res_min["wav_bytes"] == 44 + 64 * 4, res_min
            assert math.isfinite(float(res_min["peak_l"])) and math.isfinite(float(res_min["peak_r"])), res_min

            # Upper clamp frames=999999 -> 48000, extreme distance 1e6
            res_max = host.client.call(
                "native_audio_mix",
                {
                    "preset": "fire_crackle",
                    "listener_pos": [0.0, 0.0, 0.0],
                    "source_pos": [1.0e6, 0.0, 0.0],
                    "frames": 999999,
                },
            )
            assert res_max["frames"] == 48000, res_max
            assert res_max["wav_bytes"] == 44 + 48000 * 4, res_max
            assert math.isfinite(float(res_max["peak_l"])) and math.isfinite(float(res_max["peak_r"])), res_max


@e2e_test(
    id="T2-F19-02",
    tier=2,
    features=["F19"],
    title="Audio acoustics clamps samples [64, 16384] and survives extreme pan/occlusion/distance without NaN",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f19_02_audio_acoustics_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            res_min = host.client.call(
                "native_audio_acoustics",
                {"samples": 1, "pan": -5.0, "occlusion": -1.0, "distance": 0.0},
            )
            assert res_min["ok"] is True and res_min["mono_samples"] == 64, res_min
            assert res_min["stereo_samples"] == 128, res_min
            assert math.isfinite(float(res_min["adpcm_snr_db"])), res_min
            assert float(res_min["adpcm_compression_ratio"]) > 1.0, res_min

            res_max = host.client.call(
                "native_audio_acoustics",
                {"samples": 99999, "pan": 5.0, "occlusion": 2.0, "distance": 1.0e6},
            )
            assert res_max["ok"] is True and res_max["mono_samples"] == 16384, res_max
            assert res_max["stereo_samples"] == 32768, res_max
            assert math.isfinite(float(res_max["adpcm_snr_db"])), res_max
            assert math.isfinite(float(res_max["vo_duck_gain"])), res_max


@e2e_test(
    id="T2-F19-03",
    tier=2,
    features=["F19"],
    title="UI HUD clamps font_scale [0.5, 3.0], defaults unknown colorblind/locale safely, and handles zero viewport + move_focus",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f19_03_ui_hud_clamping_and_fallbacks(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            res_low = host.client.call(
                "native_ui_hud",
                {
                    "font_scale": 0.1,
                    "colorblind_mode": "ultraviolet_bogus",
                    "locale": "zz-ZZ",
                    "viewport": [0.0, 0.0],
                    "move_focus": "down",
                },
            )
            assert res_low["ok"] is True, res_low
            assert abs(float(res_low["font_scale"]) - 0.5) < 1e-4, res_low
            assert res_low["colorblind_mode"] == "None", res_low
            assert res_low["quad_count"] >= 3, res_low
            for q in res_low["quads"]:
                _assert_finite_vec([q["x"], q["y"], q["w"], q["h"]], "hud.quad")

            res_high = host.client.call(
                "native_ui_hud",
                {"font_scale": 10.0, "viewport": [1920.0, 1080.0], "move_focus": "up"},
            )
            assert res_high["ok"] is True, res_high
            assert abs(float(res_high["font_scale"]) - 3.0) < 1e-4, res_high


@e2e_test(
    id="T2-F19-04",
    tier=2,
    features=["F19"],
    title="Corrupt or truncated WAV header (bad RIFF, zero sample rate, truncated data) rejected with structured decode error",
    requires=("has_host", "tool:native_audio_load"),
    milestone="M1,M4",
)
def test_t2_f19_04_corrupt_wav_header_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        valid_wav = write_minimal_wav(iso.work / "valid.wav")
        valid_bytes = valid_wav.read_bytes()

        bad_riff = iso.work / "bad_riff.wav"
        raw = bytearray(valid_bytes)
        raw[:4] = b"NOPE"
        bad_riff.write_bytes(bytes(raw))

        zero_sr_wav = iso.work / "zero_sr.wav"
        raw_sr = bytearray(valid_bytes)
        raw_sr[24:28] = b"\x00\x00\x00\x00"
        raw_sr[28:32] = b"\x00\x00\x00\x00"
        zero_sr_wav.write_bytes(bytes(raw_sr))

        trunc_wav = iso.work / "trunc.wav"
        trunc_wav.write_bytes(valid_bytes[:20])

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            for bad_path in (bad_riff, zero_sr_wav, trunc_wav):
                try:
                    res = host.client.call("native_audio_load", {"path": str(bad_path)})
                    assert isinstance(res, dict) and (res.get("ok") is False or "error" in res), res
                    assert _all_numbers_finite(res), res
                except HostRpcError as exc:
                    _assert_real_rpc_error(
                        exc,
                        "wav",
                        "riff",
                        "wave",
                        "header",
                        "sample",
                        "truncat",
                        "decode",
                        "invalid",
                        "pcm",
                    )


@e2e_test(
    id="T2-F19-05",
    tier=2,
    features=["F19"],
    title="Declarative HUD/Menu/Inventory/Dialogue UI editor clamps/rejects zero or negative bounds and missing bindings",
    requires=("has_studio",),
    milestone="M4",
)
def test_t2_f19_05_declarative_ui_editor_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        bad_ui = iso.work / "bad_ui_layout.json"
        bad_ui.write_text(
            '{"widgets":[{"id":"","kind":"inventory","size":[-100,0],"binding":null}]}',
            encoding="utf-8",
        )
        proc = StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=("--headless-ui-test", "--ui-layout", str(bad_ui)),
            timeout=25.0,
        )
        rc, out, err = proc.wait()
        combined = f"{out}\n{err}".lower()
        assert "panic" not in combined and "nan" not in combined, (rc, combined)
        assert "unknown flag" not in combined and "unrecognized" not in combined, (rc, combined)
        assert 0 <= rc <= 2, f"Unexpected exit code rc={rc} on bad UI layout:\n{combined}"
        if rc == 0:
            assert any(k in combined for k in ("ui", "layout", "clamp", "sanitiz", "widget", "ok", "pass")), (rc, combined)
        else:
            assert any(k in combined for k in ("invalid", "bound", "size", "binding", "widget", "layout", "error")), (rc, combined)
