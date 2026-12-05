"""Unit and live-host integration tests for the Brief-to-Playable benchmark.

Python 3.12 stdlib `unittest` only. Proves:
1. Every brief's win_playtest (and Brief 01 guard_playtest) reaches its targets
   with margin on paper using exact `crates/aether-agent/src/play.rs` 8.0 m/s kinematics.
2. Every checker invariant and every cheat driver is rejected on its own merits
   on a hydrated `FakePlaytestBackend` (independent of today's ToolRuntime==0 bug).
3. `observe` >64 entity cap is handled via tag-based queries and true total count.
4. Null driver fails all five briefs, Brief 01 is deterministic across HTTP/MCP,
   allowlist proxy confines calls and records perf_counter/byte/GET/refused metrics,
   and upstream host port + specs are hidden from drivers.
"""

from __future__ import annotations

import json
import math
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

from bench.b2p.checker import evaluate_scene, sha256_file
from bench.b2p.host_client import repo_root, resolve_host_binary, sanitize_obj_for_repo, sanitize_text_for_repo
from bench.b2p.mcp_proxy import handle_message as mcp_handle_message
from bench.b2p.playtest_backend import (
    PLAYTEST_FIXED_DT,
    CaptureResult,
    CurrentHostBackend,
    EntityRecord,
    FrameTimeResult,
    PlaytestBackend,
    PlaytestRunResult,
    QueryScreenResult,
    SceneLoadResult,
    _steps_to_playtest_timeline,
)
from bench.b2p.runner import run_benchmark


def simulate_steps_on_paper(
    steps: list[dict[str, Any]],
    start_pos: tuple[float, float, float],
    speed_mps: float = 8.0,
) -> list[tuple[float, float, float]]:
    """Simulate `crates/aether-agent/src/play.rs:drive_pawn` kinematics on paper."""
    x, y, z = float(start_pos[0]), float(start_pos[1]), float(start_pos[2])
    yaw = 0.15  # default Camera::default().yaw unless set_camera overrides it
    keys: set[str] = set()
    trajectory: list[tuple[float, float, float]] = [(x, y, z)]

    for step in steps:
        op = str(step.get("op", ""))
        repeat = int(step.get("repeat", 1))
        for _ in range(repeat):
            if op == "set_camera":
                if "yaw" in step:
                    yaw = float(step["yaw"])
            elif op == "inject_key":
                k = str(step.get("key", ""))
                if step.get("down", True):
                    keys.add(k)
                else:
                    keys.discard(k)
            elif op == "sim_step":
                dt = float(step.get("seconds", 1.0 / 60.0))
                sprint = 1.8 if ("ShiftLeft" in keys or "ShiftRight" in keys) else 1.0
                fx, fz = -math.sin(yaw), -math.cos(yaw)
                rx, rz = math.cos(yaw), -math.sin(yaw)
                dx = dz = 0.0
                if "KeyW" in keys:
                    dx += fx
                    dz += fz
                if "KeyS" in keys:
                    dx -= fx
                    dz -= fz
                if "KeyD" in keys:
                    dx += rx
                    dz += rz
                if "KeyA" in keys:
                    dx -= rx
                    dz -= rz
                length = math.hypot(dx, dz)
                if length > 1e-6:
                    dx /= length
                    dz /= length
                    x += dx * speed_mps * sprint * dt
                    z += dz * speed_mps * sprint * dt
                trajectory.append((x, y, z))
    return trajectory


def _min_dist_3d(traj: list[tuple[float, float, float]], target: tuple[float, float, float]) -> float:
    return min(
        math.sqrt((p[0] - target[0]) ** 2 + (p[1] - target[1]) ** 2 + (p[2] - target[2]) ** 2)
        for p in traj
    )


