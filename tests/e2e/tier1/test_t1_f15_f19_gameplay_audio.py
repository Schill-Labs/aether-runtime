"""Tier 1 Happy-Path E2E tests for Features F15–F19 (Gameplay, Animation, Scripting, Nav/AI, Audio/UI)."""

from __future__ import annotations

import math
import time
from typing import Any, Sequence

from lib.clients import HostProcess, HostRpcError, StudioProcess
from lib.registry import E2EContext, SkipPendingImpl, e2e_test


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _assert_finite_vec3(vec: Any, label: str = "vec3") -> list[float]:
    assert isinstance(vec, Sequence) and not isinstance(vec, (str, bytes)), f"{label}: expected sequence, got {vec!r}"
    assert len(vec) == 3, f"{label}: expected length 3, got {len(vec)}"
    out = [float(x) for x in vec]
    assert all(math.isfinite(x) for x in out), f"{label}: non-finite values in {out!r}"
    return out


def _dist3(a: Sequence[float], b: Sequence[float]) -> float:
    return math.sqrt(sum((float(x) - float(y)) ** 2 for x, y in zip(a, b)))


def _tool_names_from_host(host: HostProcess, ctx: E2EContext | None = None) -> set[str]:
    assert host.client is not None
    payload = host.client.tools_json()
    tools = payload.get("tools", []) if isinstance(payload, dict) else []
    names: set[str] = set(ctx.caps.tools) if ctx is not None else set()
    for item in tools:
        if isinstance(item, dict) and isinstance(item.get("name"), str):
            names.add(item["name"])
    return names


# ===========================================================================
# F15: Character Controller, BVH Physics & Playable PIE (6 tests)
# ===========================================================================


