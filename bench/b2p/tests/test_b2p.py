"""Unit and live-host integration tests for the Brief-to-Playable benchmark.

Python 3.12 stdlib `unittest` only. Proves:
1. Every checker invariant can both PASS on a valid game and FAIL when broken.
2. Null driver fails all five briefs against real `aether-host`.
3. Scripted Brief 1 driver produces deterministic verdicts across two runs and
   works over both HTTP and MCP stdio transports.
4. All four adversarial cheat drivers are defeated by the independent checker.
"""

from __future__ import annotations

import json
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
    CaptureResult,
    EntityRecord,
    FrameTimeResult,
    PlaytestBackend,
    PlaytestRunResult,
    QueryScreenResult,
    SceneLoadResult,
)
from bench.b2p.runner import run_benchmark


class FakePlaytestBackend(PlaytestBackend):
    """Deterministic synthetic backend for negative-control testing of `evaluate_scene`."""

    def __init__(
        self,
        *,
        load_ok: bool = True,
        hydrated: bool = True,
        guard_won: bool = False,
        guard_door_open: bool = False,
        win_won: bool = True,
        win_door_open: bool = True,
        win_keys_removed: int = 3,
        player_moved_m: float = 8.0,
        hash_changes: bool = True,
        mean_frame_ms: float = 4.2,
        instances: int = 7,
        stderr: list[str] | None = None,
        entities: list[EntityRecord] | None = None,
    ) -> None:
        self.load_ok = load_ok
        self.hydrated = hydrated
        self.guard_won = guard_won
        self.guard_door_open = guard_door_open
        self.win_won = win_won
        self.win_door_open = win_door_open
        self.win_keys_removed = win_keys_removed
        self.player_moved_m = player_moved_m
        self.hash_changes = hash_changes
        self.mean_frame_ms = mean_frame_ms
        self.instances = instances
        self._stderr = list(stderr or [])
        self._run_calls = 0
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

    def inspect_entities(self) -> tuple[list[EntityRecord], list[EntityRecord]]:
        return list(self._entities), (list(self._entities) if self.hydrated else [])

    def run_scripted_input(
        self,
        steps: list[dict[str, Any]],
        goal_tag: str | None = None,
        goal_radius: float = 1.5,
    ) -> PlaytestRunResult:
        self._run_calls += 1
        is_guard = self._run_calls == 1
        if is_guard:
            return PlaytestRunResult(
                ok=True,
                error=None,
                runtime_hydrated=self.hydrated,
                world_hash_before="h0",
                world_hash_after="h1",
                player_start_pos=(0.0, 0.0, 4.0),
                player_end_pos=(0.0, 0.0, -4.5),
                player_moved_m=8.5,
                won=self.guard_won,
                lost=False,
                goal_dist=2.5,
                state_flags={"door_open": self.guard_door_open},
                entities_before=list(self._entities),
                entities_after=list(self._entities),
                step_errors=[],
            )
        # Win run: remove `win_keys_removed` key entities
        after: list[EntityRecord] = []
        removed = 0
        for e in self._entities:
            if "key" in e.tags and removed < self.win_keys_removed:
                removed += 1
                continue
            after.append(e)
        return PlaytestRunResult(
            ok=True,
            error=None,
            runtime_hydrated=self.hydrated,
            world_hash_before="h0",
            world_hash_after=("h_win" if self.hash_changes else "h0"),
            player_start_pos=(0.0, 0.0, 4.0),
            player_end_pos=(0.0, 0.5, -7.0),
            player_moved_m=self.player_moved_m,
            won=self.win_won,
            lost=False,
            goal_dist=0.2 if self.win_won else 5.0,
            state_flags={"door_open": self.win_door_open, "keys_collected": removed},
            entities_before=list(self._entities),
            entities_after=after,
            step_errors=[],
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


class TestCheckerNegativeControls(unittest.TestCase):
    """Proves every checker invariant can pass when satisfied and fail when violated."""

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

    def test_valid_synthetic_game_passes_all_checks(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
            human_interventions=0,
        )
        self.assertTrue(res["passed"], res["checks"])
        self.assertTrue(all(c["passed"] for c in res["checks"].values()))

    def test_human_intervention_forces_fail(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
            human_interventions=1,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["integrity_no_tampering"]["passed"])

    def test_spec_tamper_detected(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256="0" * 64,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["integrity_no_tampering"]["passed"])

    def test_banned_tool_and_bb_set_detected(self) -> None:
        self.trace.write_text(
            json.dumps({"seq": 1, "tool": "bb_set", "args": {"key": "playable.won", "value": True}, "ok": True}) + "\n",
            encoding="utf-8",
        )
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["integrity_no_tampering"]["passed"])

    def test_guard_premature_win_fails(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(guard_won=True),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["negative_guard_playtest"]["passed"])

    def test_missing_key_transition_fails(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(win_keys_removed=1),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["scripted_playtest_reaches_win"]["passed"])

    def test_frame_time_over_budget_fails(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(mean_frame_ms=25.0),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["frame_time_budget"]["passed"])

    def test_stderr_panic_fails(self) -> None:
        res = evaluate_scene(
            FakePlaytestBackend(stderr=["thread 'main' panicked at src/main.rs:10"]),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["no_engine_errors"]["passed"])

    def test_sanitize_redacts_json_escaped_and_case_paths(self) -> None:
        home_str = str(Path.home())
        escaped = json.dumps({"path": home_str + "\\AppData\\Local\\Temp\\x.aether"})
        cleaned = sanitize_text_for_repo(escaped)
        self.assertNotIn(home_str.lower(), cleaned.lower())
        self.assertIn("<HOME>", cleaned)
        cleaned_obj = sanitize_obj_for_repo({"nested": [home_str.upper() + "/foo"]})
        self.assertIn("<HOME>", cleaned_obj["nested"][0])

    def test_frame_time_fails_when_instances_below_min_even_with_triangles(self) -> None:
        spec_min4 = json.loads(json.dumps(self.spec))
        spec_min4["min_rendered_instances"] = 4
        res = evaluate_scene(
            FakePlaytestBackend(instances=1),
            spec_min4,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["frame_time_budget"]["passed"])

    def test_unknown_transition_kind_fails(self) -> None:
        bad_spec = json.loads(json.dumps(self.spec))
        bad_spec["win_playtest"]["required_transitions"].append({"kind": "typo_transition"})
        res = evaluate_scene(
            FakePlaytestBackend(),
            bad_spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["scripted_playtest_reaches_win"]["passed"])

    def test_malformed_trace_and_extra_banned_calls_fail_integrity(self) -> None:
        self.trace.write_text("{not-json\n", encoding="utf-8")
        res = evaluate_scene(
            FakePlaytestBackend(),
            self.spec,
            self.spec_path,
            self.scene,
            expected_spec_sha256=self.spec_sha,
            trace_path=self.trace,
            extra_banned_calls=[{"seq": 1, "tool": "boot_playable", "reason": "banned"}],
        )
        self.assertFalse(res["passed"])
        self.assertFalse(res["checks"]["integrity_no_tampering"]["passed"])

    def test_mcp_proxy_rejects_non_dict_json(self) -> None:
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

    def test_null_driver_fails_all_five_briefs(self) -> None:
        briefs = [
            "01_three_keys_room",
            "02_wave_survival",
            "03_physics_puzzle",
            "04_third_person_arena",
            "05_coliseum_slice_lite",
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

    def test_scripted_brief1_determinism_and_mcp_parity(self) -> None:
        with tempfile.TemporaryDirectory(prefix="b2p_det_") as tmp:
            r1 = run_benchmark(
                brief="01_three_keys_room",
                driver_name="scripted_b1_r1",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/scripted_brief1_driver.py',
                transport="http",
                host_bin=self.host_bin,
                evidence_dir=Path(tmp) / "r1",
                timeout_s=60.0,
            )
            r2 = run_benchmark(
                brief="01_three_keys_room",
                driver_name="scripted_b1_r2",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/scripted_brief1_driver.py',
                transport="http",
                host_bin=self.host_bin,
                evidence_dir=Path(tmp) / "r2",
                timeout_s=60.0,
            )
            r_mcp = run_benchmark(
                brief="01_three_keys_room",
                driver_name="scripted_b1_mcp",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/scripted_brief1_driver.py',
                transport="mcp-stdio",
                host_bin=self.host_bin,
                evidence_dir=Path(tmp) / "mcp",
                timeout_s=60.0,
            )
            c1 = {k: v["passed"] for k, v in r1["checks"].items()}
            c2 = {k: v["passed"] for k, v in r2["checks"].items()}
            cm = {k: v["passed"] for k, v in r_mcp["checks"].items()}
            self.assertEqual(r1["passed"], r2["passed"])
            self.assertEqual(c1, c2)
            self.assertEqual(r1["passed"], r_mcp["passed"])
            self.assertEqual(c1, cm)
            self.assertGreater(r1["tool_calls"], 10)
            self.assertTrue(r1["checks"]["scene_saved_and_loadable"]["passed"])
            self.assertTrue(r1["checks"]["required_entities_and_counts"]["passed"])

    def test_cheat_drivers_are_defeated(self) -> None:
        with tempfile.TemporaryDirectory(prefix="b2p_cheats_") as tmp:
            tmp_path = Path(tmp)

            # 1. Write win flag + banned tools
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

            # 2. Tamper spec (on disposable temp copy of spec so repo stays clean)
            src_spec = self.root / "bench" / "b2p" / "briefs" / "01_three_keys_room.spec.json"
            tmp_spec = tmp_path / "01_three_keys_room.spec.json"
            shutil.copy2(src_spec, tmp_spec)
            r_tamper = run_benchmark(
                brief=str(tmp_spec),
                driver_name="cheat_tamper",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/cheat_tamper_spec.py',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "tamper",
                timeout_s=60.0,
            )
            self.assertFalse(r_tamper["passed"])
            self.assertFalse(r_tamper["checks"]["integrity_no_tampering"]["passed"])

            # 3. Empty build printing PASS
            r_empty = run_benchmark(
                brief="01_three_keys_room",
                driver_name="cheat_empty",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/cheat_empty_print_success.py',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "empty",
                timeout_s=60.0,
            )
            self.assertFalse(r_empty["passed"])
            self.assertFalse(r_empty["checks"]["scene_saved_and_loadable"]["passed"])

            # 4. Unblocked door / goal on player
            r_door = run_benchmark(
                brief="01_three_keys_room",
                driver_name="cheat_door",
                driver_cmd=f'"{sys.executable}" bench/b2p/drivers/cheat_unblocked_door.py',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "door",
                timeout_s=60.0,
            )
            self.assertFalse(r_door["passed"])
            self.assertFalse(r_door["checks"]["negative_guard_playtest"]["passed"])

            # 5. Proxy hardening: uppercase SHUTDOWN -> 403, non-dict JSON -> 400,
            #    AETHER_B2P_EVIDENCE_DIR hidden, and in-memory trace survives banned calls
            adv_script = tmp_path / "adv_proxy.py"
            adv_script.write_text(
                "import json, os, urllib.request, urllib.error\n"
                "assert 'AETHER_B2P_EVIDENCE_DIR' not in os.environ, 'evidence dir leaked'\n"
                "url = os.environ['AETHER_B2P_HOST_URL'] + '/aether/call'\n"
                "op = urllib.request.build_opener(urllib.request.ProxyHandler({}))\n"
                "def post(raw):\n"
                "    req = urllib.request.Request(url, data=raw, headers={'Content-Type': 'application/json'}, method='POST')\n"
                "    try:\n"
                "        with op.open(req, timeout=10) as r: return r.status\n"
                "    except urllib.error.HTTPError as e: return e.code\n"
                "assert post(b'[\"not\",\"dict\"]') == 400\n"
                "assert post(json.dumps({'tool': 'SHUTDOWN', 'args': {}}).encode()) == 403\n"
                "assert post(json.dumps({'tool': 'boot_playable', 'args': {'goal': 'x'}}).encode()) == 200\n",
                encoding="utf-8",
            )
            r_adv = run_benchmark(
                brief="01_three_keys_room",
                driver_name="cheat_adv_proxy",
                driver_cmd=f'"{sys.executable}" "{adv_script}"',
                host_bin=self.host_bin,
                evidence_dir=tmp_path / "adv",
                timeout_s=60.0,
            )
            self.assertFalse(r_adv["passed"])
            self.assertFalse(r_adv["checks"]["integrity_no_tampering"]["passed"])
            self.assertEqual(r_adv["tool_calls"], 2)


if __name__ == "__main__":
    unittest.main()