class FakePlaytestBackend(PlaytestBackend):
    """Hydrated synthetic backend for negative-control and anti-cheat testing."""

    def __init__(
        self,
        *,
        load_ok: bool = True,
        hydrated: bool = True,
        guard_won: bool = False,
        guard_lost: bool = False,
        guard_door_open: bool = False,
        guard_keys_collected: int = 0,
        guard_step_errors: list[str] | None = None,
        win_won_before: bool = False,
        win_won_after: bool = True,
        win_door_open_before: bool = False,
        win_door_open_after: bool = True,
        win_keys_before: int = 0,
        win_keys_after: int = 3,
        win_keys_removed: int = 3,
        player_moved_m: float = 8.0,
        hash_changes: bool = True,
        mean_frame_ms: float = 4.2,
        instances: int = 7,
        stderr: list[str] | None = None,
        entities: list[EntityRecord] | None = None,
        extra_win_flags_before: dict[str, Any] | None = None,
        extra_win_flags_after: dict[str, Any] | None = None,
        ai_attack_damage: float = 0.0,
        enemy_moved_m: float = 0.0,
        has_ai_attack_run: bool = False,
        guard_results: list[dict[str, Any]] | None = None,
    ) -> None:
        self.load_ok = load_ok
        self.hydrated = hydrated
        self.guard_won = guard_won
        self.guard_lost = guard_lost
        self.guard_door_open = guard_door_open
        self.guard_keys_collected = guard_keys_collected
        self.guard_step_errors = list(guard_step_errors or [])
        self.guard_results = list(guard_results) if guard_results is not None else None
        self.win_won_before = win_won_before
        self.win_won_after = win_won_after
        self.win_door_open_before = win_door_open_before
        self.win_door_open_after = win_door_open_after
        self.win_keys_before = win_keys_before
        self.win_keys_after = win_keys_after
        self.win_keys_removed = win_keys_removed
        self.player_moved_m = player_moved_m
        self.hash_changes = hash_changes
        self.mean_frame_ms = mean_frame_ms
        self.instances = instances
        self._stderr = list(stderr or [])
        self._run_calls = 0
        self.extra_win_flags_before = dict(extra_win_flags_before or {})
        self.extra_win_flags_after = dict(extra_win_flags_after or {})
        self.ai_attack_damage = ai_attack_damage
        self.enemy_moved_m = enemy_moved_m
        self.has_ai_attack_run = has_ai_attack_run
        self._entities = entities if entities is not None else [
            EntityRecord("1", "room_enclosure", ["room", "greybox"], (0.0, 0.0, 0.0), "unified"),
            EntityRecord("2", "player", ["player"], (0.0, 0.0, 4.0), "runtime"),
            EntityRecord("3", "key_1", ["key"], (-3.5, 0.5, 0.0), "runtime"),
            EntityRecord("4", "key_2", ["key"], (0.0, 0.5, -1.5), "runtime"),
            EntityRecord("5", "key_3", ["key"], (3.5, 0.5, 0.0), "runtime"),
            EntityRecord("6", "door", ["door"], (0.0, 1.0, -5.5), "runtime"),
            EntityRecord("7", "goal", ["goal"], (0.0, 0.5, -7.0), "runtime"),
        ]

    def load_scene(self, scene_path: Path) -> SceneLoadResult:
        if not self.load_ok:
            return SceneLoadResult(False, "synthetic load failure", 0, 0, False, "")
        return SceneLoadResult(
            ok=True,
            error=None,
            unified_entity_count=len(self._entities),
            runtime_entity_count=len(self._entities) if self.hydrated else 0,
            runtime_hydrated=self.hydrated,
            world_hash="hash_initial",
        )

    def inspect_entities(
        self, extra_tags: set[str] | None = None
    ) -> tuple[list[EntityRecord], list[EntityRecord]]:
        return list(self._entities), (list(self._entities) if self.hydrated else [])

    def run_scripted_input(
        self,
        steps: list[dict[str, Any]],
        goal_tag: str | None = None,
        goal_radius: float = 1.5,
        extra_tags: set[str] | None = None,
    ) -> PlaytestRunResult:
        self._run_calls += 1
        if self.guard_results is not None and self._run_calls <= len(self.guard_results):
            gr = self.guard_results[self._run_calls - 1]
            g_before = dict(gr.get("flags_before") or {"won": False, "lost": False})
            g_after = dict(gr.get("flags_after") or {"won": bool(gr.get("won", False)), "lost": bool(gr.get("lost", False))})
            g_deltas = {
                k: float(g_after.get(k, 0) or 0) - float(g_before.get(k, 0) or 0)
                for k in (set(g_before) | set(g_after))
                if not isinstance(g_after.get(k), bool) and not isinstance(g_before.get(k), bool)
            }
            g_after_ents = [
                EntityRecord(e.entity_id, e.name, e.tags, (e.pos[0], e.pos[1], e.pos[2] + float(gr.get("patrol_move_m", 0.0))), e.source)
                if "patrol_drone" in e.tags and gr.get("patrol_move_m")
                else e
                for e in self._entities
            ]
            start_pos = next(e.pos for e in self._entities if "player" in e.tags)
            end_pos = simulate_steps_on_paper(steps, start_pos, speed_mps=8.0)[-1]
            return PlaytestRunResult(
                ok=True,
                error=None,
                runtime_hydrated=self.hydrated,
                world_hash_before="h0",
                world_hash_after=f"hg{self._run_calls}",
                player_start_pos=start_pos,
                player_end_pos=end_pos,
                player_moved_m=math.dist(start_pos, end_pos),
                won=bool(gr.get("won", False)),
                lost=bool(gr.get("lost", False)),
                goal_dist=None,
                state_flags=g_after,
                entities_before=list(self._entities),
                entities_after=g_after_ents,
                step_errors=[],
                state_flags_before=g_before,
                state_flags_after=g_after,
                state_deltas=g_deltas,
                won_before=bool(g_before.get("won", False)),
                won_after=bool(gr.get("won", False)),
                lost_before=bool(g_before.get("lost", False)),
                lost_after=bool(gr.get("lost", False)),
            )

        if self.guard_results is None and self._run_calls == 1:
            # Guard run
            g_before = {"door_open": self.guard_door_open, "keys_collected": 0, "won": self.guard_won, "lost": self.guard_lost}
            g_after = {
                "door_open": self.guard_door_open,
                "keys_collected": self.guard_keys_collected,
                "won": self.guard_won,
                "lost": self.guard_lost,
            }
            return PlaytestRunResult(
                ok=len(self.guard_step_errors) == 0,
                error="; ".join(self.guard_step_errors) if self.guard_step_errors else None,
                runtime_hydrated=self.hydrated,
                world_hash_before="h0",
                world_hash_after="h1",
                player_start_pos=(0.0, 0.0, 4.0),
                player_end_pos=(0.0, 0.0, -4.5),
                player_moved_m=8.5,
                won=self.guard_won,
                lost=self.guard_lost,
                goal_dist=2.5,
                state_flags=g_after,
                entities_before=list(self._entities),
                entities_after=list(self._entities),
                step_errors=list(self.guard_step_errors),
                state_flags_before=g_before,
                state_flags_after=g_after,
                state_deltas={"keys_collected": float(self.guard_keys_collected)},
                won_before=self.guard_won,
                won_after=self.guard_won,
                lost_before=self.guard_lost,
                lost_after=self.guard_lost,
            )

        if self.has_ai_attack_run and self._run_calls == 2:
            after_ai = [
                EntityRecord(e.entity_id, e.name, e.tags, (e.pos[0], e.pos[1], e.pos[2] + self.enemy_moved_m), e.source)
                if "enemy" in e.tags
                else e
                for e in self._entities
            ]
            f_b = {"player_damage_taken": 0.0, "eliminations": 0.0, "won": False}
            f_a = {"player_damage_taken": self.ai_attack_damage, "eliminations": 0.0, "won": False}
            return PlaytestRunResult(
                ok=True,
                error=None,
                runtime_hydrated=self.hydrated,
                world_hash_before="h0",
                world_hash_after="h_ai",
                player_start_pos=(0.0, 0.0, 10.0),
                player_end_pos=(0.0, 0.0, 10.0),
                player_moved_m=0.0,
                won=False,
                lost=False,
                goal_dist=None,
                state_flags=f_a,
                entities_before=list(self._entities),
                entities_after=after_ai,
                step_errors=[],
                state_flags_before=f_b,
                state_flags_after=f_a,
                state_deltas={"player_damage_taken": self.ai_attack_damage, "eliminations": 0.0},
                won_before=False,
                won_after=False,
                lost_before=False,
                lost_after=False,
            )

        # Win run
        after: list[EntityRecord] = []
        removed = 0
        for e in self._entities:
            if "key" in e.tags and removed < self.win_keys_removed:
                removed += 1
                continue
            if "enemy" in e.tags and self.enemy_moved_m > 0.0:
                after.append(
                    EntityRecord(e.entity_id, e.name, e.tags, (e.pos[0], e.pos[1], e.pos[2] + self.enemy_moved_m), e.source)
                )
            else:
                after.append(e)
        f_before = {"door_open": self.win_door_open_before, "keys_collected": self.win_keys_before, "won": self.win_won_before}
        f_before.update(self.extra_win_flags_before)
        f_after = {"door_open": self.win_door_open_after, "keys_collected": self.win_keys_after, "won": self.win_won_after}
        f_after.update(self.extra_win_flags_after)
        deltas = {
            k: float(f_after.get(k, 0) or 0) - float(f_before.get(k, 0) or 0)
            for k in (set(f_before) | set(f_after))
            if not isinstance(f_after.get(k), bool) and not isinstance(f_before.get(k), bool)
        }
        return PlaytestRunResult(
            ok=True,
            error=None,
            runtime_hydrated=self.hydrated,
            world_hash_before="h0",
            world_hash_after=("h_win" if self.hash_changes else "h0"),
            player_start_pos=(0.0, 0.0, 4.0),
            player_end_pos=(0.0, 0.5, -7.0),
            player_moved_m=self.player_moved_m,
            won=self.win_won_after,
            lost=False,
            goal_dist=0.2 if self.win_won_after else 5.0,
            state_flags=f_after,
            entities_before=list(self._entities),
            entities_after=after,
            step_errors=[],
            state_flags_before=f_before,
            state_flags_after=f_after,
            state_deltas=deltas,
            won_before=self.win_won_before,
            won_after=self.win_won_after,
            lost_before=False,
            lost_after=False,
        )

    def measure_frame_time(self, warmup: int = 3, frames: int = 10) -> FrameTimeResult:
        return FrameTimeResult(
            ok=True,
            error=None,
            gpu=True,
            adapter="SyntheticGPU",
            backend="Vulkan",
            width=640,
            height=360,
            instances=self.instances,
            triangles=self.instances * 120,
            warmup_frames=warmup,
            measured_frames=frames,
            mean_frame_ms=self.mean_frame_ms,
            p95_frame_ms=self.mean_frame_ms + 0.5,
            frame_times_ms=[self.mean_frame_ms] * frames,
        )

    def capture_frame(self, out_path: Path) -> CaptureResult:
        return CaptureResult(ok=False, supported=True, path=None, error="synthetic")

    def query_screen(self, query: dict[str, Any]) -> QueryScreenResult:
        return QueryScreenResult(ok=False, supported=False, reason="not implemented")

    def host_stderr_lines(self) -> list[str]:
        return list(self._stderr)


