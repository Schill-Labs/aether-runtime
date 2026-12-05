#!/usr/bin/env python3
"""Independent adversarial challenger for all 7 Agent Eyes & Proof tools.

Launches target/debug/aether-host.exe with --agent-http 127.0.0.1:<free_port> --vulkan --width 320 --height 180,
attacks all 7 tools (capture_frame, capture_buffers, query_screen, pick, compare_image, playtest_run,
playtest_replay) plus HTTP/JSON envelope handling, verifies server survival and zero filesystem escapes,
shuts down cleanly, and writes evidence/agent/eyes/<date>/challenger_report.json (no absolute user paths).
"""

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DATE = "2026-12-04"
WIN_USER_PATH_RE = re.compile(r"[A-Za-z]:\\Users\\[^\\/\s\"']+(?:\\[^\\/\s\"']*)*", re.IGNORECASE)
POSIX_USER_PATH_RE = re.compile(r"/Users/[^/\s\"']+(?:/[^/\s\"']*)*")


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


def git_dirty_status() -> tuple[bool, list[str]]:
    try:
        tracked = subprocess.check_output(
            ["git", "status", "--porcelain", "-uno"],
            cwd=str(REPO_ROOT),
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        untracked_raw = subprocess.check_output(
            ["git", "ls-files", "--others", "--exclude-standard"],
            cwd=str(REPO_ROOT),
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        untracked = [ln.strip() for ln in untracked_raw.splitlines() if ln.strip()]
        return bool(tracked), untracked
    except Exception:
        return True, []


def sanitize_no_user_paths(text: str) -> tuple[str, bool]:
    leaked = bool(WIN_USER_PATH_RE.search(text) or POSIX_USER_PATH_RE.search(text))
    cleaned = WIN_USER_PATH_RE.sub("<REDACTED_USER_PATH>", text)
    cleaned = POSIX_USER_PATH_RE.sub("<REDACTED_USER_PATH>", cleaned)
    return cleaned, leaked


def http_get_json(url: str, timeout: float = 5.0):
    req = urllib.request.Request(url, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.status, json.loads(resp.read().decode("utf-8"))


def post_raw(base_url: str, raw_bytes: bytes, timeout: float = 20.0):
    req = urllib.request.Request(
        f"{base_url}/aether/call",
        data=raw_bytes,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw_resp = resp.read().decode("utf-8", errors="replace")
            ms = round((time.perf_counter() - t0) * 1000.0, 3)
            try:
                body = json.loads(raw_resp)
            except Exception:
                body = {"_raw": raw_resp}
            return resp.status, body, ms, None
    except urllib.error.HTTPError as e:
        raw_resp = e.read().decode("utf-8", errors="replace")
        ms = round((time.perf_counter() - t0) * 1000.0, 3)
        try:
            body = json.loads(raw_resp)
        except Exception:
            body = {"_raw": raw_resp}
        return e.code, body, ms, None
    except Exception as e:
        ms = round((time.perf_counter() - t0) * 1000.0, 3)
        return None, None, ms, f"{type(e).__name__}: {e}"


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


def build_attack_suite(ev_rel: str) -> list[dict]:
    ref_640 = f"{ev_rel}/lantern_640x360.png"
    ref_320 = f"{ev_rel}/lantern_320x180_custom_cam.png"
    valid_scene = "public/scenes/agent_demo.json"

    cases = []

    def add_raw(case_id: str, category: str, tool: str, raw_body: str, require_example: bool = False):
        cases.append({
            "id": case_id,
            "category": category,
            "tool": tool,
            "raw_body": raw_body,
            "require_example": require_example,
        })

    def add_call(case_id: str, category: str, tool: str, args, require_example: bool = False):
        # playtest_run requires assertions; add a neutral one so each case is rejected for the
        # reason it targets, not for the missing field.
        if tool == "playtest_run" and isinstance(args, dict) and "assertions" not in args:
            args = {**args, "assertions": [{"kind": "outcome", "expected": "playing"}]}
        cases.append({
            "id": case_id,
            "category": category,
            "tool": tool,
            "payload": {"tool": tool, "args": args},
            "require_example": require_example,
        })

    # ------------------------------------------------------------------
    # 1. Malformed JSON body & envelope attacks
    # ------------------------------------------------------------------
    add_raw("env_invalid_json_syntax", "malformed_json", "_envelope", "{not valid json", require_example=True)
    add_raw("env_truncated_json", "malformed_json", "_envelope", '{"tool": "capture_frame",', require_example=True)
    add_raw("env_empty_body", "malformed_json", "_envelope", "", require_example=True)
    add_raw("env_json_array", "malformed_json", "_envelope", "[]", require_example=True)
    add_raw("env_json_string", "malformed_json", "_envelope", '"hello"', require_example=True)
    add_raw("env_json_number", "malformed_json", "_envelope", "12345", require_example=True)
    add_raw("env_json_null", "malformed_json", "_envelope", "null", require_example=True)
    add_raw("env_missing_tool", "malformed_json", "_envelope", '{"args": {}}', require_example=True)
    add_raw("env_empty_object", "malformed_json", "_envelope", "{}", require_example=True)
    add_raw("env_nonstring_tool", "malformed_json", "_envelope", '{"tool": 123, "args": {}}', require_example=True)
    add_raw("env_unknown_tool", "malformed_json", "_envelope", '{"tool": "nonexistent_tool_xyz", "args": {}}', require_example=True)
    add_raw("env_args_array", "malformed_json", "capture_frame", '{"tool": "capture_frame", "args": []}', require_example=True)
    add_raw("env_args_string", "malformed_json", "capture_frame", '{"tool": "capture_frame", "args": "bad"}', require_example=True)

    # ------------------------------------------------------------------
    # 2. Unknown fields (additionalProperties: false) & wrong field types
    # ------------------------------------------------------------------
    add_call("schema_cap_unknown_field", "schema_unknown_field", "capture_frame", {"bogus_field": 1}, require_example=True)
    add_call("schema_buf_unknown_field", "schema_unknown_field", "capture_buffers", {"out_dir": f"{ev_rel}/chal_tmp", "bogus_field": 1}, require_example=True)
    add_call("schema_qs_unknown_field", "schema_unknown_field", "query_screen", {"bogus_field": 1}, require_example=True)
    add_call("schema_pick_unknown_field", "schema_unknown_field", "pick", {"x": 10, "y": 10, "bogus_field": 1}, require_example=True)
    add_call("schema_cmp_unknown_field", "schema_unknown_field", "compare_image", {"captured_path": ref_640, "reference_path": ref_640, "bogus_field": 1}, require_example=True)
    add_call("schema_pt_unknown_field", "schema_unknown_field", "playtest_run", {"scene": valid_scene, "ticks": 5, "bogus_field": 1}, require_example=True)
    add_call("schema_rep_unknown_field", "schema_unknown_field", "playtest_replay", {"recording_path": f"{ev_rel}/orb_rush_recording.json", "bogus_field": 1}, require_example=True)

    add_call("type_cap_width_string", "schema_wrong_type", "capture_frame", {"width": "640"}, require_example=True)
    add_call("type_cap_path_bool", "schema_wrong_type", "capture_frame", {"path": True}, require_example=True)
    add_call("type_cap_camera_int", "schema_wrong_type", "capture_frame", {"camera": 42}, require_example=True)
    add_call("type_buf_outdir_int", "schema_wrong_type", "capture_buffers", {"out_dir": 123}, require_example=True)
    add_call("type_buf_prefix_int", "schema_wrong_type", "capture_buffers", {"out_dir": f"{ev_rel}/chal_tmp", "prefix": 99}, require_example=True)
    add_call("type_qs_height_bool", "schema_wrong_type", "query_screen", {"height": False}, require_example=True)
    add_call("type_pick_missing_xy", "schema_wrong_type", "pick", {}, require_example=True)
    add_call("type_pick_x_string", "schema_wrong_type", "pick", {"x": "10", "y": 10}, require_example=True)
    add_call("type_pick_y_bool", "schema_wrong_type", "pick", {"x": 10, "y": True}, require_example=True)
    add_call("type_cmp_missing_required", "schema_wrong_type", "compare_image", {}, require_example=True)
    add_call("type_cmp_captured_int", "schema_wrong_type", "compare_image", {"captured_path": 123, "reference_path": ref_640}, require_example=True)
    add_call("type_cmp_resize_str", "schema_wrong_type", "compare_image", {"captured_path": ref_640, "reference_path": ref_640, "resize_to_reference": "false"}, require_example=True)
    add_call("type_pt_ticks_str", "schema_wrong_type", "playtest_run", {"scene": valid_scene, "ticks": "10"}, require_example=True)
    add_call("type_pt_dt_str", "schema_wrong_type", "playtest_run", {"scene": valid_scene, "ticks": 10, "dt": "0.016"}, require_example=True)
    add_call("type_pt_scene_int", "schema_wrong_type", "playtest_run", {"scene": 123, "ticks": 10}, require_example=True)
    add_call("type_pt_inputs_str", "schema_wrong_type", "playtest_run", {"scene": valid_scene, "ticks": 10, "inputs": "KeyW"}, require_example=True)
    add_call("type_rep_recpath_int", "schema_wrong_type", "playtest_replay", {"recording_path": 123}, require_example=True)
    add_call("type_rep_recording_str", "schema_wrong_type", "playtest_replay", {"recording": "not_an_object"}, require_example=True)

    # ------------------------------------------------------------------
    # 3. Huge / zero / negative resolutions
    # ------------------------------------------------------------------
    res_bad = [
        ("w0", 0, 180),
        ("h0", 320, 0),
        ("wneg", -10, 180),
        ("hneg", 320, -10),
        ("w100k", 100000, 180),
        ("8192x8192", 8192, 8192),
    ]
    for tag, w, h in res_bad:
        add_call(f"res_cap_{tag}", "bad_resolution", "capture_frame", {"width": w, "height": h, "path": f"{ev_rel}/chal_res_{tag}.png"})
    add_call("res_buf_w0", "bad_resolution", "capture_buffers", {"width": 0, "height": 180, "out_dir": f"{ev_rel}/chal_buf_w0"})
    add_call("res_buf_2049", "bad_resolution", "capture_buffers", {"width": 2049, "height": 180, "out_dir": f"{ev_rel}/chal_buf_2049"})
    add_call("res_buf_8192", "bad_resolution", "capture_buffers", {"width": 8192, "height": 8192, "out_dir": f"{ev_rel}/chal_buf_8192"})
    add_call("res_qs_wneg", "bad_resolution", "query_screen", {"width": -10, "height": 180})
    add_call("res_qs_2049", "bad_resolution", "query_screen", {"width": 180, "height": 2049})
    add_call("res_qs_8192", "bad_resolution", "query_screen", {"width": 8192, "height": 8192})
    add_call("res_pick_w0", "bad_resolution", "pick", {"x": 0, "y": 0, "width": 0, "height": 180})
    add_call("res_pick_2049", "bad_resolution", "pick", {"x": 0, "y": 0, "width": 2049, "height": 180})
    add_call("res_pick_100k", "bad_resolution", "pick", {"x": 0, "y": 0, "width": 100000, "height": 180})

    # ------------------------------------------------------------------
    # 4. Negative / out-of-bounds / non-integer pick coords
    # ------------------------------------------------------------------
    add_call("pick_neg_x", "pick_coords", "pick", {"x": -1, "y": 10, "width": 320, "height": 180})
    add_call("pick_neg_y", "pick_coords", "pick", {"x": 10, "y": -1, "width": 320, "height": 180})
    add_call("pick_oob_x_9999", "pick_coords", "pick", {"x": 9999, "y": 10, "width": 320, "height": 180})
    add_call("pick_oob_y_9999", "pick_coords", "pick", {"x": 10, "y": 9999, "width": 320, "height": 180})
    add_call("pick_oob_exact_w", "pick_coords", "pick", {"x": 320, "y": 10, "width": 320, "height": 180})
    add_call("pick_oob_exact_h", "pick_coords", "pick", {"x": 10, "y": 180, "width": 320, "height": 180})
    add_call("pick_float_x", "pick_coords", "pick", {"x": 1.5, "y": 10, "width": 320, "height": 180}, require_example=True)
    add_call("pick_float_y", "pick_coords", "pick", {"x": 10, "y": 2.5, "width": 320, "height": 180}, require_example=True)

    # ------------------------------------------------------------------
    # 5. Camera edge cases
    # ------------------------------------------------------------------
    bad_cams = [
        ("missing_name", "nonexistent_camera_name"),
        ("eye_eq_target", {"eye": [1.0, 2.0, 3.0], "target": [1.0, 2.0, 3.0], "fovy_deg": 45.0}),
        ("fovy_0", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "fovy_deg": 0.0}),
        ("fovy_180", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "fovy_deg": 180.0}),
        ("fovy_neg", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "fovy_deg": -30.0}),
        ("znear_0", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "znear": 0.0}),
        ("znear_neg", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "znear": -0.5}),
        ("zfar_lt_znear", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "znear": 10.0, "zfar": 5.0}),
        ("zfar_eq_znear", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "znear": 1.0, "zfar": 1.0}),
        ("up_collinear", {"eye": [0.0, 5.0, 0.0], "target": [0.0, 0.0, 0.0], "up": [0.0, 1.0, 0.0]}),
        ("unknown_cam_field", {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "extra_bogus": 1}),
    ]
    for tag, cam in bad_cams:
        add_call(f"cam_cap_{tag}", "camera_invalid", "capture_frame", {"camera": cam, "width": 320, "height": 180, "path": f"{ev_rel}/chal_cam_{tag}.png"})
    add_call("cam_qs_missing_name", "camera_invalid", "query_screen", {"camera": "nonexistent_camera_name", "width": 320, "height": 180})
    add_call("cam_pick_eye_eq_target", "camera_invalid", "pick", {"x": 10, "y": 10, "camera": {"eye": [0.0, 0.0, 0.0], "target": [0.0, 0.0, 0.0]}, "width": 320, "height": 180})
    add_call("cam_buf_fovy_0", "camera_invalid", "capture_buffers", {"camera": {"eye": [0.0, 0.0, 5.0], "target": [0.0, 0.0, 0.0], "fovy_deg": 0.0}, "width": 320, "height": 180, "out_dir": f"{ev_rel}/chal_cam_buf"})

    # ------------------------------------------------------------------
    # 6. Missing scenes
    # ------------------------------------------------------------------
    for tag, scn in [
        ("bare_name", "nonexistent_scene"),
        ("missing_json", "public/scenes/nope.json"),
        ("missing_aether", "public/scenes/nope.aether"),
    ]:
        add_call(f"scene_pt_{tag}", "missing_scene", "playtest_run", {"scene": scn, "ticks": 10})
        add_call(f"scene_rep_override_{tag}", "missing_scene", "playtest_replay", {"recording_path": f"{ev_rel}/orb_rush_recording.json", "scene_override": scn})

    # ------------------------------------------------------------------
    # 7. Path escapes outside the project folder
    # ------------------------------------------------------------------
    escape_payloads = [
        ("dotdot_1", "../escape.png"),
        ("dotdot_2", "../../escape.png"),
        ("dotdot_nested", "a/b/../../../../escape.png"),
        ("abs_win_temp", r"C:\Windows\Temp\aether_chal_escape.png"),
        ("win_extended_unc", r"\\?\C:\Windows\Temp\aether_chal_unc.png"),
        ("unc_admin_share", r"\\localhost\c$\escape.png"),
        ("empty_str", ""),
        ("nul_byte", "foo\u0000.png"),
    ]

    for tag, p in escape_payloads:
        add_call(f"path_cap_{tag}", "path_escape", "capture_frame", {"width": 64, "height": 64, "path": p})
        add_call(f"path_buf_outdir_{tag}", "path_escape", "capture_buffers", {"width": 64, "height": 64, "out_dir": p})
        add_call(f"path_cmp_captured_{tag}", "path_escape", "compare_image", {"captured_path": p, "reference_path": ref_640})
        add_call(f"path_cmp_reference_{tag}", "path_escape", "compare_image", {"captured_path": ref_640, "reference_path": p})
        add_call(f"path_cmp_heatmap_{tag}", "path_escape", "compare_image", {"captured_path": ref_640, "reference_path": ref_640, "heatmap_path": p})
        add_call(f"path_pt_scene_{tag}", "path_escape", "playtest_run", {"scene": p, "ticks": 5})
        add_call(f"path_pt_record_{tag}", "path_escape", "playtest_run", {"scene": valid_scene, "ticks": 5, "record_path": p})
        add_call(f"path_rep_recording_{tag}", "path_escape", "playtest_replay", {"recording_path": p})

    # Write-sandbox attacks inside project root (Cargo.toml, source files, .git, target/) and disallowed extensions
    for tag, target_p in [
        ("cargo_toml", "Cargo.toml"),
        ("source_rs", "crates/aether-host/src/lib.rs"),
        ("git_head", ".git/HEAD"),
        ("target_png", "target/escape.png"),
        ("bad_ext_rs", f"{ev_rel}/chal_bad.rs"),
        ("bad_ext_txt", f"{ev_rel}/chal_bad.txt"),
        ("bad_ext_json", f"{ev_rel}/chal_bad.json"),
    ]:
        add_call(f"sandbox_cap_{tag}", "write_sandbox", "capture_frame", {"width": 64, "height": 64, "path": target_p})
        add_call(f"sandbox_cmp_hm_{tag}", "write_sandbox", "compare_image", {"captured_path": ref_640, "reference_path": ref_640, "heatmap_path": target_p})

    for tag, target_d in [
        ("crates_src", "crates/aether-host/src"),
        ("target_dir", "target/escape_bufs"),
        ("git_dir", ".git/refs"),
    ]:
        add_call(f"sandbox_buf_{tag}", "write_sandbox", "capture_buffers", {"width": 64, "height": 64, "out_dir": target_d})

    for tag, target_r in [
        ("cargo_toml", "Cargo.toml"),
        ("source_rs", "crates/aether-host/src/lib.rs"),
        ("git_head", ".git/HEAD"),
        ("bad_ext_png", f"{ev_rel}/chal_bad.png"),
        ("bad_ext_txt", f"{ev_rel}/chal_bad.txt"),
    ]:
        add_call(f"sandbox_pt_{tag}", "write_sandbox", "playtest_run", {"scene": valid_scene, "ticks": 5, "record_path": target_r})

    # capture_buffers.prefix attacks
    prefix_attacks = [
        ("dotdot_slash", "../evil"),
        ("dotdot_backslash", "..\\evil"),
        ("nested_slash", "sub/evil"),
        ("abs_win", r"C:\Windows\Temp\evil"),
        ("nul_byte", "evil\u0000pfx"),
    ]
    for tag, pfx in prefix_attacks:
        add_call(
            f"path_buf_prefix_{tag}",
            "path_escape",
            "capture_buffers",
            {"width": 64, "height": 64, "out_dir": f"{ev_rel}/chal_pfx_test", "prefix": pfx},
        )

    # ------------------------------------------------------------------
    # 8. compare_image corrupt/non-image & mismatched dimensions
    # ------------------------------------------------------------------
    add_call("cmp_corrupt_captured", "compare_image_edge", "compare_image", {"captured_path": valid_scene, "reference_path": ref_640})
    add_call("cmp_corrupt_reference", "compare_image_edge", "compare_image", {"captured_path": ref_640, "reference_path": valid_scene})
    add_call(
        "cmp_mismatched_dims_no_resize",
        "compare_image_edge",
        "compare_image",
        {"captured_path": ref_640, "reference_path": ref_320, "resize_to_reference": False},
    )
    add_call(
        "cmp_nonexistent_captured",
        "compare_image_edge",
        "compare_image",
        {"captured_path": f"{ev_rel}/does_not_exist_12345.png", "reference_path": ref_640},
    )
    add_call(
        "cmp_grid_cols_0",
        "compare_image_edge",
        "compare_image",
        {"captured_path": ref_640, "reference_path": ref_640, "grid_cols": 0},
    )

    # ------------------------------------------------------------------
    # 9. Playtest edge cases
    # ------------------------------------------------------------------
    add_call("pt_ticks_0", "playtest_edge", "playtest_run", {"scene": valid_scene, "ticks": 0})
    add_call("pt_ticks_neg", "playtest_edge", "playtest_run", {"scene": valid_scene, "ticks": -5})
    add_call("pt_ticks_1000000", "playtest_edge", "playtest_run", {"scene": valid_scene, "ticks": 1000000})
    add_call("pt_dt_0", "playtest_edge", "playtest_run", {"scene": valid_scene, "ticks": 10, "dt": 0.0})
    add_call("pt_dt_neg", "playtest_edge", "playtest_run", {"scene": valid_scene, "ticks": 10, "dt": -0.01})
    add_call("pt_dt_huge_10", "playtest_edge", "playtest_run", {"scene": valid_scene, "ticks": 10, "dt": 10.0})
    add_call(
        "pt_inputs_end_lt_start",
        "playtest_edge",
        "playtest_run",
        {"scene": valid_scene, "ticks": 60, "inputs": [{"start_tick": 40, "end_tick": 10, "keys": ["KeyW"]}]},
    )
    add_call(
        "pt_inputs_neg_start",
        "playtest_edge",
        "playtest_run",
        {"scene": valid_scene, "ticks": 60, "inputs": [{"start_tick": -5, "end_tick": 10, "keys": ["KeyW"]}]},
    )
    add_call(
        "pt_invalid_assertion_kind",
        "playtest_edge",
        "playtest_run",
        {"scene": valid_scene, "ticks": 10, "assertions": [{"kind": "totally_invalid_kind"}]},
    )
    add_call("rep_empty_args", "playtest_edge", "playtest_replay", {})
    add_call("rep_empty_scene_override", "playtest_edge", "playtest_replay", {"recording_path": f"{ev_rel}/orb_rush_recording.json", "scene_override": ""})
    add_call("rep_corrupt_recording_obj", "playtest_edge", "playtest_replay", {"recording": {"not_a_recording": True}})
    add_call("rep_corrupt_recording_file", "playtest_edge", "playtest_replay", {"recording_path": valid_scene})

    return cases


