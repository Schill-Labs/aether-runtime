#!/usr/bin/env python3
"""Reproducible independent Challenger verification for One World Brief 01.

Runs 6 adversarial scenarios against a saved Brief 01 `.aether` scene in fresh
`aether-host` processes, captures an interior room PNG, and writes a sanitized
`challenger_report.json` beside the evidence.

Usage:
    python -m bench.b2p.challenger_oneworld \
        --scene evidence/agent/oneworld/2026-12-04/b1_http_run1/scene.aether \
        --out-dir evidence/agent/oneworld/2026-12-04
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
from pathlib import Path
from typing import Any

from .host_client import AetherHostProcess, repo_root, resolve_host_binary, sanitize_obj_for_repo
from .playtest_backend import PLAYTEST_FIXED_DT, PlaytestToolsBackend


def _get_player_pos(host: AetherHostProcess) -> list[float]:
    r = host.call_tool("observe", {"tag": "player", "limit": 10, "compact": False})
    objs = (r.get("result") or {}).get("objects") or []
    if not objs:
        raise RuntimeError("observe(tag='player') returned no player entity")
    p = objs[0]["position"]
    return [round(float(p["x"]), 4), round(float(p["y"]), 4), round(float(p["z"]), 4)]


def _get_bb(host: AetherHostProcess, key: str) -> Any:
    r = host.call_tool("bb_get", {"key": key})
    return (r.get("result") or {}).get("value")


def _hold_and_step(host: AetherHostProcess, keys: list[str], seconds: float, repeat: int) -> None:
    for code in keys:
        host.call_tool("inject_key", {"code": code, "down": True})
    for _ in range(repeat):
        host.call_tool("sim_step", {"seconds": seconds})
    for code in keys:
        host.call_tool("inject_key", {"code": code, "down": False})


def run_challenger(scene_path: Path, out_dir: Path, spec_path: Path, host_bin: Path | None = None) -> dict[str, Any]:
    root = repo_root()
    resolved_bin = host_bin.resolve() if host_bin is not None else resolve_host_binary(root)
    scene_abs = scene_path.resolve()
    out_abs = out_dir.resolve()
    out_abs.mkdir(parents=True, exist_ok=True)
    spec = json.loads(spec_path.read_text(encoding="utf-8"))

    try:
        scene_rel = scene_abs.relative_to(root).as_posix()
    except ValueError:
        scene_rel = scene_path.as_posix()
    try:
        out_rel = out_abs.relative_to(root).as_posix()
    except ValueError:
        out_rel = out_dir.as_posix()

    report: dict[str, Any] = {
        "generator": "bench/b2p/challenger_oneworld.py",
        "command": f"python -m bench.b2p.challenger_oneworld --scene {scene_rel} --out-dir {out_rel}",
        "scene": scene_rel,
        "playtest_fixed_dt": PLAYTEST_FIXED_DT,
        "checks": {},
    }

    with tempfile.TemporaryDirectory(prefix="aether_challenger_") as td:
        td_path = Path(td)
        mid_path = td_path / "mid_game.aether"

        with AetherHostProcess(resolved_bin, cwd=root) as host:
            # Capture clear interior PNG from inside the room before any playtest
            if not host.call_tool("native_load_aether", {"path": str(scene_abs)}).get("ok"):
                raise RuntimeError(f"failed to load scene: {scene_abs}")
            host.call_tool(
                "native_render_config",
                {
                    "camera": {
                        "eye": [4.6, 3.2, 4.6],
                        "target": [0.0, 0.7, -2.5],
                        "up": [0.0, 1.0, 0.0],
                        "fovy_deg": 64.0,
                    }
                },
            )
            cap_out = out_abs / "brief01_room.png"
            cap_r = host.call_tool("native_capture_png", {"frames": 2, "path": str(cap_out)})
            report["brief01_room_png"] = {
                "ok": bool(cap_r.get("ok")),
                "path": f"{out_rel}/brief01_room.png",
                "bytes": cap_out.stat().st_size if cap_out.is_file() else 0,
            }

            # (a) 45-degree angled wall walk (KeyW + KeyA) -> slides without tunneling outside [-6, 6]
            host.call_tool("native_load_aether", {"path": str(scene_abs)})
            host.call_tool("set_camera", {"yaw": 0.0})
            host.call_tool("set_control_mode", {"mode": "character"})
            _hold_and_step(host, ["KeyW", "KeyA"], 0.1, 30)
            pos_a = _get_player_pos(host)
            passed_a = (-6.0 <= pos_a[0] <= 6.0) and (-6.0 <= pos_a[2] <= 6.0)
            report["checks"]["angled_wall_walk_45deg"] = {"passed": passed_a, "end_pos": pos_a}

            # (b) High speed (120 m/s => 2.0 m raw displacement per FIXED_DT tick, 5x wall thickness)
            #     against west wall & closed door -> swept collision prevents tunneling
            host.call_tool("native_load_aether", {"path": str(scene_abs)})
            host.call_tool("set_camera", {"yaw": 0.0})
            host.call_tool("set_control_mode", {"mode": "character", "speed": 120.0})
            _hold_and_step(host, ["KeyA"], 0.5, 4)
            pos_b_wall = _get_player_pos(host)

            host.call_tool("native_load_aether", {"path": str(scene_abs)})
            host.call_tool("set_camera", {"yaw": 0.0})
            host.call_tool("set_control_mode", {"mode": "character", "speed": 120.0})
            _hold_and_step(host, ["KeyW"], 0.5, 4)
            pos_b_door = _get_player_pos(host)
            passed_b = (pos_b_wall[0] > -6.0) and (pos_b_door[2] > -5.5) and not bool(_get_bb(host, "won"))
            report["checks"]["high_speed_large_dt_no_tunnel"] = {
                "passed": passed_b,
                "speed_mps": 120.0,
                "single_tick_displacement_m": round(120.0 * PLAYTEST_FIXED_DT, 4),
                "wall_pos": pos_b_wall,
                "door_pos": pos_b_door,
            }

            # (c) Mid-game save after collecting Key 1 + (d) double-collect prevention
            host.call_tool("native_load_aether", {"path": str(scene_abs)})
            host.call_tool("set_camera", {"yaw": 0.0})
            host.call_tool("set_control_mode", {"mode": "character"})
            _hold_and_step(host, ["KeyW"], 0.0625, 8)
            _hold_and_step(host, ["KeyA"], 0.0625, 7)
            k_mid = _get_bb(host, "keys_collected")

            # Walk back and forth over Key 1's former location
            _hold_and_step(host, ["KeyD"], 0.0625, 2)
            _hold_and_step(host, ["KeyA"], 0.0625, 2)
            k_after_revisit = _get_bb(host, "keys_collected")
            report["checks"]["double_key_collect_prevented"] = {
                "passed": (k_mid == 1 and k_after_revisit == 1),
                "keys_mid": k_mid,
                "keys_after_revisit": k_after_revisit,
            }
            if not host.call_tool("native_save_aether", {"path": str(mid_path)}).get("ok"):
                raise RuntimeError("mid-game native_save_aether failed")

        # Fresh second host for mid-game reload + 2-key guard + completion + PlaytestToolsBackend live check
        with AetherHostProcess(resolved_bin, cwd=root) as host2:
            if not host2.call_tool("native_load_aether", {"path": str(mid_path)}).get("ok"):
                raise RuntimeError("mid-game native_load_aether failed")
            k_reloaded = _get_bb(host2, "keys_collected")
            host2.call_tool("set_camera", {"yaw": 0.0})
            host2.call_tool("set_control_mode", {"mode": "character"})

            # (e) Collect Key 2 only (now 2 keys), then walk straight north into locked door -> must block
            _hold_and_step(host2, ["KeyD"], 0.0625, 7)
            _hold_and_step(host2, ["KeyW"], 0.0625, 3)
            _hold_and_step(host2, ["KeyW"], 0.0625, 12)
            k_two = _get_bb(host2, "keys_collected")
            door_two = bool(_get_bb(host2, "door_open"))
            won_two = bool(_get_bb(host2, "won"))
            pos_two = _get_player_pos(host2)
            report["checks"]["two_key_door_stays_locked"] = {
                "passed": (k_two == 2 and not door_two and not won_two and pos_two[2] > -5.5),
                "keys": k_two,
                "door_open": door_two,
                "won": won_two,
                "pos": pos_two,
            }

            # Reload mid_game.aether and complete Key 2 + Key 3 + open door + exit goal
            host2.call_tool("native_load_aether", {"path": str(mid_path)})
            host2.call_tool("set_camera", {"yaw": 0.0})
            host2.call_tool("set_control_mode", {"mode": "character"})
            for key, secs, reps in [
                ("KeyD", 0.0625, 7),
                ("KeyW", 0.0625, 3),
                ("KeyS", 0.0625, 3),
                ("KeyD", 0.0625, 7),
                ("KeyA", 0.0625, 7),
                ("KeyW", 0.0625, 14),
            ]:
                _hold_and_step(host2, [key], secs, reps)
            k_final = _get_bb(host2, "keys_collected")
            door_final = bool(_get_bb(host2, "door_open"))
            won_final = bool(_get_bb(host2, "won"))
            report["checks"]["mid_game_save_reload_complete"] = {
                "passed": (k_reloaded == 1 and k_final == 3 and door_final and won_final),
                "keys_after_reload": k_reloaded,
                "keys_final": k_final,
                "door_open": door_final,
                "won": won_final,
            }

            # (f) Direct PlaytestToolsBackend verification using canonical PLAYTEST_FIXED_DT
            ptb = PlaytestToolsBackend(host2)
            load_r = ptb.load_scene(scene_abs)
            guard_r = ptb.run_scripted_input(spec["guard_playtest"]["steps"], goal_tag="goal", goal_radius=1.5)
            ptb.load_scene(scene_abs)
            win_r = ptb.run_scripted_input(spec["win_playtest"]["steps"], goal_tag="goal", goal_radius=1.5)
            ptb.load_scene(scene_abs)
            tmp_cap = out_abs / "_ptb_capture_tmp.png"
            cap_ptb = ptb.capture_frame(tmp_cap)
            qs_ptb = ptb.query_screen({"min_coverage_pct": 0.1})
            if tmp_cap.is_file():
                tmp_cap.unlink()
            qs_data = qs_ptb.data or {}
            vis_count = int(qs_data.get("visible_count", len(qs_data.get("entities") or [])))
            report["checks"]["playtest_tools_backend_live"] = {
                "passed": bool(
                    load_r.ok
                    and guard_r.ok
                    and not guard_r.won
                    and win_r.ok
                    and win_r.won
                    and win_r.state_deltas.get("keys_collected", 0) >= 3
                    and cap_ptb.ok
                    and qs_ptb.ok
                    and vis_count > 0
                ),
                "guard_won": guard_r.won,
                "win_won": win_r.won,
                "win_keys_delta": win_r.state_deltas.get("keys_collected"),
                "capture_frame_ok": cap_ptb.ok,
                "query_screen_ok": qs_ptb.ok,
                "query_screen_visible_count": vis_count,
            }

    report["all_passed"] = all(bool(v.get("passed")) for v in report["checks"].values())
    sanitized = sanitize_obj_for_repo(report, root)
    out_json = out_abs / "challenger_report.json"
    out_json.write_text(json.dumps(sanitized, indent=2) + "\n", encoding="utf-8")
    return sanitized


def main() -> int:
    parser = argparse.ArgumentParser(description="Run One World adversarial Challenger checks.")
    parser.add_argument(
        "--scene",
        default="evidence/agent/oneworld/2026-12-04/b1_http_run1/scene.aether",
        help="Path to saved Brief 01 .aether scene",
    )
    parser.add_argument(
        "--out-dir",
        default="evidence/agent/oneworld/2026-12-04",
        help="Directory to write challenger_report.json and brief01_room.png",
    )
    parser.add_argument(
        "--spec",
        default="bench/b2p/briefs/01_three_keys_room.spec.json",
        help="Path to Brief 01 spec JSON",
    )
    parser.add_argument("--host-bin", default=None, help="Optional explicit path to aether-host binary")
    args = parser.parse_args()

    root = repo_root()
    scene_p = Path(args.scene) if Path(args.scene).is_absolute() else (root / args.scene)
    out_p = Path(args.out_dir) if Path(args.out_dir).is_absolute() else (root / args.out_dir)
    spec_p = Path(args.spec) if Path(args.spec).is_absolute() else (root / args.spec)
    host_p = Path(args.host_bin) if args.host_bin else None

    report = run_challenger(scene_p, out_p, spec_p, host_bin=host_p)
    print(json.dumps(report, indent=2))
    return 0 if report.get("all_passed") else 1


if __name__ == "__main__":
    raise SystemExit(main())