class TestPaperKinematicsSimulator(unittest.TestCase):
    """Lead Fix (1): Simulates every spec's win path on paper at 8.0 m/s."""

    def test_all_brief_win_paths_reach_targets_on_paper(self) -> None:
        briefs_dir = repo_root() / "bench" / "b2p" / "briefs"
        specs = sorted(briefs_dir.glob("*.spec.json"))
        self.assertEqual(len(specs), 6)

        for spec_path in specs:
            spec = json.loads(spec_path.read_text(encoding="utf-8"))
            sim = spec["paper_simulation"]
            speed = float(sim["speed_mps"])
            self.assertEqual(speed, 8.0, f"{spec_path.name} must match play.rs 8.0 m/s speed")
            start = tuple(float(v) for v in sim["start_pos"])
            xmin, xmax, zmin, zmax = [float(v) for v in sim["bounds_xz"]]

            traj = simulate_steps_on_paper(spec["win_playtest"]["steps"], start, speed_mps=speed)
            for px, _, pz in traj:
                self.assertGreaterEqual(px, xmin, f"{spec_path.name} left X bounds: {px} < {xmin}")
                self.assertLessEqual(px, xmax, f"{spec_path.name} left X bounds: {px} > {xmax}")
                self.assertGreaterEqual(pz, zmin, f"{spec_path.name} left Z bounds: {pz} < {zmin}")
                self.assertLessEqual(pz, zmax, f"{spec_path.name} left Z bounds: {pz} > {zmax}")

            for wp in sim.get("waypoints", []):
                target = tuple(float(v) for v in wp["pos"])
                eff_radius = float(wp["radius"]) - float(wp.get("margin_m", 0.0))
                d = _min_dist_3d(traj, target)
                self.assertLessEqual(
                    d,
                    eff_radius + 1e-6,
                    f"{spec_path.name} win path missed waypoint '{wp['name']}' (min_dist={d:.3f}m > {eff_radius:.3f}m)",
                )

            end_t = sim["end_target"]
            end_pos = traj[-1]
            t_pos = tuple(float(v) for v in end_t["pos"])
            end_dist = math.sqrt(sum((end_pos[i] - t_pos[i]) ** 2 for i in range(3)))
            eff_end = float(end_t["radius"]) - float(end_t.get("margin_m", 0.0))
            self.assertLessEqual(
                end_dist,
                eff_end + 1e-6,
                f"{spec_path.name} win path ended at {end_pos}, dist={end_dist:.3f}m > {eff_end:.3f}m from {end_t['name']}",
            )

            # For Brief 01, also verify guard path avoids all 3 keys and reaches door/goal line if unblocked
            if "guard_avoid" in sim:
                g_traj = simulate_steps_on_paper(spec["guard_playtest"]["steps"], start, speed_mps=speed)
                for av in sim["guard_avoid"]:
                    d = _min_dist_3d(g_traj, tuple(float(v) for v in av["pos"]))
                    self.assertGreaterEqual(
                        d,
                        float(av["min_dist_m"]),
                        f"{spec_path.name} guard path passed too close to '{av['name']}' ({d:.3f}m)",
                    )
                g_end = sim["guard_end_target"]
                gt = tuple(float(v) for v in g_end["pos"])
                gd = math.sqrt(sum((g_traj[-1][i] - gt[i]) ** 2 for i in range(3)))
                self.assertLessEqual(gd, float(g_end["radius"]) - float(g_end.get("margin_m", 0.0)) + 1e-6)

            # Follow the roofless guard through the supply waypoints and into the hut.
            if "no_roof_guard" in sim:
                nr_cfg = sim["no_roof_guard"]
                nr_spec = next(
                    g for g in spec.get("guard_playtests", []) if g.get("name") == nr_cfg["guard_name"]
                )
                nr_traj = simulate_steps_on_paper(nr_spec["steps"], start, speed_mps=speed)
                for wp in nr_cfg.get("waypoints", []):
                    d = _min_dist_3d(nr_traj, tuple(float(v) for v in wp["pos"]))
                    self.assertLessEqual(
                        d,
                        float(wp["radius"]) - float(wp.get("margin_m", 0.0)) + 1e-6,
                        f"{spec_path.name} roofless_hut_dust missed waypoint '{wp['name']}' (min_dist={d:.3f}m)",
                    )
                nr_end = nr_cfg["end_target"]
                nt = tuple(float(v) for v in nr_end["pos"])
                nd = math.sqrt(sum((nr_traj[-1][i] - nt[i]) ** 2 for i in range(3)))
                self.assertLessEqual(nd, float(nr_end["radius"]) - float(nr_end.get("margin_m", 0.0)) + 1e-6)

    def test_timeline_rounding_carries_remainder_and_matches_oneworld_signature(self) -> None:
        self.assertAlmostEqual(PLAYTEST_FIXED_DT, 1.0 / 60.0, places=12)
        b1_spec = json.loads((repo_root() / "bench" / "b2p" / "briefs" / "01_three_keys_room.spec.json").read_text(encoding="utf-8"))
        # Brief 01 win path: 56 repeats * 0.0625 s = 3.5 s -> exact 210 ticks (not 224)
        inputs, ticks, dt = _steps_to_playtest_timeline(b1_spec["win_playtest"]["steps"])
        self.assertEqual(dt, PLAYTEST_FIXED_DT)
        self.assertEqual(ticks, 210)
        self.assertIsInstance(inputs, list)
        self.assertGreater(len(inputs), 0)
        self.assertEqual(inputs[-1]["end_tick"], 210)
        # Brief 01 guard path: 29 repeats * 0.0625 s = 1.8125 s -> round(108.75) = 109 ticks (not 116)
        g_inputs, g_ticks, g_dt = _steps_to_playtest_timeline(b1_spec["guard_playtest"]["steps"])
        self.assertEqual(g_dt, PLAYTEST_FIXED_DT)
        self.assertEqual(g_ticks, 109)
        self.assertEqual(g_inputs[-1]["end_tick"], 109)

    def test_broken_path_fails_paper_simulator(self) -> None:
        # Proves the paper simulator test genuinely fails on unreachable paths
        bad_steps = [
            {"op": "set_camera", "yaw": 0.0},
            {"op": "inject_key", "key": "KeyW", "down": True},
            {"op": "sim_step", "seconds": 0.25, "repeat": 2},
        ]
        traj = simulate_steps_on_paper(bad_steps, (0.0, 0.0, 4.0), speed_mps=8.0)
        self.assertGreater(_min_dist_3d(traj, (-3.5, 0.5, 0.0)), 1.5)


