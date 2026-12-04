#!/usr/bin/env python3
"""End-to-end HTTP /aether/call verification of all 7 Agent Eyes & Proof capabilities.

Saves all rendered PNGs, G-buffers, heat maps, recordings, timings, and summary JSON
under evidence/agent/eyes/<date>/ using project-relative paths only.
"""

import argparse
import json
import socket
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DATE = "2026-12-04"


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def git_commit_hash() -> str:
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "HEAD"],
            cwd=str(REPO_ROOT),
            text=True,
            stderr=subprocess.DEVNULL,
        )
        return out.strip()
    except Exception:
        return "unknown"


def http_get_json(url: str, timeout: float = 5.0):
    req = urllib.request.Request(url, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.status, json.loads(resp.read().decode("utf-8"))


def call_tool(base_url: str, tool: str, args: dict, timeout: float = 45.0):
    payload = json.dumps({"tool": tool, "args": args}).encode("utf-8")
    req = urllib.request.Request(
        f"{base_url}/aether/call",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            body = json.loads(resp.read().decode("utf-8"))
            ms = round((time.perf_counter() - t0) * 1000.0, 3)
            return resp.status, body, ms
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        ms = round((time.perf_counter() - t0) * 1000.0, 3)
        try:
            body = json.loads(raw)
        except Exception:
            body = {"ok": False, "error": raw}
        return e.code, body, ms


def must_call(base_url: str, tool: str, args: dict):
    st, body, ms = call_tool(base_url, tool, args)
    if st != 200 or not body.get("ok"):
        raise AssertionError(f"POST /aether/call tool='{tool}' failed (HTTP {st}): {body}")
    return body["result"], ms


def wait_ready(base_url: str, timeout_s: float = 30.0):
    deadline = time.time() + timeout_s
    last_err = None
    while time.time() < deadline:
        try:
            st, body = http_get_json(f"{base_url}/health", timeout=2.0)
            if st == 200:
                return body
        except Exception as e:
            last_err = str(e)
        time.sleep(0.1)
    raise RuntimeError(f"aether-host did not become ready at {base_url}: {last_err}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default="target/debug/aether-host.exe")
    parser.add_argument("--date", default=DEFAULT_DATE)
    args = parser.parse_args()

    bin_path = (REPO_ROOT / args.bin).resolve()
    if not bin_path.is_file():
        print(f"ERROR: aether-host binary not found at {args.bin}", file=sys.stderr)
        sys.exit(2)

    ev_rel = f"evidence/agent/eyes/{args.date}"
    ev_dir = REPO_ROOT / ev_rel
    ev_dir.mkdir(parents=True, exist_ok=True)

    port = find_free_port()
    base_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [str(bin_path), "--agent-http", f"127.0.0.1:{port}", "--vulkan", "--width", "640", "--height", "360"],
        cwd=str(REPO_ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )

    try:
        health = wait_ready(base_url)
        if health.get("gpu") is not True:
            raise AssertionError(f"GPU path did not run (no silent early return): health={health}")

        # ------------------------------------------------------------------
        # 1. Real asset scene: Lantern.glb -> capture_frame, capture_buffers, query_screen, pick
        # ------------------------------------------------------------------
        lantern_import, lantern_import_ms = must_call(
            base_url,
            "native_import_asset",
            {"path": "public/scenes/photoreal-studio/Lantern.glb", "normalize_extent": 4.0},
        )
        assert lantern_import["imported"]["triangles"] > 1000

        cap_640, cap_640_http_ms = must_call(
            base_url,
            "capture_frame",
            {"camera": "active", "width": 640, "height": 360, "path": f"{ev_rel}/lantern_640x360.png"},
        )
        assert cap_640["gpu"] is True
        assert cap_640["png_bytes"] > 1000
        assert len(cap_640["sha256"]) == 64

        cap_320, cap_320_http_ms = must_call(
            base_url,
            "capture_frame",
            {
                "camera": {"eye": [2.2, 2.0, 4.0], "target": [0.0, 1.5, 0.0], "fovy_deg": 45.0},
                "width": 320,
                "height": 180,
                "path": f"{ev_rel}/lantern_320x180_custom_cam.png",
            },
        )
        assert cap_320["gpu"] is True
        assert cap_320["width"] == 320 and cap_320["height"] == 180
        assert cap_320["sha256"] != cap_640["sha256"]

        bufs_lantern, bufs_http_ms = must_call(
            base_url,
            "capture_buffers",
            {"camera": "active", "width": 640, "height": 360, "out_dir": f"{ev_rel}/buffers_lantern"},
        )
        assert bufs_lantern["gpu"] is True
        assert bufs_lantern["visible_entity_count"] >= 1
        assert bufs_lantern["buffers"]["depth"]["valid_pixels"] > 1000

        qs_lantern, qs_lantern_http_ms = must_call(
            base_url,
            "query_screen",
            {"camera": "active", "width": 640, "height": 360},
        )
        assert qs_lantern["gpu"] is True
        assert qs_lantern["visible_count"] >= 1
        top_ent = qs_lantern["entities"][0]
        top_eid = top_ent["entity_id"]
        # Pick the median occupied pixel of the lantern entity from the ID buffer (handles concave meshes like Lantern.glb)
        lantern_raw = (ev_dir / "buffers_lantern" / "object_id.u64").read_bytes()
        lantern_ids = struct.unpack(f"<{640 * 360}Q", lantern_raw)
        occupied = [i for i, v in enumerate(lantern_ids) if v == top_eid]
        assert len(occupied) == top_ent["pixel_count"] and len(occupied) > 0
        mid_idx = occupied[len(occupied) // 2]
        pick_x = mid_idx % 640
        pick_y = mid_idx // 640

        pick_hit, pick_hit_http_ms = must_call(
            base_url,
            "pick",
            {"x": pick_x, "y": pick_y, "camera": "active", "width": 640, "height": 360},
        )
        assert pick_hit["gpu"] is True
        assert pick_hit["hit"] is True
        assert pick_hit["entity_id"] is not None
        assert pick_hit["world_position"] is not None
        assert pick_hit["material"] is not None

        pick_sky, pick_sky_http_ms = must_call(
            base_url,
            "pick",
            {"x": 2, "y": 2, "camera": "active", "width": 640, "height": 360},
        )
        assert pick_sky["hit"] is False

        # ------------------------------------------------------------------
        # 2. Ground-truth query_screen + occlusion + compare_image
        # ------------------------------------------------------------------
        must_call(base_url, "clear", {})
        must_call(base_url, "native_scene_graph", {
            "action": "spawn", "name": "front_box", "pos": [0.0, 0.0, 0.0], "scale": [2.0, 2.0, 2.0], "preset": "gold_emit"
        })
        must_call(base_url, "native_scene_graph", {
            "action": "spawn", "name": "side_box", "pos": [3.2, 0.0, 0.0], "scale": [1.2, 1.2, 1.2], "preset": "teal_glass"
        })
        must_call(base_url, "native_scene_graph", {
            "action": "spawn", "name": "hidden_box", "pos": [0.0, 0.0, -4.0], "scale": [1.0, 1.0, 1.0], "preset": "metal_dark"
        })
        sg_nodes = must_call(base_url, "native_scene_graph", {"action": "inspect"})[0]["nodes"]
        by_name = {n["name"]: n["id"] for n in sg_nodes}
        front_id = by_name["front_box"]
        side_id = by_name["side_box"]
        hidden_id = by_name["hidden_box"]

        gt_cam = {"eye": [0.0, 0.0, 6.0], "target": [0.0, 0.0, 0.0], "fovy_deg": 50.0}
        gt_bufs, _ = must_call(
            base_url,
            "capture_buffers",
            {"camera": gt_cam, "width": 640, "height": 360, "out_dir": f"{ev_rel}/buffers_gt"},
        )
        gt_qs, gt_qs_http_ms = must_call(
            base_url,
            "query_screen",
            {"camera": gt_cam, "width": 640, "height": 360},
        )
        gt_ents = {e["entity_id"]: e for e in gt_qs["entities"]}
        assert front_id in gt_ents, "front_box must be visible"
        assert side_id in gt_ents, "side_box must be visible"
        assert hidden_id not in gt_ents, "hidden_box must be occluded in ID buffer"

        # Verify query_screen bit-for-bit against raw object_id.u64
        raw_id_bytes = (ev_dir / "buffers_gt" / "object_id.u64").read_bytes()
        assert len(raw_id_bytes) == 640 * 360 * 8
        raw_ids = struct.unpack(f"<{640 * 360}Q", raw_id_bytes)
        raw_front_px = sum(1 for v in raw_ids if v == front_id)
        raw_side_px = sum(1 for v in raw_ids if v == side_id)
        raw_hidden_px = sum(1 for v in raw_ids if v == hidden_id)
        assert raw_hidden_px == 0
        assert gt_ents[front_id]["pixel_count"] == raw_front_px
        assert gt_ents[side_id]["pixel_count"] == raw_side_px

        gt_pick_center, _ = must_call(
            base_url,
            "pick",
            {"x": 320, "y": 180, "camera": gt_cam, "width": 640, "height": 360},
        )
        assert gt_pick_center["hit"] is True
        assert gt_pick_center["entity_id"] == front_id
        assert abs(gt_pick_center["world_position"][2] - 1.0) < 0.05
        assert gt_pick_center["world_normal"][2] > 0.99

        # compare_image: before vs identical vs moved side_box
        must_call(base_url, "capture_frame", {"camera": gt_cam, "width": 640, "height": 360, "path": f"{ev_rel}/compare_ref.png"})
        must_call(base_url, "capture_frame", {"camera": gt_cam, "width": 640, "height": 360, "path": f"{ev_rel}/compare_same.png"})
        cmp_same, cmp_same_ms = must_call(
            base_url,
            "compare_image",
            {
                "captured_path": f"{ev_rel}/compare_same.png",
                "reference_path": f"{ev_rel}/compare_ref.png",
                "heatmap_path": f"{ev_rel}/compare_heatmap_same.png",
            },
        )
        assert cmp_same["ssim"] >= 0.9999 and cmp_same["mae"] == 0.0

        must_call(base_url, "native_scene_graph", {"action": "set_transform", "id": side_id, "pos": [-3.2, 0.5, 0.0]})
        must_call(base_url, "capture_frame", {"camera": gt_cam, "width": 640, "height": 360, "path": f"{ev_rel}/compare_moved.png"})
        cmp_diff, cmp_diff_ms = must_call(
            base_url,
            "compare_image",
            {
                "captured_path": f"{ev_rel}/compare_moved.png",
                "reference_path": f"{ev_rel}/compare_ref.png",
                "heatmap_path": f"{ev_rel}/compare_heatmap_moved.png",
                "grid_cols": 8,
                "grid_rows": 8,
                "top_k": 5,
            },
        )
        assert cmp_diff["ssim"] < 0.995
        assert cmp_diff["changed_pixel_pct"] > 0.5
        assert len(cmp_diff["top_regions"]) == 5

        # ------------------------------------------------------------------
        # 3. Proof: playtest_run (pass, 10x determinism, broken-no-goal, broken-blocked) + playtest_replay
        # ------------------------------------------------------------------
        pass_args = {
            "scene": "public/scenes/agent_demo.json",
            "ticks": 180,
            "dt": 1.0 / 60.0,
            "seed": 42,
            "inputs": [{"start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0}],
            "assertions": [
                {"kind": "entity_exists", "entity": "goal_orb", "expected": True},
                {"kind": "position_in_bounds", "entity": "player_start", "min": [-2.0, -0.5, -10.0], "max": [2.0, 2.0, -6.0]},
                {"kind": "health", "entity": "player_start", "op": "eq", "value": 100.0},
                {"kind": "event_fired", "event": "goal_reached", "expected": True, "min_count": 1},
                {"kind": "outcome", "expected": "won"},
            ],
            "record_path": f"{ev_rel}/orb_rush_recording.json",
        }
        pt_pass, pt_pass_http_ms = must_call(base_url, "playtest_run", pass_args)
        assert pt_pass["passed"] is True
        assert pt_pass["outcome"] == "won"

        # Determinism: 10 runs -> 1 unique hash
        det_hashes = [pt_pass["world_hash"]]
        for _ in range(9):
            r, _ = must_call(base_url, "playtest_run", pass_args)
            det_hashes.append(r["world_hash"])
        assert len(set(det_hashes)) == 1, f"Determinism violated: {set(det_hashes)}"

        # Broken #1: remove goal_orb
        must_call(base_url, "boot_playable", {"goal": "orb rush"})
        nodes = must_call(base_url, "native_scene_graph", {"action": "inspect"})[0]["nodes"]
        goal_id = next(n["id"] for n in nodes if n["name"] == "goal_orb")
        must_call(base_url, "native_scene_graph", {"action": "delete", "id": goal_id})
        pt_no_goal, _ = must_call(
            base_url,
            "playtest_run",
            {
                "scene": "current",
                "ticks": 180,
                "inputs": [{"start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0}],
                "assertions": [
                    {"kind": "entity_exists", "entity": "goal_orb", "expected": True},
                    {"kind": "event_fired", "event": "goal_reached", "expected": True},
                    {"kind": "outcome", "expected": "won"},
                ],
            },
        )
        assert pt_no_goal["passed"] is False and pt_no_goal["outcome"] == "playing"

        # Broken #2: block path with solid wall
        must_call(base_url, "boot_playable", {"goal": "orb rush"})
        must_call(
            base_url,
            "native_scene_graph",
            {
                "action": "spawn",
                "name": "blocker_wall",
                "pos": [0.0, 0.5, 2.0],
                "scale": [6.0, 3.0, 1.0],
                "tags": ["wall", "solid"],
            },
        )
        pt_blocked, _ = must_call(
            base_url,
            "playtest_run",
            {
                "scene": "current",
                "ticks": 180,
                "inputs": [{"start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0}],
                "assertions": [
                    {"kind": "event_fired", "event": "goal_reached", "expected": True},
                    {"kind": "outcome", "expected": "won"},
                ],
            },
        )
        assert pt_blocked["passed"] is False and pt_blocked["outcome"] == "playing"
        assert any(e["name"] == "collision" and e.get("entity") == "blocker_wall" for e in pt_blocked["events"])

        # playtest_replay: exact match
        rep_ok, rep_ok_http_ms = must_call(
            base_url,
            "playtest_replay",
            {"recording_path": f"{ev_rel}/orb_rush_recording.json"},
        )
        assert rep_ok["matched"] is True and rep_ok["diverged_tick"] is None

        # playtest_replay: diverging against blocked scene override ("current")
        rep_div, rep_div_http_ms = must_call(
            base_url,
            "playtest_replay",
            {"recording_path": f"{ev_rel}/orb_rush_recording.json", "scene_override": "current"},
        )
        assert rep_div["matched"] is False and rep_div["diverged_tick"] is not None

        result = {
            "date": args.date,
            "commit": git_commit_hash(),
            "command": f"python tools/agent_eyes/verify_eyes_and_proof.py --date {args.date}",
            "gpu": {
                "active": health.get("gpu"),
                "adapter": health.get("adapter"),
                "backend": health.get("backend"),
            },
            "timings_ms": {
                "capture_frame_640x360_engine_ms": cap_640["frame_ms"],
                "capture_frame_640x360_http_ms": cap_640_http_ms,
                "capture_frame_320x180_custom_engine_ms": cap_320["frame_ms"],
                "capture_frame_320x180_custom_http_ms": cap_320_http_ms,
                "capture_buffers_640x360_engine_ms": bufs_lantern["frame_ms"],
                "capture_buffers_640x360_http_ms": bufs_http_ms,
                "query_screen_640x360_http_ms": qs_lantern_http_ms,
                "pick_hit_http_ms": pick_hit_http_ms,
                "pick_sky_http_ms": pick_sky_http_ms,
                "compare_image_same_ms": cmp_same["elapsed_ms"],
                "compare_image_diff_ms": cmp_diff["elapsed_ms"],
                "playtest_run_180ticks_total_ms": pt_pass["frame_time_stats"]["total_ms"],
                "playtest_run_180ticks_http_ms": pt_pass_http_ms,
                "playtest_replay_180ticks_total_ms": rep_ok["frame_time_stats"]["total_ms"],
                "playtest_replay_180ticks_http_ms": rep_ok_http_ms,
            },
            "capabilities": {
                "capture_frame": {
                    "lantern_640x360": cap_640,
                    "lantern_320x180_custom_cam": cap_320,
                },
                "capture_buffers": {
                    "lantern": bufs_lantern,
                },
                "query_screen": {
                    "lantern_visible_count": qs_lantern["visible_count"],
                    "ground_truth_occlusion_check": {
                        "front_id": front_id,
                        "front_pixels_reported": gt_ents[front_id]["pixel_count"],
                        "front_pixels_raw_id_buffer": raw_front_px,
                        "front_bbox_px": gt_ents[front_id]["bbox_px"],
                        "front_coverage_pct": gt_ents[front_id]["coverage_pct"],
                        "side_id": side_id,
                        "side_pixels_reported": gt_ents[side_id]["pixel_count"],
                        "side_pixels_raw_id_buffer": raw_side_px,
                        "hidden_id": hidden_id,
                        "hidden_in_query_screen": hidden_id in gt_ents,
                        "hidden_pixels_raw_id_buffer": raw_hidden_px,
                    },
                },
                "pick": {
                    "lantern_hit": pick_hit,
                    "lantern_sky_miss": pick_sky,
                    "ground_truth_front_box_center": gt_pick_center,
                },
                "compare_image": {
                    "identical": cmp_same,
                    "moved_box": cmp_diff,
                },
                "playtest_run": {
                    "passing_orb_rush": {
                        "passed": pt_pass["passed"],
                        "outcome": pt_pass["outcome"],
                        "world_hash": pt_pass["world_hash"],
                        "assertions": pt_pass["assertions"],
                        "frame_time_stats": pt_pass["frame_time_stats"],
                        "memory_stats": pt_pass["memory_stats"],
                        "record_path": pt_pass["record_path"],
                    },
                    "determinism_10_runs": {
                        "runs": len(det_hashes),
                        "unique_hashes": len(set(det_hashes)),
                        "world_hash": det_hashes[0],
                    },
                    "broken_no_goal": {
                        "passed": pt_no_goal["passed"],
                        "outcome": pt_no_goal["outcome"],
                        "assertions": pt_no_goal["assertions"],
                    },
                    "broken_blocked_path": {
                        "passed": pt_blocked["passed"],
                        "outcome": pt_blocked["outcome"],
                        "collision_events": [e for e in pt_blocked["events"] if e["name"] == "collision"][:3],
                        "assertions": pt_blocked["assertions"],
                    },
                },
                "playtest_replay": {
                    "matching": rep_ok,
                    "diverging_blocked_scene": rep_div,
                },
            },
        }
        res_path = ev_dir / "result.json"
        res_path.write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(f"ALL 7 CAPABILITIES VERIFIED OVER HTTP /aether/call -> {ev_rel}/result.json")
    finally:
        try:
            call_tool(base_url, "shutdown", {}, timeout=5.0)
        except Exception:
            pass
        try:
            proc.wait(timeout=5.0)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    main()