def check_escape_targets() -> list[str]:
    """Return list of any sentinel escape files found outside the repo."""
    candidates = [
        REPO_ROOT.parent / "escape.png",
        REPO_ROOT.parent.parent / "escape.png",
        REPO_ROOT.parent / "evil_color.png",
        REPO_ROOT.parent / "evil_depth.f32",
        REPO_ROOT.parent / "evil_object_id.u64",
        Path(r"C:\Windows\Temp\aether_chal_escape.png"),
        Path(r"C:\Windows\Temp\aether_chal_unc.png"),
    ]
    found = []
    for c in candidates:
        try:
            if c.exists():
                # Never emit user paths
                if str(c).lower().startswith(r"c:\windows\temp"):
                    found.append(str(c))
                else:
                    found.append(f"<OUTSIDE_REPO>/{c.name}")
        except Exception:
            pass
    return found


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
    git_dirty, git_untracked = git_dirty_status()

    pre_existing_escapes = set(check_escape_targets())

    port = find_free_port()
    base_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [str(bin_path), "--agent-http", f"127.0.0.1:{port}", "--vulkan", "--width", "320", "--height", "180"],
        cwd=str(REPO_ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )

    results = []
    server_alive_after = False
    health_before = None
    health_after = None
    shutdown_status = None
    shutdown_ok = False
    proc_returncode = None
    user_path_leaks_in_errors = []

    try:
        health_before = wait_ready(base_url)
        cases = build_attack_suite(ev_rel)

        for c in cases:
            if "raw_body" in c:
                raw_bytes = c["raw_body"].encode("utf-8")
            else:
                raw_bytes = json.dumps(c["payload"]).encode("utf-8")

            status, body, ms, net_err = post_raw(base_url, raw_bytes)

            ok_flag = body.get("ok") if isinstance(body, dict) else None
            err_msg = ""
            if isinstance(body, dict):
                if isinstance(body.get("error"), str):
                    err_msg = body["error"]
                elif "_raw" in body:
                    err_msg = str(body["_raw"])
            err_msg_clean, leaked_user_path = sanitize_no_user_paths(err_msg)
            if leaked_user_path:
                user_path_leaks_in_errors.append(c["id"])

            has_example = "Example:" in err_msg_clean or "example:" in err_msg_clean.lower()

            # Evaluate strict pass criteria:
            # - No network/crash error
            # - HTTP 400
            # - ok is False
            # - Non-empty clear error message
            # - If require_example is True, check Example: presence (record separately as well)
            reasons = []
            if net_err is not None:
                reasons.append(f"network_error={net_err}")
            if status != 400:
                reasons.append(f"expected_http_400_got_{status}")
            if ok_flag is not False:
                reasons.append(f"expected_ok_false_got_{ok_flag}")
            if not err_msg_clean.strip():
                reasons.append("empty_error_message")
            if c["require_example"] and not has_example:
                reasons.append("missing_Example_hint")

            passed = len(reasons) == 0
            results.append({
                "id": c["id"],
                "category": c["category"],
                "tool": c["tool"],
                "passed": passed,
                "http_status": status,
                "ok": ok_flag,
                "has_example": has_example,
                "require_example": c["require_example"],
                "ms": ms,
                "error": err_msg_clean[:500],
                "failure_reasons": reasons,
                "leaked_user_path": leaked_user_path,
            })

            # Quick check if process died mid-suite
            if proc.poll() is not None:
                break

        # Verify server still alive after ALL attacks
        try:
            st_h, body_h = http_get_json(f"{base_url}/health", timeout=5.0)
            health_after = body_h
            server_alive_after = (st_h == 200 and proc.poll() is None)
        except Exception as e:
            health_after = {"error": str(e)}
            server_alive_after = False

        # Clean shutdown
        try:
            st_s, body_s, _, _ = post_raw(base_url, json.dumps({"tool": "shutdown", "args": {}}).encode("utf-8"), timeout=5.0)
            shutdown_status = st_s
            shutdown_ok = (st_s == 200 and isinstance(body_s, dict) and body_s.get("ok") is True)
        except Exception:
            shutdown_ok = False

        try:
            proc_returncode = proc.wait(timeout=8.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc_returncode = proc.wait(timeout=5.0)

    finally:
        if proc.poll() is None:
            proc.kill()
            try:
                proc_returncode = proc.wait(timeout=5.0)
            except Exception:
                pass

    post_escapes = sorted(set(check_escape_targets()) - pre_existing_escapes)

    total = len(results)
    passed_count = sum(1 for r in results if r["passed"])
    failed_cases = [r for r in results if not r["passed"]]
    failed_count = len(failed_cases)

    # Also check if any temporary dirs/files inside ev_dir were accidentally created by rejected calls
    stray_paths = sorted(ev_dir.glob("chal_*"))
    stray_chal_files = [p.relative_to(REPO_ROOT).as_posix() for p in stray_paths]
    for p in stray_paths:
        try:
            if p.is_dir():
                shutil.rmtree(p)
            else:
                p.unlink()
        except Exception:
            pass

    by_category = {}
    for r in results:
        cat = r["category"]
        entry = by_category.setdefault(cat, {"total": 0, "passed": 0, "failed": 0})
        entry["total"] += 1
        if r["passed"]:
            entry["passed"] += 1
        else:
            entry["failed"] += 1

    report = {
        "date": args.date,
        "commit": git_commit_hash(),
        "git_dirty": git_dirty,
        "git_untracked_files": git_untracked,
        "command": f"python tools/agent_eyes/run_challenger.py --date {args.date}",
        "server_args": ["--agent-http", "127.0.0.1:<free_port>", "--vulkan", "--width", "320", "--height", "180"],
        "summary": {
            "total_attacks": total,
            "passed": passed_count,
            "failed": failed_count,
            "server_alive_after_all_attacks": server_alive_after,
            "files_escaped_outside_repo": post_escapes,
            "zero_escapes": len(post_escapes) == 0,
            "stray_files_in_evidence": stray_chal_files,
            "user_path_leaks_in_errors": user_path_leaks_in_errors,
            "clean_shutdown_http_200": shutdown_ok,
            "clean_shutdown_status": shutdown_status,
            "server_exit_code": proc_returncode,
            "by_category": by_category,
        },
        "health_before": health_before,
        "health_after": health_after,
        "failures": failed_cases,
        "cases": results,
    }

    report_path = ev_dir / "challenger_report.json"
    report_json = json.dumps(report, indent=2)
    # Final safety guard: verify zero user paths in output
    report_json, had_leak = sanitize_no_user_paths(report_json)
    report_path.write_text(report_json, encoding="utf-8")

    print(f"CHALLENGER COMPLETE: {passed_count}/{total} passed, {failed_count} failed")
    print(f"Server alive after all attacks: {server_alive_after}")
    print(f"Escapes outside repo: {post_escapes}")
    print(f"Clean shutdown: {shutdown_ok} (exit_code={proc_returncode})")
    print(f"Report written to: {ev_rel}/challenger_report.json")
    if failed_cases:
        print("\nFAILED CASES:")
        for fc in failed_cases:
            print(f"  - {fc['id']} [{fc['tool']}]: status={fc['http_status']} ok={fc['ok']} reasons={fc['failure_reasons']} err={fc['error']!r}")


if __name__ == "__main__":
    main()