@e2e_test(
    id="T1_F15_01",
    tier=1,
    features=["F15"],
    title="Rigid-body physics drop, contact settling, and analytical raycast",
    requires=("has_host",),
)
def test_t1_f15_01_physics_drop_and_raycast(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f15_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            step_res = host.client.call(
                "native_physics_step",
                {
                    "reset": True,
                    "spawn_bodies": [
                        {"position": [0.0, 3.0, 0.0], "mass": 1.0, "radius": 0.5},
                    ],
                    "dt": 1.0 / 60.0,
                    "steps": 120,
                },
            )
            assert step_res["steps"] == 120
            assert step_res["body_count"] >= 2
            assert step_res["contacts"] >= 1, f"expected ground contact, got {step_res!r}"

            sphere = next((b for b in step_res["bodies"] if b["id"] != 0), None)
            assert sphere is not None, f"missing dynamic sphere body in {step_res['bodies']!r}"
            pos = _assert_finite_vec3(sphere["position"], "sphere.position")
            assert 0.35 <= pos[1] <= 0.75, f"expected sphere settled near radius 0.5, got y={pos[1]}"

            hit = host.client.call(
                "native_raycast",
                {"origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 100.0},
            )
            assert hit["hit"] is True, f"expected raycast hit, got {hit!r}"
            assert hit["distance"] > 0.0
            hit_pt = _assert_finite_vec3(hit["point"], "hit.point")
            hit_n = _assert_finite_vec3(hit["normal"], "hit.normal")
            assert hit_pt[1] >= 0.0
            assert hit_n[1] > 0.9, f"expected upward surface normal, got {hit_n!r}"


@e2e_test(
    id="T1_F15_02",
    tier=1,
    features=["F15"],
    title="Advanced physics: ragdoll joints, 4-wheel vehicle, CCD sweep, and fracture",
    requires=("has_host",),
)
def test_t1_f15_02_physics_advanced_subsystems(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f15_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_physics_advanced",
                {
                    "dt": 1.0 / 60.0,
                    "steps": 20,
                    "throttle": 0.8,
                    "steer_angle": 0.15,
                    "brake": 0.0,
                    "ccd_start": [0.0, 5.0, 0.0],
                    "ccd_end": [0.0, -5.0, 0.0],
                    "ccd_radius": 0.25,
                    "shard_count": 8,
                    "seed": 1337,
                },
            )
            assert res["ok"] is True
            assert res["steps"] == 20
            assert res["joint_bodies"] >= 3
            for idx, jp in enumerate(res["joint_positions"]):
                _assert_finite_vec3(jp, f"joint_positions[{idx}]")
            assert res["vehicle_grounded_wheels"] >= 2
            assert res["vehicle_speed_mps"] > 0.0
            _assert_finite_vec3(res["vehicle_pos"], "vehicle_pos")
            toi = res["ccd_toi"]
            assert isinstance(toi, (int, float)) and 0.0 <= float(toi) <= 1.0, f"unexpected ccd_toi={toi!r}"
            assert res["fracture_shards"] == 8
            _assert_finite_vec3(res["fracture_first_vel"], "fracture_first_vel")


@e2e_test(
    id="T1_F15_03",
    tier=1,
    features=["F15"],
    title="Swept-capsule character controller move-and-slide traversal",
    requires=("has_host",),
)
def test_t1_f15_03_character_controller_move_and_slide(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f15_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            first = host.client.call(
                "native_character_ai",
                {"dt": 0.016, "speed": 2.0, "desired_move": [1.0, -0.1, -0.5]},
            )
            assert first["ok"] is True
            p0 = _assert_finite_vec3(first["controller_pos"], "controller_pos[0]")
            m0 = _assert_finite_vec3(first["controller_moved"], "controller_moved[0]")
            assert math.hypot(m0[0], m0[2]) > 0.0, f"expected horizontal movement, got {m0!r}"

            last = first
            for _ in range(10):
                last = host.client.call(
                    "native_character_ai",
                    {"dt": 0.016, "speed": 2.0, "desired_move": [1.0, -0.1, -0.5]},
                )
            p1 = _assert_finite_vec3(last["controller_pos"], "controller_pos[10]")
            assert _dist3(p0, p1) > 0.05, f"character controller did not advance: {p0!r} -> {p1!r}"


@e2e_test(
    id="T1_F15_04",
    tier=1,
    features=["F15"],
    title="Headless playable PIE loop: boot, possess, inject input, step, and win",
    requires=("has_host",),
)
def test_t1_f15_04_headless_playable_loop(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f15_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            boot = host.client.call("boot_playable", {"goal": "orb rush"})
            assert boot["ok"] is True
            assert boot["playable"] is True
            assert boot["entity_count"] > 0
            assert isinstance(boot["world_hash"], str) and len(boot["world_hash"]) > 0

            loaded = host.client.call("load_scene", {"name": "agent_demo"})
            assert loaded is not None
            h_before = host.client.call("world_hash", {})["hash"]

            cm = host.client.call("set_control_mode", {"mode": "character"})
            assert cm["mode"] == "character"
            ik = host.client.call("inject_key", {"code": "KeyW", "down": True})
            assert ik["code"] == "KeyW" and ik["down"] is True
            step = host.client.call("sim_step", {"seconds": 0.5})
            assert step["elapsed"] > 0.0
            h_after = host.client.call("world_hash", {})["hash"]
            assert h_after != h_before, "expected world_hash to advance during character drive"

            win = host.client.call("plan_play", {"s": "demo"})
            assert win["w"] == 1, f"expected plan_play to reach goal (w=1), got {win!r}"
            assert win["n"] > 0 and isinstance(win["h"], str) and len(win["h"]) > 0


@e2e_test(
    id="T1_F15_05",
    tier=1,
    features=["F15"],
    title="Tactical shooter ballistics and survival building/vitals subsystems",
    requires=("has_host",),
)
def test_t1_f15_05_shooter_and_survival_subsystems(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f15_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            fired = host.client.call(
                "native_fire_weapon",
                {"muzzle_pos": [0.0, 1.5, 0.0], "aim_dir": [0.0, 0.0, -1.0], "rounds": 2},
            )
            assert fired["ok"] is True
            assert fired["rounds_fired"] == 2
            assert len(fired["fired_projectile_ids"]) == 2
            assert fired["ammo_in_mag"] == 28

            stepped = host.client.call(
                "native_shooter_step",
                {"dt_s": 0.016, "steps": 5, "ads": True, "player_pos": [0.0, 0.0, 0.0]},
            )
            assert stepped["ok"] is True
            assert stepped["ads_blend"] > 0.0
            assert stepped["ammo_in_mag"] == 28

            placed = host.client.call(
                "native_survival_build",
                {"action": "place", "cell": [0, 1, 0], "kind": "wall", "tier": "wood"},
            )
            assert placed["ok"] is True
            assert placed["stability"] > 0.0
            assert placed["total_pieces"] >= 2

            delta = host.client.call(
                "native_survival_build",
                {"action": "chunk_delta", "cell": [0, 0, 0]},
            )
            assert delta["ok"] is True
            assert delta["roundtrip_ok"] is True
            assert delta["bytes"] > 0

            surv = host.client.call(
                "native_survival_step",
                {"dt_s": 1.0, "steps": 5, "player_pos": [2.0, 0.0, 2.0]},
            )
            assert surv["ok"] is True
            assert surv["vitals"]["health"] > 0.0
            assert surv["chunk_delta_bytes"] > 0


@e2e_test(
    id="T1_F15_06",
    tier=1,
    features=["F15"],
    title="Interactive native desktop editor PIE session with input",
    requires=("has_studio",),
    milestone="M4",
)
def test_t1_f15_06_native_studio_pie_session(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f15_06_") as iso:
        with StudioProcess(ctx.binaries.aether_studio, iso, args=["--help"]) as help_proc:
            rc, out, err = help_proc.wait()
            help_text = (out + "\n" + err).lower()
            if "--pie" not in help_text and "--smoke-test" not in help_text:
                raise SkipPendingImpl("M4 pending: aether-studio.exe does not yet expose PIE smoke test CLI")
            args = ["--smoke-test", "--pie"] if "--pie" in help_text else ["--smoke-test"]

        with StudioProcess(ctx.binaries.aether_studio, iso, args=args) as studio:
            rc, out, err = studio.wait()
            assert rc == 0, f"aether-studio PIE smoke failed (rc={rc}):\n{out}\n{err}"


# ===========================================================================
# F16: AAA Animation Runtime (6 tests)
# ===========================================================================


@e2e_test(
    id="T1_F16_01",
    tier=1,
    features=["F16"],
    title="AAA rig preset loading, keyframe authoring, AnimNotify, and evaluation",
    requires=("has_host",),
)
def test_t1_f16_01_anim_editor_keyframes_and_notifies(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f16_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            loaded = host.client.call("native_anim_editor", {"action": "load_preset", "preset": "biped_shooter"})
            assert loaded["ok"] is True
            assert loaded["preset"] == "biped_shooter"
            assert loaded["bone_count"] >= 20

            created = host.client.call(
                "native_anim_editor",
                {"action": "create_clip", "name": "TestSwing", "duration": 1.0},
            )
            assert created["ok"] is True
            assert any(c["name"] == "TestSwing" for c in created["clips"])

            kf = host.client.call(
                "native_anim_editor",
                {
                    "action": "set_keyframe",
                    "clip": "TestSwing",
                    "bone": "RightHand",
                    "time": 0.4,
                    "rot_deg": [45.0, 15.0, 0.0],
                    "interp": "cubic",
                },
            )
            assert kf["ok"] is True

            notify = host.client.call(
                "native_anim_editor",
                {
                    "action": "add_notify",
                    "clip": "TestSwing",
                    "time": 0.4,
                    "event": "swing_hit",
                    "payload": "blade",
                },
            )
            assert notify["ok"] is True
            assert notify["notify_id"] >= 1

            host.client.call(
                "native_anim_editor",
                {"action": "add_state", "name": "Swing", "clip": "TestSwing", "looping": False},
            )
            host.client.call(
                "native_anim_editor",
                {
                    "action": "add_transition",
                    "from": "Locomotion",
                    "to": "Swing",
                    "param": "swing",
                    "op": "gt",
                    "threshold": 0.5,
                    "duration_s": 0.0,
                },
            )
            host.client.call("native_anim_editor", {"action": "set_param", "name": "swing", "value": 1.0})
            insp = host.client.call("native_anim_editor", {"action": "inspect"})
            assert insp["active_clip"] == "TestSwing"
            assert any(row["bone"] == "RightHand" for row in insp["keyframes"])

            ev = host.client.call(
                "native_anim_editor",
                {"action": "evaluate", "clip": "TestSwing", "time_s": 0.41, "dt_s": 0.05},
            )
            assert ev["ok"] is True
            assert ev["active_state"] == "Swing"
            assert len(ev["joints"]) == loaded["bone_count"]
            for j in ev["joints"]:
                _assert_finite_vec3(j["world_pos"], f"joint.{j['name']}.world_pos")
            fired_events = [n["event"] for n in ev["fired_notifies"]]
            assert "swing_hit" in fired_events, f"expected swing_hit notify to fire, got {ev['fired_notifies']!r}"


@e2e_test(
    id="T1_F16_02",
    tier=1,
    features=["F16"],
    title="2D locomotion blend space weights and state machine transitions",
    requires=("has_host",),
)
def test_t1_f16_02_blendspace_and_state_machine_transitions(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f16_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            hero = host.client.call("native_anim_editor", {"action": "load_preset", "preset": "action_rpg_hero"})
            assert hero["ok"] is True
            assert hero["active_state"] == "Locomotion"

            ev_loco = host.client.call(
                "native_anim_editor",
                {"action": "set_param", "params": {"speed": 6.0, "strafe": 0.0}},
            )
            assert ev_loco["ok"] is True
            weights = [float(b["weight"]) for b in ev_loco["blend_weights"]]
            assert len(weights) >= 2
            assert abs(sum(weights) - 1.0) < 1e-3, f"blend weights do not sum to 1.0: {ev_loco['blend_weights']!r}"
            dominant = max(ev_loco["blend_weights"], key=lambda b: float(b["weight"]))
            assert dominant["clip"] in ("Jog", "Sprint"), f"unexpected dominant clip at speed=6.0: {dominant!r}"

            ev_atk = host.client.call(
                "native_anim_editor",
                {"action": "set_param", "params": {"attack": 1.0}},
            )
            assert ev_atk["active_state"] == "LightAttack", f"expected transition to LightAttack, got {ev_atk!r}"


@e2e_test(
    id="T1_F16_03",
    tier=1,
    features=["F16"],
    title="52 ARKit FACS blendshapes and phoneme lip-sync evaluation",
    requires=("has_host",),
)
def test_t1_f16_03_facs_blendshapes_and_lip_sync(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f16_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            facs_ev = host.client.call(
                "native_anim_editor",
                {
                    "action": "set_facs",
                    "weights": {"jawOpen": 0.85, "eyeBlinkLeft": 0.4, "mouthSmileLeft": 0.65},
                },
            )
            assert facs_ev["ok"] is True
            facs_map = {item["channel"]: float(item["weight"]) for item in facs_ev["active_facs"]}
            assert abs(facs_map["jawOpen"] - 0.85) < 1e-3
            assert abs(facs_map["eyeBlinkLeft"] - 0.4) < 1e-3
            assert abs(facs_map["mouthSmileLeft"] - 0.65) < 1e-3

            cai = host.client.call(
                "native_character_ai",
                {
                    "dt": 0.016,
                    "speed": 1.5,
                    "facs": {"eyeBlinkLeft": 0.6, "browInnerUp": 0.5},
                    "phonemes": [
                        {"time": 0.0, "phoneme": "a"},
                        {"time": 0.12, "phoneme": "o"},
                    ],
                    "lip_sync_time": 0.05,
                },
            )
            assert cai["ok"] is True
            assert cai["active_facs_channels"] >= 2


@e2e_test(
    id="T1_F16_04",
    tier=1,
    features=["F16"],
    title="Two-bone analytical IK and Verlet secondary hair/cloth motion",
    requires=("has_host",),
)
def test_t1_f16_04_two_bone_ik_and_verlet_motion(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f16_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            target = [0.3, 0.8, 0.4]
            res = host.client.call(
                "native_solve_ik_and_motion",
                {
                    "root": [0.0, 1.8, 0.0],
                    "target": target,
                    "pole": [0.0, 1.0, 2.0],
                    "upper_len": 0.9,
                    "lower_len": 0.9,
                },
            )
            assert res["reached"] is True, f"expected reachable IK target, got {res!r}"
            end_pos = _assert_finite_vec3(res["end_pos"], "end_pos")
            _assert_finite_vec3(res["mid_pos"], "mid_pos")
            _assert_finite_vec3(res["hair_tip_pos"], "hair_tip_pos")
            _assert_finite_vec3(res["wind_mps"], "wind_mps")
            assert _dist3(end_pos, target) < 0.02, f"IK end_pos {end_pos!r} missed target {target!r}"


@e2e_test(
    id="T1_F16_05",
    tier=1,
    features=["F16"],
    title="Cross-rig Mixamo retargeting and agent clip-graph blending",
    requires=("has_host",),
)
def test_t1_f16_05_retargeting_and_clip_graph_blend(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f16_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call("native_anim_editor", {"action": "load_preset", "preset": "biped_shooter"})
            retarget = host.client.call(
                "native_anim_editor",
                {
                    "action": "retarget",
                    "source_bones": [
                        "mixamorig:Hips",
                        "mixamorig:Spine",
                        "mixamorig:Head",
                        "mixamorig:LeftArm",
                        "mixamorig:RightUpLeg",
                    ],
                },
            )
            assert retarget["ok"] is True
            assert retarget["source_rig_detected"] == "Mixamo"
            assert retarget["mapped_count"] >= 5
            assert retarget["confidence"] > 0.8

            spawned = host.client.call("spawn", {"kind": "orb", "x": 0.0, "y": 0.0, "z": 0.0})
            eid = int(spawned["id"])
            recipe = host.client.call("clip_recipe", {"id": eid, "recipe": "loco"})
            assert recipe["ok"] is True

            defined = host.client.call(
                "clip_graph_define",
                {
                    "id": eid,
                    "nodes": [
                        {"name": "Idle", "clip": "idle"},
                        {"name": "Move", "blend": {"a": "walk", "b": "run", "param": "speed"}},
                    ],
                    "edges": [
                        {"from": "Idle", "to": "Move", "fade": 0.15, "when_param": "speed", "when_gte": 0.2},
                    ],
                },
            )
            assert defined["ok"] is True
            blended = host.client.call("clip_blend", {"id": eid, "param": "speed", "value": 0.8})
            assert blended["ok"] is True
            played = host.client.call("clip_play", {"id": eid, "node": "Move", "blend": 0.5})
            assert played["ok"] is True


@e2e_test(
    id="T1_F16_06",
    tier=1,
    features=["F16"],
    title="Motion Matching database query and root motion extraction via host",
    requires=("has_host",),
    milestone="M3",
)
def test_t1_f16_06_motion_matching_and_root_motion(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f16_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools = _tool_names_from_host(host, ctx)
            if "native_motion_matching" not in tools and "motion_match" not in tools:
                try:
                    mm = host.client.call(
                        "native_anim_editor",
                        {"action": "motion_match", "desired_velocity": [0.0, 0.0, 3.5]},
                    )
                except HostRpcError as exc:
                    if "unknown native_anim_editor action" in str(exc):
                        raise SkipPendingImpl("M3 pending: Motion Matching & Root Motion not yet exposed in aether-host") from exc
                    raise
            else:
                tool_name = "native_motion_matching" if "native_motion_matching" in tools else "motion_match"
                mm = host.client.call(tool_name, {"desired_velocity": [0.0, 0.0, 3.5]})
            assert mm["ok"] is True
            assert mm.get("best_cost", 1.0) >= 0.0


# ===========================================================================
# F17: Bidirectional Blueprints <-> Code (<100ms Hot-Reload) (5 tests)
# ===========================================================================


@e2e_test(
    id="T1_F17_01",
    tier=1,
    features=["F17"],
    title="Inspect and tick starter Blueprint logic graph",
    requires=("has_host",),
)
def test_t1_f17_01_blueprint_inspect_and_tick(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f17_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            insp = host.client.call("native_blueprint_graph", {"action": "inspect"})
            assert insp["ok"] is True
            assert insp["node_count"] >= 3
            assert insp["edge_count"] >= 2

            tick = host.client.call(
                "native_blueprint_graph",
                {"action": "tick", "event": "tick", "condition": True, "dt": 0.016, "vars": {"hp": 100.0}},
            )
            assert tick["ok"] is True
            assert tick["executed_nodes"] >= 1


@e2e_test(
    id="T1_F17_02",
    tier=1,
    features=["F17"],
    title="Author and connect custom Blueprint nodes with event emission",
    requires=("has_host",),
)
def test_t1_f17_02_blueprint_add_node_and_connect(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f17_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            added = host.client.call(
                "native_blueprint_graph",
                {"action": "add_node", "kind": "emit_event", "params": {"event": "custom_quest_step"}},
            )
            assert added["ok"] is True
            assert added["node_count"] >= 4
            new_id = int(added["nodes"][-1]["id"])

            connected = host.client.call(
                "native_blueprint_graph",
                {"action": "connect", "from": 3, "to": new_id},
            )
            assert connected["ok"] is True
            assert connected["edge_count"] >= 3

            ticked = host.client.call(
                "native_blueprint_graph",
                {"action": "tick", "event": "tick", "condition": True, "dt": 0.016},
            )
            assert ticked["ok"] is True
            assert "custom_quest_step" in ticked["events"], f"expected custom_quest_step in {ticked['events']!r}"


@e2e_test(
    id="T1_F17_03",
    tier=1,
    features=["F17"],
    title="Sub-100ms live Blueprint hot-reload and immediate execution",
    requires=("has_host",),
)
def test_t1_f17_03_blueprint_sub_100ms_hot_reload(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f17_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            added = host.client.call(
                "native_blueprint_graph",
                {"action": "add_node", "kind": "play_sound", "params": {"preset": "chime"}},
            )
            node_id = int(added["nodes"][-1]["id"])
            host.client.call("native_blueprint_graph", {"action": "connect", "from": 3, "to": node_id})

            t0 = time.perf_counter()
            hr = host.client.call(
                "native_blueprint_graph",
                {
                    "action": "hot_reload_and_tick",
                    "node_id": node_id,
                    "kind": "emit_event",
                    "params": {"event": "hot_reloaded_event"},
                    "event": "tick",
                    "condition": True,
                },
            )
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            assert hr["ok"] is True
            assert hr["hot_reloaded"] is True
            assert "hot_reloaded_event" in hr["events"]
            assert elapsed_ms < 100.0, f"hot_reload_and_tick exceeded 100ms budget: {elapsed_ms:.2f}ms"


@e2e_test(
    id="T1_F17_04",
    tier=1,
    features=["F17"],
    title="Headless script load, live edit, list, and deterministic run",
    requires=("has_host",),
)
def test_t1_f17_04_script_load_edit_and_run(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f17_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            loaded = host.client.call(
                "script_load",
                {
                    "name": "patrol_seq",
                    "ops": [
                        {"tool": "spawn", "args": {"kind": "orb", "x": 1.0, "y": 0.0, "z": 1.0}},
                        {"tool": "set_material", "args": {"id": "$last", "material": "gold_emit"}},
                    ],
                },
            )
            assert loaded["ok"] is True and loaded["rev"] == 1

            listed = host.client.call("script_list", {})
            assert any(s["name"] == "patrol_seq" for s in listed["scripts"])

            run1 = host.client.call("script_run", {"name": "patrol_seq"})
            assert run1["ok"] is True
            assert run1["rev"] == 1
            assert run1["edit_run_ms"] < 100.0

            edited = host.client.call(
                "script_edit",
                {
                    "name": "patrol_seq",
                    "append": [
                        {"tool": "spawn", "args": {"kind": "crystal", "x": -2.0, "y": 0.0, "z": 2.0}},
                    ],
                },
            )
            assert edited["ok"] is True and edited["rev"] == 2 and edited["ops"] == 3

            run2 = host.client.call("script_run", {"name": "patrol_seq"})
            assert run2["ok"] is True
            assert run2["rev"] == 2
            assert run2["entity_count"] > run1["entity_count"]
            assert run2["world_hash"] != run1["world_hash"]


@e2e_test(
    id="T1_F17_05",
    tier=1,
    features=["F17"],
    title="Bidirectional Blueprint <-> clean script source & bytecode VM round-trip via host",
    requires=("has_host",),
    milestone="M3",
)
def test_t1_f17_05_bidirectional_blueprint_script_bytecode(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f17_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            try:
                src_res = host.client.call("native_blueprint_graph", {"action": "to_script_source"})
            except HostRpcError as exc:
                if "unknown native_blueprint_graph action" in str(exc):
                    raise SkipPendingImpl(
                        "M3 pending: bidirectional Blueprint <-> clean script bytecode VM not yet exposed via host"
                    ) from exc
                raise
            assert src_res["ok"] is True
            source = src_res.get("source", "")
            assert isinstance(source, str) and len(source.strip()) > 0

            rebuilt = host.client.call(
                "native_blueprint_graph",
                {"action": "from_script_source", "source": source},
            )
            assert rebuilt["ok"] is True
            assert rebuilt["node_count"] >= 3


# ===========================================================================
# F18: 3D Recast NavMesh & AI Systems (6 tests)
# ===========================================================================


@e2e_test(
    id="T1_F18_01",
    tier=1,
    features=["F18"],
    title="NavMesh build and shortest-path query",
    requires=("has_host",),
)
def test_t1_f18_01_navmesh_build_and_pathfind(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f18_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call("load_scene", {"name": "agent_demo"})
            nav = host.client.call("rebuild_nav", {})
            assert nav["navmesh_polys"] >= 1

            pf = host.client.call("pathfind", {"fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0})
            assert pf["length"] >= 2
            assert isinstance(pf["path"], list) and len(pf["path"]) >= 2

            nm = host.client.call("navmesh_path", {"fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0})
            assert nm["polys"] >= 1
            assert nm["length"] >= 2


@e2e_test(
    id="T1_F18_02",
    tier=1,
    features=["F18"],
    title="Path following and flow-field crowd steering",
    requires=("has_host",),
)
def test_t1_f18_02_path_follow_and_flow_field_steering(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f18_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call("load_scene", {"name": "agent_demo"})
            host.client.call("rebuild_nav", {})

            drone = host.client.call("spawn", {"kind": "drone", "x": -3.0, "y": 0.0, "z": -3.0})
            orb = host.client.call("spawn", {"kind": "orb", "x": -2.0, "y": 0.0, "z": -2.0})
            drone_id = int(drone["id"])
            orb_id = int(orb["id"])

            pfollow = host.client.call(
                "path_follow",
                {"id": drone_id, "fx": -3.0, "fz": -3.0, "tx": 3.0, "tz": 3.0, "speed": 4.0},
            )
            assert pfollow["ok"] is True and pfollow["length"] >= 2

            fbuild = host.client.call("flow_build", {"x": 3.0, "z": 3.0})
            assert fbuild["ok"] is True
            ffollow = host.client.call("flow_follow", {"ids": [orb_id], "speed": 3.5})
            assert ffollow["following"] >= 1

            h_before = host.client.call("world_hash", {})["hash"]
            step = host.client.call("sim_step", {"seconds": 0.5})
            assert step["path_followers"] >= 1
            stats = host.client.call("sim_stats", {})
            assert stats["flow_followers"] >= 1
            h_after = host.client.call("world_hash", {})["hash"]
            assert h_after != h_before, "expected crowd/path followers to advance entity positions"


@e2e_test(
    id="T1_F18_03",
    tier=1,
    features=["F18"],
    title="AI sight/hearing perception and BehaviorTree decision execution",
    requires=("has_host",),
)
def test_t1_f18_03_ai_perception_and_behavior_tree(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f18_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_character_ai",
                {
                    "dt": 0.016,
                    "observer_pos": [0.0, 0.0, 0.0],
                    "observer_fwd": [0.0, 0.0, -1.0],
                    "target_pos": [0.0, 0.0, -5.0],
                },
            )
            assert res["ok"] is True
            assert res["perceived_targets"] >= 1
            assert res["enemy_visible"] is True
            assert res["bt_status"] == "Success"
            assert isinstance(res["bt_actions"], list) and len(res["bt_actions"]) >= 1


@e2e_test(
    id="T1_F18_04",
    tier=1,
    features=["F18"],
    title="Human autonomy physiology, acoustic response, and shelter-seeking",
    requires=("has_host",),
)
def test_t1_f18_04_human_autonomy_physiology_and_shelter(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f18_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_human_ai_step",
                {
                    "dt_s": 0.1,
                    "steps": 10,
                    "weather_rain": 0.9,
                    "ambient_temp_c": 2.0,
                    "sound_pos": [1.0, 0.0, -1.0],
                    "sound_kind": "gunshot",
                },
            )
            assert res["ok"] is True
            assert res["sim_time_s"] > 0.0
            assert len(res["agents"]) >= 1
            for agent in res["agents"]:
                assert isinstance(agent["behavior"], str) and len(agent["behavior"]) > 0
                assert agent["heart_rate_bpm"] > 40.0
                assert agent["shiver_intensity"] >= 0.0
                _assert_finite_vec3(agent["position"], f"agent.{agent['id']}.position")
            assert isinstance(res["callouts"], list)


@e2e_test(
    id="T1_F18_05",
    tier=1,
    features=["F18"],
    title="Tactical squad suppression and grenade evasion reaction",
    requires=("has_host",),
)
def test_t1_f18_05_tactical_squad_grenade_reaction(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f18_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_shooter_step",
                {
                    "dt_s": 0.016,
                    "steps": 5,
                    "grenade_pos": [2.0, 0.0, -2.0],
                    "grenade_radius": 7.5,
                },
            )
            assert res["ok"] is True
            assert len(res["squad"]) >= 1
            for member in res["squad"]:
                _assert_finite_vec3(member["position"], f"squad.{member['id']}.position")
                assert isinstance(member["order"], str) and len(member["order"]) > 0
                assert isinstance(member["crouch"], (int, float)) and 0.0 <= float(member["crouch"]) <= 1.0
                assert isinstance(member["suppression"], (int, float))


@e2e_test(
    id="T1_F18_06",
    tier=1,
    features=["F18"],
    title="3D multi-layer Recast NavMesh generation and dynamic obstacle carving",
    requires=("has_host",),
    milestone="M1",
)
def test_t1_f18_06_recast_3d_navmesh_and_carving(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f18_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools = _tool_names_from_host(host, ctx)
            if "native_navmesh_carve" in tools:
                carve_tool = "native_navmesh_carve"
            elif "carve_nav" in tools:
                carve_tool = "carve_nav"
            else:
                raise SkipPendingImpl(
                    "M1/M3 pending: 3D multi-layer Recast NavMesh & dynamic carving not yet exposed in aether-host"
                )
            carved = host.client.call(carve_tool, {"min": [-1.0, 0.0, -1.0], "max": [1.0, 2.0, 1.0]})
            assert carved["ok"] is True


# ===========================================================================
# F19: Live HRTF Spatial Audio & Game UI Editor (6 tests)
# ===========================================================================


@e2e_test(
    id="T1_F19_01",
    tier=1,
    features=["F19"],
    title="3D spatial SFX synthesis, Doppler stereo panning, and RIFF/WAV encoding",
    requires=("has_host",),
)
def test_t1_f19_01_spatial_audio_mix_and_wav(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f19_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_audio_mix",
                {
                    "preset": "chime",
                    "source_pos": [3.0, 0.0, -1.0],
                    "listener_pos": [0.0, 0.0, 0.0],
                    "frames": 1024,
                },
            )
            assert res["frames"] == 1024
            assert res["sample_rate"] >= 22050
            assert res["active_sources"] >= 1
            assert res["peak_r"] > res["peak_l"] > 0.0, f"expected right-panned audio, got {res!r}"
            assert res["wav_bytes"] > 44


@e2e_test(
    id="T1_F19_02",
    tier=1,
    features=["F19"],
    title="HRTF binaural ITD/ILD, ReverbZone occlusion, VO ducking, and 4:1 IMA-ADPCM",
    requires=("has_host",),
)
def test_t1_f19_02_hrtf_acoustics_ducking_and_adpcm(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f19_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_audio_acoustics",
                {
                    "samples": 1024,
                    "pan": 0.6,
                    "distance": 4.0,
                    "occlusion": 0.25,
                    "source_pos": [3.0, 1.5, -2.0],
                },
            )
            assert res["ok"] is True
            assert res["mono_samples"] == 1024
            assert res["stereo_samples"] == 2048
            assert res["reverb_zones"] >= 1
            assert 0.0 < res["vo_duck_gain"] < 1.0, f"expected active VO ducking, got {res['vo_duck_gain']!r}"
            assert res["adpcm_compression_ratio"] >= 3.8
            assert res["adpcm_snr_db"] > 20.0


@e2e_test(
    id="T1_F19_03",
    tier=1,
    features=["F19"],
    title="Anchored HUD layout and gamepad directional focus navigation",
    requires=("has_host",),
)
def test_t1_f19_03_hud_layout_and_focus_navigation(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f19_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            added = host.client.call(
                "native_ui_hud",
                {
                    "add_node": {"kind": "button", "text": "hud.play", "focusable": True},
                    "viewport": [1280, 720],
                },
            )
            assert added["ok"] is True
            assert added["quad_count"] >= 4

            nav = host.client.call(
                "native_ui_hud",
                {"move_focus": "down", "viewport": [1280, 720]},
            )
            assert nav["ok"] is True
            assert nav["focused_id"] is not None
            assert any(q["focused"] is True for q in nav["quads"])
            for q in nav["quads"]:
                assert 0.0 <= q["x"] <= 1280.0 and 0.0 <= q["y"] <= 720.0, f"quad out of bounds: {q!r}"


@e2e_test(
    id="T1_F19_04",
    tier=1,
    features=["F19"],
    title="UI localization, font scaling, and colorblind accessibility filters",
    requires=("has_host",),
)
def test_t1_f19_04_hud_localization_and_colorblind_filter(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f19_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            en_hud = host.client.call("native_ui_hud", {"locale": "en", "colorblind_mode": "none", "font_scale": 1.0})
            en_texts = [q["text"] for q in en_hud["quads"] if q.get("text")]
            assert "Aether Engine" in en_texts

            es_hud = host.client.call(
                "native_ui_hud",
                {"locale": "es", "colorblind_mode": "deuteranopia", "font_scale": 1.5},
            )
            assert es_hud["ok"] is True
            assert es_hud["colorblind_mode"] == "Deuteranopia"
            assert abs(float(es_hud["font_scale"]) - 1.5) < 1e-4
            es_texts = [q["text"] for q in es_hud["quads"] if q.get("text")]
            assert "Motor Aether" in es_texts, f"expected Spanish title in {es_texts!r}"


@e2e_test(
    id="T1_F19_05",
    tier=1,
    features=["F19"],
    title="Headless agent audio bus and HUD data-binding composition",
    requires=("has_host",),
)
def test_t1_f19_05_agent_sound_op_and_hud_bind(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f19_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            snd = host.client.call(
                "sound_op",
                {"cue": "chime", "bus": "sfx", "gain": 0.8, "x": 2.0, "y": 0.0, "z": -1.0},
            )
            assert snd["ok"] is True
            assert snd["cue"] == "chime"
            assert snd["bus"] == "sfx"
            assert snd["cues_total"] >= 1

            hud = host.client.call(
                "hud_op",
                {"widget": "health", "value": 0.85, "visible": True, "anchor": "top_left"},
            )
            assert hud["ok"] is True
            assert hud["widget"] == "health"
            assert hud["widgets_total"] >= 1

            bound = host.client.call(
                "hud_bind",
                {
                    "id": "player_hud",
                    "bindings": [
                        {"widget": "health", "path": "player.hp"},
                        {"widget": "score", "path": "player.score"},
                    ],
                },
            )
            assert bound["ok"] is True
            assert bound["binding_count"] == 2
            assert isinstance(bound["hud_bind_hash"], str) and len(bound["hud_bind_hash"]) > 0


@e2e_test(
    id="T1_F19_06",
    tier=1,
    features=["F19"],
    title="Live OS WASAPI spatial audio device and Studio Menu/UI editor",
    requires=("has_host",),
    milestone="M1",
)
def test_t1_f19_06_live_wasapi_audio_and_studio_ui_editor(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_f19_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools = _tool_names_from_host(host, ctx)
            if "native_audio_device" in tools:
                audio_tool = "native_audio_device"
            elif "audio_device" in tools:
                audio_tool = "audio_device"
            else:
                audio_tool = None

            if audio_tool is None or not ctx.caps.has_studio:
                raise SkipPendingImpl(
                    "M1/M4 pending: live OS WASAPI audio device and Studio UI editor not yet implemented"
                )
            dev = host.client.call(audio_tool, {"action": "status"})
            assert dev["ok"] is True
            with StudioProcess(ctx.binaries.aether_studio, iso, args=["--smoke-test"]) as studio:
                rc, out, err = studio.wait()
                assert rc == 0, f"aether-studio UI editor smoke failed (rc={rc}):\n{out}\n{err}"