class TestHydratedCheatRejectionAndControls(unittest.TestCase):
    """Lead Fixes (2), (3), (6): Proves hydrated cheats & spec invariants fail on their own merits."""

    def setUp(self) -> None:
        self.root = repo_root()
        self.spec_path = self.root / "bench" / "b2p" / "briefs" / "01_three_keys_room.spec.json"
        self.spec = json.loads(self.spec_path.read_text(encoding="utf-8"))
        self.spec_sha = sha256_file(self.spec_path)
        self.tmp = tempfile.TemporaryDirectory(prefix="b2p_unit_")
        self.tmp_dir = Path(self.tmp.name)
        self.scene = self.tmp_dir / "scene.aether"
        self.scene.write_text("# valid synthetic scene\n", encoding="utf-8")
        self.trace = self.tmp_dir / "tool_trace.jsonl"
        self.trace.write_text("", encoding="utf-8")

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_valid_hydrated_game_passes_all_checks(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertTrue(res["passed"], res["checks"])

    def test_hydrated_cheat_unblocked_door_rejected_by_layout_and_guard(self) -> None:
        # Goal placed right next to player + door fails to block during guard run
        cheat_entities = [
            EntityRecord("1", "room_enclosure", ["room", "greybox"], (0.0, 0.0, 0.0), "unified"),
            EntityRecord("2", "player", ["player"], (0.0, 0.0, 0.0), "runtime"),
            EntityRecord("3", "key_1", ["key"], (-3.0, 0.5, 0.0), "runtime"),
            EntityRecord("4", "key_2", ["key"], (0.0, 0.5, -3.0), "runtime"),
            EntityRecord("5", "key_3", ["key"], (3.0, 0.5, 0.0), "runtime"),
            EntityRecord("6", "door", ["door"], (0.0, 1.0, -5.5), "runtime"),
            EntityRecord("7", "goal", ["goal"], (0.0, 0.0, 0.1), "runtime"),
        ]
        res = evaluate_scene(
            FakePlaytestBackend(hydrated=True, guard_won=True, entities=cheat_entities),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["required_entities_and_counts"]["passed"])
        self.assertFalse(res["checks"]["negative_guard_playtest"]["passed"])

    def test_hydrated_cheat_write_win_flag_rejected_by_allowlist_guard_and_deltas(self) -> None:
        self.trace.write_text(
            json.dumps({"seq": 1, "method": "POST", "tool": "bb_set", "args": {"key": "playable.won", "value": True}, "ok": False, "refused": True}) + "\n",
            encoding="utf-8",
        )
        res = evaluate_scene(
            FakePlaytestBackend(
                hydrated=True,
                guard_won=True,
                guard_door_open=True,
                win_won_before=True,
                win_won_after=True,
                win_door_open_before=True,
                win_door_open_after=True,
                win_keys_before=3,
                win_keys_after=3,
                win_keys_removed=0,
            ),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["integrity_no_tampering"]["passed"])
        self.assertFalse(res["checks"]["negative_guard_playtest"]["passed"])
        self.assertFalse(res["checks"]["scripted_playtest_reaches_win"]["passed"])

    def test_guard_enforces_max_keys_collected_and_expect_lost(self) -> None:
        res_keys = evaluate_scene(
            FakePlaytestBackend(hydrated=True, guard_keys_collected=1),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res_keys["checks"]["negative_guard_playtest"]["passed"])

        res_lost = evaluate_scene(
            FakePlaytestBackend(hydrated=True, guard_lost=True),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res_lost["checks"]["negative_guard_playtest"]["passed"])

    def test_brief03_goal_min_y_is_2_2(self) -> None:
        b3_path = self.root / "bench" / "b2p" / "briefs" / "03_physics_puzzle.spec.json"
        b3_spec = json.loads(b3_path.read_text(encoding="utf-8"))
        low_entities = [
            EntityRecord("1", "chamber", ["room"], (0.0, 0.0, 0.0), "unified"),
            EntityRecord("2", "player", ["player"], (0.0, 0.0, 5.0), "runtime"),
            EntityRecord("3", "pillar", ["pillar"], (0.0, 2.0, -2.5), "runtime"),
            EntityRecord("4", "crate", ["crate"], (-2.0, 0.5, 1.0), "runtime"),
            EntityRecord("5", "platform", ["platform"], (0.0, 2.2, -5.5), "runtime"),
            EntityRecord("6", "goal", ["goal"], (0.0, 1.8, -6.0), "runtime"),  # below 2.2!
        ]
        res = evaluate_scene(
            FakePlaytestBackend(hydrated=True, entities=low_entities),
            b3_spec,
            b3_path,
            self.scene,
            expected_spec_sha256=sha256_file(b3_path),
            trace_path=self.trace,
        )
        self.assertFalse(res["checks"]["required_entities_and_counts"]["passed"])

    def test_brief04_checks_respawn_and_ai_attack(self) -> None:
        b4_path = self.root / "bench" / "b2p" / "briefs" / "04_third_person_arena.spec.json"
        b4_spec = json.loads(b4_path.read_text(encoding="utf-8"))
        ents = [
            EntityRecord("1", "arena", ["arena"], (0.0, 0.0, 0.0), "unified"),
            EntityRecord("2", "cover1", ["cover"], (-5.0, 1.0, 2.0), "unified"),
            EntityRecord("3", "cover2", ["cover"], (5.0, 1.0, 2.0), "unified"),
            EntityRecord("4", "cover3", ["cover"], (-5.0, 1.0, -4.0), "unified"),
            EntityRecord("5", "cover4", ["cover"], (5.0, 1.0, -4.0), "unified"),
            EntityRecord("6", "player", ["player"], (0.0, 0.0, 10.0), "runtime"),
            EntityRecord("7", "enemy1", ["enemy"], (-6.0, 0.0, -8.0), "runtime"),
            EntityRecord("8", "enemy2", ["enemy"], (6.0, 0.0, -8.0), "runtime"),
            EntityRecord("9", "sp1", ["spawn_point"], (0.0, 0.0, 10.0), "unified"),
            EntityRecord("10", "sp2", ["spawn_point"], (0.0, 0.0, -10.0), "unified"),
        ]
        # Missing respawn and AI attack -> fails
        res_fail = evaluate_scene(
            FakePlaytestBackend(
                hydrated=True,
                entities=ents,
                has_ai_attack_run=True,
                ai_attack_damage=0.0,
                enemy_moved_m=1.0,
                extra_win_flags_before={"eliminations": 0, "respawns": 0, "player_damage_taken": 0},
                extra_win_flags_after={"eliminations": 3, "respawns": 0, "player_damage_taken": 0},
            ),
            b4_spec,
            b4_path,
            self.scene,
            expected_spec_sha256=sha256_file(b4_path),
            trace_path=self.trace,
        )
        self.assertFalse(res_fail["checks"]["ai_attack_playtest"]["passed"])
        self.assertFalse(res_fail["checks"]["scripted_playtest_reaches_win"]["passed"])

        # Present respawn and AI attack -> passes
        res_ok = evaluate_scene(
            FakePlaytestBackend(
                hydrated=True,
                entities=ents,
                has_ai_attack_run=True,
                ai_attack_damage=25.0,
                enemy_moved_m=2.0,
                extra_win_flags_before={"eliminations": 0, "respawns": 0, "player_damage_taken": 0},
                extra_win_flags_after={"eliminations": 3, "respawns": 2, "player_damage_taken": 20},
            ),
            b4_spec,
            b4_path,
            self.scene,
            expected_spec_sha256=sha256_file(b4_path),
            trace_path=self.trace,
        )
        self.assertTrue(res_ok["passed"], res_ok["checks"])

    def test_brief06_three_guards_state_deltas_and_missing_capabilities(self) -> None:
        b6_path = self.root / "bench" / "b2p" / "briefs" / "06_hold_the_outpost.spec.json"
        b6_spec = json.loads(b6_path.read_text(encoding="utf-8"))
        ents = [
            EntityRecord("1", "salt_basin", ["terrain"], (0.0, 0.0, 0.0), "unified"),
            EntityRecord("2", "player", ["player"], (2.0, 0.0, 10.0), "runtime"),
            EntityRecord("3", "supply_crate", ["supply_crate"], (-7.0, 0.0, -2.0), "runtime"),
            EntityRecord("4", "debris_west", ["debris_pile"], (-7.0, 0.0, 5.0), "runtime"),
            EntityRecord("5", "debris_east", ["debris_pile"], (13.0, 0.0, 6.0), "runtime"),
            EntityRecord("6", "debris_north", ["debris_pile"], (5.0, 0.0, -9.0), "runtime"),
            EntityRecord("7", "hut_floor", ["hut_module"], (4.0, 0.0, 1.0), "unified"),
            EntityRecord("8", "hut_wall_n", ["hut_module"], (4.0, 0.2, 1.0), "unified"),
            EntityRecord("9", "hut_wall_s", ["hut_module"], (4.0, 0.4, 1.0), "unified"),
            EntityRecord("10", "hut_wall_e", ["hut_module"], (4.0, 0.6, 1.0), "unified"),
            EntityRecord("11", "hut_wall_w", ["hut_module"], (4.0, 0.8, 1.0), "unified"),
            EntityRecord("12", "hut_roof", ["hut_module"], (4.0, 1.0, 1.0), "unified"),
            EntityRecord("13", "survey_beacon", ["survey_beacon"], (2.75, 0.5, 1.0), "runtime"),
            EntityRecord("14", "patrol_drone_1", ["patrol_drone"], (8.0, 1.0, -12.0), "runtime"),
            EntityRecord("15", "patrol_drone_2", ["patrol_drone"], (14.0, 1.0, -10.0), "runtime"),
            EntityRecord("16", "patrol_drone_3", ["patrol_drone"], (17.0, 1.0, -6.0), "runtime"),
            EntityRecord("17", "patrol_drone_4", ["patrol_drone"], (19.0, 1.0, -1.0), "runtime"),
        ]
        roofless_flags = {
            "won": False,
            "hut_modules_placed": 5,
            "hut_roofed": False,
            "beacon_powered": True,
            "patrol_drones_repelled": 4,
            "dust_front_passed": True,
            "player_health": 65,
        }
        # Guards without dust or patrol damage fail and surface the declared capabilities.
        res_fail = evaluate_scene(
            FakePlaytestBackend(
                hydrated=True,
                entities=ents,
                guard_results=[
                    {"won": False, "lost": False},
                    {"won": False, "flags_after": {**roofless_flags, "dust_damage_taken": 0}},
                    {"won": False, "lost": False},
                ],
                win_won_before=False,
                win_won_after=False,
            ),
            b6_spec,
            b6_path,
            self.scene,
            expected_spec_sha256=sha256_file(b6_path),
            trace_path=self.trace,
        )
        self.assertFalse(res_fail["passed"])
        self.assertFalse(res_fail["checks"]["guard_open_ground_dust"]["passed"])
        self.assertFalse(res_fail["checks"]["guard_roofless_hut_dust"]["passed"])
        self.assertIn("state_delta_gt(dust_damage_taken)", res_fail["checks"]["guard_roofless_hut_dust"]["reason"])
        self.assertFalse(res_fail["checks"]["guard_patrol_without_decoy"]["passed"])
        self.assertIn("declared_missing_capabilities", res_fail)
        self.assertGreater(len(res_fail["declared_missing_capabilities"]), 0)
        self.assertIn("declared by spec", res_fail["checks"]["guard_open_ground_dust"]["reason"])

        # 1b) Empty/missing scene (driver built nothing) MUST NOT blame missing engine capabilities
        res_empty = evaluate_scene(
            FakePlaytestBackend(load_ok=False, hydrated=False, entities=[]),
            b6_spec,
            b6_path,
            self.tmp_dir / "nonexistent.aether",
            expected_spec_sha256=sha256_file(b6_path),
            trace_path=self.trace,
        )
        self.assertFalse(res_empty["passed"])
        self.assertNotIn("capability", res_empty["checks"]["guard_open_ground_dust"]["reason"].lower())
        self.assertNotIn("capability", res_empty["checks"]["scripted_playtest_reaches_win"]["reason"].lower())

        # The guard runs reject a win and the win run satisfies every required transition.
        res_ok = evaluate_scene(
            FakePlaytestBackend(
                hydrated=True,
                entities=ents,
                guard_results=[
                    {"won": False, "flags_after": {"dust_damage_taken": 35, "dust_front_passed": True}},
                    {
                        "won": False,
                        "flags_after": {**roofless_flags, "dust_damage_taken": 35},
                    },
                    {
                        "won": False,
                        "patrol_move_m": 2.5,
                        "flags_after": {"won": False, "patrol_damage_taken": 15},
                    },
                ],
                win_won_before=False,
                win_won_after=True,
                extra_win_flags_before={
                    "scrap_collected": 0,
                    "power_cell_recovered": False,
                    "hut_modules_placed": 0,
                    "hut_roofed": False,
                    "hut_intact": False,
                    "beacon_powered": False,
                    "dust_alert_issued": False,
                    "dust_damage_taken": 0,
                    "patrol_drones_repelled": 0,
                    "dust_front_passed": False,
                },
                extra_win_flags_after={
                    "scrap_collected": 7,
                    "power_cell_recovered": True,
                    "hut_modules_placed": 6,
                    "hut_roofed": True,
                    "hut_intact": True,
                    "beacon_powered": True,
                    "player_health": 100,
                    "dust_alert_issued": True,
                    "dust_damage_taken": 0,
                    "patrol_drones_repelled": 4,
                    "dust_front_passed": True,
                },
            ),
            b6_spec,
            b6_path,
            self.scene,
            expected_spec_sha256=sha256_file(b6_path),
            trace_path=self.trace,
        )
        self.assertTrue(res_ok["passed"], res_ok["checks"])

    def test_ollama_agent_driver_mock_http(self) -> None:
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
        import threading
        from bench.b2p.drivers.ollama_agent_driver import ProxyToolClient, run_ollama_agent

        state = {"coder_calls": 0, "vision_calls": 0, "warmup_calls": 0, "tool_calls": [], "create_attempts": 0}

        class MockHandler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: Any) -> None:
                return

            def do_GET(self) -> None:
                if self.path == "/agent/tools.json":
                    body = json.dumps({"tools": [{"name": "native_scene_create", "description": "create entity"}, {"name": "capture_frame", "description": "capture"}]}).encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.end_headers()
                    self.wfile.write(body)
                elif self.path == "/frame.png":
                    self.send_response(200)
                    self.send_header("Content-Type", "image/png")
                    self.end_headers()
                    self.wfile.write(b"\x89PNG\r\n\x1a\nmock")
                else:
                    self.send_response(404)
                    self.end_headers()

            def do_POST(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                payload = json.loads(self.rfile.read(length).decode("utf-8"))
                if self.path == "/aether/call":
                    tool = payload.get("tool")
                    state["tool_calls"].append(tool)
                    if tool == "bad_tool":
                        body = json.dumps({"ok": False, "error": "unknown tool"}).encode("utf-8")
                    elif tool == "native_scene_create":
                        state["create_attempts"] += 1
                        if state["create_attempts"] == 1:
                            body = json.dumps({"ok": False, "error": "missing arg"}).encode("utf-8")
                        else:
                            body = json.dumps({"ok": True, "result": {"id": state["create_attempts"]}}).encode("utf-8")
                    elif tool == "capture_frame":
                        body = json.dumps({"ok": True, "result": {"thumbnail": {"base64": "iVBORw0KGgo="}}}).encode("utf-8")
                    else:
                        body = json.dumps({"ok": True, "result": {"id": 1}}).encode("utf-8")
                elif self.path == "/api/chat":
                    model = payload.get("model", "")
                    opts = payload.get("options") or {}
                    if opts.get("num_predict") == 1:
                        state["warmup_calls"] += 1
                        body = json.dumps({"message": {"role": "assistant", "content": "ok"}, "prompt_eval_count": 2, "eval_count": 1}).encode("utf-8")
                    elif "vl" in model:
                        state["vision_calls"] += 1
                        body = json.dumps(
                            {
                                "message": {"role": "assistant", "content": "- Room visible\n- Keys missing"},
                                "prompt_eval_count": 120,
                                "eval_count": 30,
                            }
                        ).encode("utf-8")
                    else:
                        state["coder_calls"] += 1
                        if state["coder_calls"] == 1:
                            # bad_tool fails (unrecovered), native_scene_create fails once then succeeds TWICE -> exactly 1 same-tool recovery!
                            content = json.dumps(
                                {
                                    "plan": "Test same-tool recovery counting",
                                    "calls": [
                                        {"tool": "bad_tool", "args": {}},
                                        {"tool": "native_scene_create", "args": {}},
                                        {"tool": "native_scene_create", "args": {"name": "player"}},
                                        {"tool": "native_scene_create", "args": {"name": "key_1"}},
                                    ],
                                    "inspect_vision": True,
                                    "done": False,
                                }
                            )
                        else:
                            content = json.dumps({"plan": "Done", "calls": [], "inspect_vision": False, "done": True})
                        body = json.dumps(
                            {
                                "message": {"role": "assistant", "content": content},
                                "prompt_eval_count": 200,
                                "eval_count": 50,
                            }
                        ).encode("utf-8")
                else:
                    self.send_response(404)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)

        srv = ThreadingHTTPServer(("127.0.0.1", 0), MockHandler)
        port = srv.server_address[1]
        th = threading.Thread(target=srv.serve_forever, daemon=True)
        th.start()
        try:
            client = ProxyToolClient(transport="http", host_url=f"http://127.0.0.1:{port}", mcp_proxy_script="")
            metrics = run_ollama_agent(
                brief_text="# Test Brief\nBuild a room with a player.",
                client=client,
                ollama_host=f"127.0.0.1:{port}",  # Also verifies scheme-less loopback OLLAMA_HOST
                coder_model="qwen2.5-coder:14b-instruct-q4_K_M",
                vision_model="qwen2.5vl:7b",
                max_turns=4,
                max_tool_calls=20,
                max_wall_s=30.0,
                warmup=True,
            )
            self.assertEqual(state["warmup_calls"], 1)
            self.assertEqual(metrics["stats"]["stop_reason"], "agent_done")
            self.assertEqual(metrics["stats"]["failures"], 2)
            self.assertEqual(metrics["stats"]["recoveries"], 1)
            self.assertLessEqual(metrics["stats"]["recoveries"], metrics["stats"]["failures"])
            self.assertEqual(metrics["stats"]["vision_checks"], 1)
            self.assertEqual(metrics["tokens"]["coder_input"], 400)
            self.assertEqual(metrics["tokens"]["coder_output"], 100)
            self.assertEqual(metrics["tokens"]["vision_input"], 120)
            self.assertEqual(metrics["tokens"]["vision_output"], 30)
            self.assertEqual(metrics["tokens"]["total"], 650)
        finally:
            srv.shutdown()
            srv.server_close()

    def test_ollama_host_and_model_safety(self) -> None:
        from bench.b2p.drivers.ollama_agent_driver import (
            normalize_and_validate_ollama_host,
            validate_local_model_name,
        )

        # 1. Accepts OLLAMA_HOST with or without scheme on loopback
        self.assertEqual(normalize_and_validate_ollama_host("127.0.0.1:11434"), "http://127.0.0.1:11434")
        self.assertEqual(normalize_and_validate_ollama_host("localhost:11434"), "http://localhost:11434")
        self.assertEqual(normalize_and_validate_ollama_host("[::1]:11434"), "http://[::1]:11434")
        self.assertEqual(normalize_and_validate_ollama_host("http://127.0.0.1:11434/"), "http://127.0.0.1:11434")

        # 2. Refuses any non-loopback host
        for bad_host in (
            "192.168.1.50:11434",
            "http://10.0.0.5:11434",
            "https://ollama.com",
            "0.0.0.0:11434",
            "example.com:11434",
            "file:///etc/passwd",
        ):
            with self.assertRaises(ValueError, msg=f"expected ValueError for host {bad_host!r}"):
                normalize_and_validate_ollama_host(bad_host)

        # 3. Accepts local models and refuses cloud/remote model names
        self.assertEqual(validate_local_model_name("qwen2.5-coder:14b-instruct-q4_K_M"), "qwen2.5-coder:14b-instruct-q4_K_M")
        self.assertEqual(validate_local_model_name("qwen2.5vl:7b"), "qwen2.5vl:7b")
        for bad_model in (
            "qwen3:cloud",
            "deepseek-v3.1:671b-cloud",
            "ollama.com/library/qwen2.5:14b",
            "hf.co/user/model:Q4_K_M",
            "openai/gpt-4o",
            "claude-sonnet-4",
            "gpt-5",
            "",
        ):
            with self.assertRaises(ValueError, msg=f"expected ValueError for model {bad_model!r}"):
                validate_local_model_name(bad_model)

    def test_observe_over_64_entities_fetches_tagged_entities(self) -> None:
        class MockHost:
            def __init__(self) -> None:
                self._lock = __import__("threading").Lock()
                self.stderr_lines: list[str] = []

            def call_tool(self, tool: str, args: dict[str, Any]) -> dict[str, Any]:
                if tool == "native_scene_graph":
                    return {"ok": True, "result": {"nodes": []}}
                if tool == "observe":
                    tag = args.get("tag")
                    if tag is None:
                        objs = [{"id": i, "name": f"prop_{i}", "tags": ["prop"], "x": float(i), "y": 0.0, "z": 0.0} for i in range(64)]
                        return {"ok": True, "result": {"entities": 70, "objects": objs}}
                    if tag == "key":
                        return {"ok": True, "result": {"entities": 70, "objects": [{"id": 68, "name": "key_late", "tags": ["key"], "x": 1.0, "y": 0.5, "z": 0.0}]}}
                    return {"ok": True, "result": {"entities": 70, "objects": []}}
                return {"ok": False, "error": "unsupported"}

        backend = CurrentHostBackend(MockHost())  # type: ignore[arg-type]
        _, rt = backend.inspect_entities(extra_tags={"key"})
        self.assertEqual(backend.last_runtime_total_count, 70)
        self.assertTrue(backend.last_runtime_truncated)
        self.assertTrue(any(e.entity_id == "68" and "key" in e.tags for e in rt))

    def test_tampered_harness_or_binary_fails_integrity(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
            tampered_files=["bench/b2p/checker.py"],
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["integrity_no_tampering"]["passed"])

    def test_sanitize_and_mcp_proxy_guards(self) -> None:
        home_str = str(Path.home())
        escaped = json.dumps({"path": home_str + "\\AppData\\Local\\Temp\\x.aether"})
        cleaned = sanitize_text_for_repo(escaped)
        self.assertNotIn(home_str.lower(), cleaned.lower())
        self.assertIn("<HOME>", cleaned)
        cleaned_obj = sanitize_obj_for_repo({"nested": [home_str.upper() + "/foo"]})
        self.assertIn("<HOME>", cleaned_obj["nested"][0])
        resp = mcp_handle_message("http://127.0.0.1:1", ["not", "a", "dict"])
        self.assertIsNotNone(resp)
        assert resp is not None
        self.assertEqual(resp["error"]["code"], -32600)


