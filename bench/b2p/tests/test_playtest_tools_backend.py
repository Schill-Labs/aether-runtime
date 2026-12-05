"""Unit tests for PlaytestToolsBackend (playtest_run / capture_frame / query_screen adapter)."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path
from typing import Any

from bench.b2p.playtest_backend import (
    PLAYTEST_FIXED_DT,
    PlaytestToolsBackend,
    _steps_to_playtest_timeline,
)


class _FakeHost:
    def __init__(self, responses: dict[str, dict[str, Any]], capture_out: Path | None = None) -> None:
        self.responses = responses
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.capture_out = capture_out

    def call_tool(self, tool: str, args: dict[str, Any]) -> dict[str, Any]:
        self.calls.append((tool, args))
        if tool == "capture_frame" and self.capture_out is not None:
            self.capture_out.parent.mkdir(parents=True, exist_ok=True)
            self.capture_out.write_bytes(b"\x89PNG\r\n\x1a\nfake")
        return self.responses.get(tool, {"ok": True, "result": {}})


class PlaytestToolsBackendTests(unittest.TestCase):
    def test_steps_to_playtest_timeline_uses_engine_fixed_dt(self) -> None:
        steps = [
            {"op": "set_camera", "yaw": 0.0},
            {"op": "inject_key", "key": "KeyW", "down": True},
            {"op": "sim_step", "seconds": 0.0625, "repeat": 8},
            {"op": "inject_key", "key": "KeyW", "down": False},
        ]
        inputs, ticks, dt = _steps_to_playtest_timeline(steps)
        expected_ticks = int(round((0.0625 * 8) / PLAYTEST_FIXED_DT))
        self.assertAlmostEqual(dt, PLAYTEST_FIXED_DT, places=6)
        self.assertEqual(ticks, expected_ticks)
        self.assertEqual(len(inputs), 1)
        self.assertEqual(inputs[0]["start_tick"], 0)
        self.assertEqual(inputs[0]["end_tick"], expected_ticks)
        self.assertEqual(inputs[0]["keys"], ["KeyW"])

    def test_run_scripted_input_delegates_to_playtest_run_and_computes_deltas(self) -> None:
        fake_host = _FakeHost(
            {
                "native_scene_graph": {
                    "ok": True,
                    "result": {
                        "entities": [
                            {"id": 1, "name": "player", "tags": ["player"], "pos": [0.0, 0.0, 4.0]},
                            {"id": 2, "name": "key_1", "tags": ["key"], "pos": [-3.5, 0.5, 0.0]},
                        ]
                    },
                },
                "observe": {
                    "ok": True,
                    "result": {
                        "total_objects": 2,
                        "objects": [
                            {"id": 1, "name": "player", "tags": ["player"], "position": {"x": 0.0, "y": 0.0, "z": 4.0}},
                            {"id": 2, "name": "key_1", "tags": ["key"], "position": {"x": -3.5, "y": 0.5, "z": 0.0}},
                        ],
                    },
                },
                "world_hash": {"ok": True, "result": {"hash": "hash_before"}},
                "bb_get": {"ok": True, "result": {"value": None}},
                "native_script": {"ok": True, "result": {"vars": {"keys_collected": 0}}},
                "playtest_run": {
                    "ok": True,
                    "result": {
                        "passed": True,
                        "player_found": True,
                        "outcome": "won",
                        "world_hash": "hash_after",
                        "game_vars": {"keys_collected": 3, "door_open": True, "won": True},
                        "final_entities": [
                            {"id": 1, "name": "player", "tags": ["player"], "position": [0.0, 0.0, -7.0]},
                            {"id": 6, "name": "exit_goal", "tags": ["goal"], "position": [0.0, 0.5, -7.0]},
                        ],
                    },
                },
            }
        )
        backend = PlaytestToolsBackend(fake_host)  # type: ignore[arg-type]
        res = backend.run_scripted_input(
            [
                {"op": "set_camera", "yaw": 0.0},
                {"op": "inject_key", "key": "KeyW", "down": True},
                {"op": "sim_step", "seconds": 0.0625, "repeat": 8},
                {"op": "inject_key", "key": "KeyW", "down": False},
            ],
            goal_tag="goal",
            goal_radius=1.5,
        )
        self.assertTrue(res.ok)
        self.assertTrue(res.won)
        self.assertFalse(res.won_before)
        self.assertEqual(res.state_deltas.get("keys_collected"), 3.0)
        self.assertEqual(res.world_hash_before, "hash_before")
        self.assertEqual(res.world_hash_after, "hash_after")
        self.assertAlmostEqual(res.player_moved_m, 11.0, places=3)
        self.assertAlmostEqual(res.goal_dist or 99.0, 0.5, places=3)
        self.assertTrue(any(t == "playtest_run" for t, _ in fake_host.calls))

    def test_capture_frame_and_query_screen_delegate_to_eyes_tools(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            out_png = Path(td) / "frame.png"
            fake_host = _FakeHost(
                {
                    "capture_frame": {"ok": True, "result": {"path": str(out_png)}},
                    "query_screen": {"ok": True, "result": {"visible_entities": [{"name": "player"}]}},
                },
                capture_out=out_png,
            )
            backend = PlaytestToolsBackend(fake_host)  # type: ignore[arg-type]
            cap = backend.capture_frame(out_png)
            self.assertTrue(cap.ok)
            self.assertTrue(cap.supported)
            qs = backend.query_screen({"min_coverage_pct": 0.5})
            self.assertTrue(qs.ok)
            self.assertTrue(qs.supported)
            self.assertEqual(qs.data["visible_entities"][0]["name"], "player")


if __name__ == "__main__":
    unittest.main()