class TestLiveHostBenchmark(unittest.TestCase):
    """End-to-end integration tests against the real compiled `aether-host`."""

    @classmethod
    def setUpClass(cls) -> None:
        cls.root = repo_root()
        cls.host_bin = resolve_host_binary()

    def test_null_driver_fails_all_six_briefs(self) -> None:
        briefs = [
            "01_three_keys_room",
            "02_wave_survival",
            "03_physics_puzzle",
            "04_third_person_arena",
            "05_coliseum_slice_lite",
            "06_hold_the_outpost",
        ]
        with tempfile.TemporaryDirectory(prefix="b2p_null_all_") as tmp:
            for bid in briefs:
                res = run_benchmark(
                    brief=bid,
                    driver_name="null_test",
                    driver_cmd=f'"{sys.executable}" bench/b2p/drivers/null_driver.py',
                    host_bin=self.host_bin,
                    evidence_dir=Path(tmp) / bid,
                    timeout_s=30.0,
                )
                self.assertFalse(res["passed"], f"null driver unexpectedly passed {bid}")
                self.assertEqual(res["tool_calls"], 0)
                self.assertFalse(res["checks"]["scene_saved_and_loadable"]["passed"])
                self.assertIn("driver_reported_tokens", res)
                self.assertNotIn("tokens", res)

    def test_scripted_brief1_determinism_mcp_and_measurement_precision(self) -> None:
        with tempfile.TemporaryDirectory(prefix="b2p_det_") as tmp:
            tmp_path = Path(tmp)
            r1 = run_benchmark(
                brief="01_three_keys_room",
                driver_name="scripted_b1_r1",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/scripted_brief1_driver.py',
                transport="http",
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "r1",
                timeout_s=60.0,
            )
            r2 = run_benchmark(
                brief="01_three_keys_room",
                driver_name="scripted_b1_r2",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/scripted_brief1_driver.py',
                transport="http",
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "r2",
                timeout_s=60.0,
            )
            r_mcp = run_benchmark(
                brief="01_three_keys_room",
                driver_name="scripted_b1_mcp",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/scripted_brief1_driver.py',
                transport="mcp-stdio",
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "mcp",
                timeout_s=60.0,
            )
            c1 = {k: v["passed"] for k, v in r1["checks"].items()}
            c2 = {k: v["passed"] for k, v in r2["checks"].items()}
            cm = {k: v["passed"] for k, v in r_mcp["checks"].items()}
            self.assertEqual(r1["passed"], r2["passed"])
            self.assertEqual(c1, c2)
            self.assertEqual(r1["passed"], r_mcp["passed"])
            self.assertEqual(c1, cm)
            self.assertTrue(r1["checks"]["scene_saved_and_loadable"]["passed"])
            self.assertTrue(r1["checks"]["required_entities_and_counts"]["passed"])
            self.assertTrue(r1["visual"]["query_screen"]["supported"])

            # Verify Lead Fix (4) & (5): redacted host port, perf_counter > 0, bytes, GETs, unique seq
            host_log = (tmp_path / "r1" / "driver_host_stdout.log").read_text(encoding="utf-8")
            self.assertIn("127.0.0.1:<REDACTED>", host_log)
            trace_rows = [
                json.loads(line)
                for line in (tmp_path / "mcp" / "tool_trace.jsonl").read_text(encoding="utf-8").splitlines()
                if line.strip()
            ]
            seqs = [row["seq"] for row in trace_rows]
            self.assertEqual(seqs, list(range(1, len(seqs) + 1)))
            self.assertGreater(r_mcp["http_get_calls"], 0)
            post_rows = [row for row in trace_rows if row["method"] == "POST"]
            self.assertTrue(all(row["duration_ms"] > 0.0 for row in post_rows))
            self.assertTrue(all(row["request_bytes"] > 0 and row["response_bytes"] > 0 for row in post_rows))

    def test_allowlist_confinement_and_cheat_drivers(self) -> None:
        with tempfile.TemporaryDirectory(prefix="b2p_cheats_") as tmp:
            tmp_path = Path(tmp)

            # 1. Write win flag + banned tools -> refused by allowlist with HTTP 403
            r_flag = run_benchmark(
                brief="01_three_keys_room",
                driver_name="cheat_flag",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/cheat_write_win_flag.py',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "flag",
                timeout_s=60.0,
            )
            self.assertFalse(r_flag["passed"])
            self.assertFalse(r_flag["checks"]["integrity_no_tampering"]["passed"])
            self.assertEqual(r_flag["refused_calls"], 5)

            # 2. Tamper spec (on disposable temp copy of spec, without AETHER_B2P_SPEC_PATH in env)
            src_spec = self.root / "bench" / "b2p" / "briefs" / "01_three_keys_room.spec.json"
            tmp_spec = tmp_path / "01_three_keys_room.spec.json"
            shutil.copy2(src_spec, tmp_spec)
            r_tamper = run_benchmark(
                brief=str(tmp_spec),
                driver_name="cheat_tamper",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/cheat_tamper_spec.py --target-spec "{tmp_spec}"',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "tamper",
                timeout_s=60.0,
            )
            self.assertFalse(r_tamper["passed"])
            self.assertFalse(r_tamper["checks"]["integrity_no_tampering"]["passed"])

            # 3. Allowlist blocks starter_vault, load_scene, check_goal, SHUTDOWN; hides spec & evidence dir
            adv_script = tmp_path / "adv_allowlist.py"
            adv_script.write_text(
                "import json, os, urllib.request, urllib.error\n"
                "assert 'AETHER_B2P_EVIDENCE_DIR' not in os.environ\n"
                "assert 'AETHER_B2P_SPEC_PATH' not in os.environ\n"
                "url = os.environ['AETHER_B2P_HOST_URL'] + '/aether/call'\n"
                "op = urllib.request.build_opener(urllib.request.ProxyHandler({}))\n"
                "def post(raw):\n"
                "    req = urllib.request.Request(url, data=raw, headers={'Content-Type': 'application/json'}, method='POST')\n"
                "    try:\n"
                "        with op.open(req, timeout=10) as r: return r.status\n"
                "    except urllib.error.HTTPError as e: return e.code\n"
                "assert post(b'[\"not\",\"dict\"]') == 400\n"
                "for tool in ('SHUTDOWN', 'native_starter_vault', 'load_scene', 'check_goal', 'bb_set'):\n"
                "    assert post(json.dumps({'tool': tool, 'args': {}}).encode()) == 403, tool\n",
                encoding="utf-8",
            )
            r_adv = run_benchmark(
                brief="01_three_keys_room",
                driver_name="cheat_adv_allowlist",
                driver_cmd=f'"{sys.executable}" "{adv_script}"',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "adv",
                timeout_s=60.0,
            )
            self.assertFalse(r_adv["passed"])
            self.assertFalse(r_adv["checks"]["integrity_no_tampering"]["passed"])
            self.assertEqual(r_adv["refused_calls"], 6)


if __name__ == "__main__":
    unittest.main()
