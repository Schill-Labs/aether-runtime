#!/usr/bin/env python3
"""End-to-end HTTP /aether/call verification of all 7 Agent Eyes & Proof capabilities.

Saves all rendered PNGs, G-buffers, heat maps, recordings, timings, and summary JSON
under evidence/agent/eyes/<date>/ using project-relative paths only.
"""

import argparse
import base64
import json
import math
import socket
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
import zlib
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


def decode_png_rgba(png_bytes: bytes) -> tuple[bytes, int, int]:
    """Minimal stdlib PNG RGBA/RGB decoder for 8-bit non-interlaced PNGs."""
    assert png_bytes[:8] == b"\x89PNG\r\n\x1a\n", "invalid PNG signature"
    pos = 8
    w = h = bit_depth = color_type = 0
    idat = bytearray()
    while pos < len(png_bytes):
        length = struct.unpack(">I", png_bytes[pos : pos + 4])[0]
        ctype = png_bytes[pos + 4 : pos + 8]
        data = png_bytes[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bit_depth, color_type, _, _, _ = struct.unpack(">IIBBBBB", data)
        elif ctype == b"IDAT":
            idat.extend(data)
        elif ctype == b"IEND":
            break
    assert bit_depth == 8 and color_type in (2, 6), f"unsupported PNG {bit_depth}/{color_type}"
    bpp = 4 if color_type == 6 else 3
    raw = zlib.decompress(bytes(idat))
    stride = w * bpp
    recon = bytearray(h * stride)
    for y in range(h):
        ftype = raw[y * (stride + 1)]
        row_in = raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)]
        row_out = y * stride
        for i in range(stride):
            x = row_in[i]
            a = recon[row_out + i - bpp] if i >= bpp else 0
            b = recon[row_out - stride + i] if y > 0 else 0
            c = recon[row_out - stride + i - bpp] if (y > 0 and i >= bpp) else 0
            if ftype == 0:
                v = x
            elif ftype == 1:
                v = (x + a) & 0xFF
            elif ftype == 2:
                v = (x + b) & 0xFF
            elif ftype == 3:
                v = (x + ((a + b) >> 1)) & 0xFF
            elif ftype == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                v = (x + pr) & 0xFF
            else:
                raise ValueError(f"unsupported PNG filter {ftype}")
            recon[row_out + i] = v
    if bpp == 4:
        return bytes(recon), w, h
    out = bytearray(w * h * 4)
    for i in range(w * h):
        out[i * 4 : i * 4 + 3] = recon[i * 3 : i * 3 + 3]
        out[i * 4 + 3] = 255
    return bytes(out), w, h


def compute_silhouette_iou(beauty_rgba: bytes, bg_rgba: bytes, id_u64_bytes: bytes, thresh: int = 8) -> float:
    px = len(beauty_rgba) // 4
    ids = struct.unpack(f"<{px}Q", id_u64_bytes)
    inter = 0
    uni = 0
    for i in range(px):
        o = i * 4
        dr = abs(beauty_rgba[o] - bg_rgba[o])
        dg = abs(beauty_rgba[o + 1] - bg_rgba[o + 1])
        db = abs(beauty_rgba[o + 2] - bg_rgba[o + 2])
        b_fg = max(dr, dg, db) > thresh
        i_fg = ids[i] != 0
        if b_fg and i_fg:
            inter += 1
        if b_fg or i_fg:
            uni += 1
    assert uni > 500, f"foreground union too small: {uni}"
    return inter / uni


def analytic_box_screen_bbox(center, scale, eye, target, up, fovy_deg, znear, zfar, width, height):
    """Independent right-handed analytic screen projection of an axis-aligned box's 8 corners."""
    def sub(a, b):
        return (a[0] - b[0], a[1] - b[1], a[2] - b[2])
    def dot(a, b):
        return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    def cross(a, b):
        return (
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        )
    def norm(v):
        l = math.sqrt(dot(v, v))
        return (v[0] / l, v[1] / l, v[2] / l)

    f = norm(sub(target, eye))
    s = norm(cross(f, up))
    u = cross(s, f)

    aspect = width / height
    fy = 1.0 / math.tan(math.radians(fovy_deg) * 0.5)
    fx = fy / aspect

    hx, hy, hz = scale[0] * 0.5, scale[1] * 0.5, scale[2] * 0.5
    min_x, min_y = float("inf"), float("inf")
    max_x, max_y = float("-inf"), float("-inf")
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            for sz in (-1.0, 1.0):
                p = (center[0] + sx * hx, center[1] + sy * hy, center[2] + sz * hz)
                d = sub(p, eye)
                vx = dot(s, d)
                vy = dot(u, d)
                vz = -dot(f, d)
                assert vz < 0.0, "corner behind camera"
                ndc_x = (vx * fx) / (-vz)
                ndc_y = (vy * fy) / (-vz)
                px = (ndc_x * 0.5 + 0.5) * width
                py = (0.5 - ndc_y * 0.5) * height
                min_x = min(min_x, px)
                min_y = min(min_y, py)
                max_x = max(max_x, px)
                max_y = max(max_y, py)
    return [
        max(0.0, min(float(width - 1), min_x)),
        max(0.0, min(float(height - 1), min_y)),
        max(0.0, min(float(width - 1), max_x)),
        max(0.0, min(float(height - 1), max_y)),
    ]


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


def clear_unified_scene(base_url: str):
    must_call(base_url, "clear", {})
    nodes = must_call(base_url, "native_scene_graph", {"action": "inspect"})[0]["nodes"]
    for n in nodes:
        if "root" not in (n.get("tags") or []):
            must_call(base_url, "native_scene_graph", {"action": "delete", "id": n["id"]})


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
    git_dirty, git_untracked = git_dirty_status()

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
            {
                "camera": "active",
                "width": 640,
                "height": 360,
                "inline_thumbnail": True,
                "thumbnail_max_dim": 128,
                "path": f"{ev_rel}/lantern_640x360.png",
            },
        )
        assert cap_640["gpu"] is True
        assert cap_640["png_bytes"] > 1000
        assert len(cap_640["sha256"]) == 64
        thumb = cap_640["thumbnail"]
        assert thumb["mime_type"] == "image/png"
        assert thumb["width"] <= 128 and thumb["height"] <= 128
        assert 64 < thumb["png_bytes"] <= 131_072
        thumb_raw = base64.b64decode(thumb["base64"])
        assert len(thumb_raw) == thumb["png_bytes"] and thumb_raw.startswith(b"\x89PNG\r\n\x1a\n")
        # Keep result.json compact: replace raw base64 blob with byte length summary.
        cap_640_summary = dict(cap_640)
        cap_640_summary["thumbnail"] = {k: v for k, v in thumb.items() if k != "base64"}
        cap_640_summary["thumbnail"]["base64_len"] = len(thumb["base64"])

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
        clear_unified_scene(base_url)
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

        # Verify query_screen against independent analytic corner projection (non-circular).
        front_analytic = analytic_box_screen_bbox([0.0, 0.0, 0.0], [2.0, 2.0, 2.0], [0.0, 0.0, 6.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 50.0, 0.1, 200.0, 640, 360)
        side_analytic = analytic_box_screen_bbox([3.2, 0.0, 0.0], [1.2, 1.2, 1.2], [0.0, 0.0, 6.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 50.0, 0.1, 200.0, 640, 360)
        hidden_analytic = analytic_box_screen_bbox([0.0, 0.0, -4.0], [1.0, 1.0, 1.0], [0.0, 0.0, 6.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 50.0, 0.1, 200.0, 640, 360)
        assert hidden_analytic[0] > front_analytic[0] and hidden_analytic[2] < front_analytic[2]
        assert hidden_analytic[1] > front_analytic[1] and hidden_analytic[3] < front_analytic[3]
        front_bbox_err = max(abs(gt_ents[front_id]["bbox_px"][i] - front_analytic[i]) for i in range(4))
        side_bbox_err = max(abs(gt_ents[side_id]["bbox_px"][i] - side_analytic[i]) for i in range(4))
        assert front_bbox_err <= 2.0, f"front_box analytic bbox error {front_bbox_err} > 2 px"
        assert side_bbox_err <= 2.0, f"side_box analytic bbox error {side_bbox_err} > 2 px"
        analytic_front_cov = ((front_analytic[2] - front_analytic[0]) * (front_analytic[3] - front_analytic[1]) / (640.0 * 360.0)) * 100.0
        front_cov_err = abs(gt_ents[front_id]["coverage_pct"] - analytic_front_cov)
        assert front_cov_err <= 0.5, f"front_box analytic coverage error {front_cov_err} > 0.5%"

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

        # Beauty vs ID silhouette IoU check (native 640x360 + secondary custom 320x180 + shifted-camera negative control).
        iou_cam = {"eye": [0.0, 2.0, 6.0], "target": [0.0, 5.5, 0.0], "fovy_deg": 40.0}
        iou_shifted = {"eye": [3.0, 3.0, 6.0], "target": [3.0, 5.5, 0.0], "fovy_deg": 40.0}
        clear_unified_scene(base_url)
        must_call(base_url, "capture_frame", {"camera": iou_cam, "width": 640, "height": 360, "path": f"{ev_rel}/_iou_bg_640.png"})
        must_call(base_url, "capture_frame", {"camera": iou_cam, "width": 320, "height": 180, "path": f"{ev_rel}/_iou_bg_320.png"})
        must_call(base_url, "native_scene_graph", {"action": "spawn", "name": "iou_box_a", "pos": [0.0, 5.5, 0.0], "scale": [2.0, 2.0, 2.0], "preset": "metal_dark"})
        must_call(base_url, "native_scene_graph", {"action": "spawn", "name": "iou_box_b", "pos": [2.4, 5.5, 0.0], "scale": [1.2, 1.2, 1.2], "preset": "metal_dark"})
        must_call(base_url, "capture_frame", {"camera": iou_cam, "width": 640, "height": 360, "path": f"{ev_rel}/_iou_fg_640.png"})
        must_call(base_url, "capture_buffers", {"camera": iou_cam, "width": 640, "height": 360, "buffers": ["object_id"], "out_dir": f"{ev_rel}/_iou_id_640"})
        must_call(base_url, "capture_frame", {"camera": iou_cam, "width": 320, "height": 180, "path": f"{ev_rel}/_iou_fg_320.png"})
        must_call(base_url, "capture_buffers", {"camera": iou_cam, "width": 320, "height": 180, "buffers": ["object_id"], "out_dir": f"{ev_rel}/_iou_id_320"})
        must_call(base_url, "capture_buffers", {"camera": iou_shifted, "width": 640, "height": 360, "buffers": ["object_id"], "out_dir": f"{ev_rel}/_iou_id_shifted"})
        iou_640 = compute_silhouette_iou(
            decode_png_rgba((ev_dir / "_iou_fg_640.png").read_bytes())[0],
            decode_png_rgba((ev_dir / "_iou_bg_640.png").read_bytes())[0],
            (ev_dir / "_iou_id_640" / "object_id.u64").read_bytes(),
        )
        iou_320 = compute_silhouette_iou(
            decode_png_rgba((ev_dir / "_iou_fg_320.png").read_bytes())[0],
            decode_png_rgba((ev_dir / "_iou_bg_320.png").read_bytes())[0],
            (ev_dir / "_iou_id_320" / "object_id.u64").read_bytes(),
        )
        iou_neg = compute_silhouette_iou(
            decode_png_rgba((ev_dir / "_iou_fg_640.png").read_bytes())[0],
            decode_png_rgba((ev_dir / "_iou_bg_640.png").read_bytes())[0],
            (ev_dir / "_iou_id_shifted" / "object_id.u64").read_bytes(),
        )
        assert iou_640 >= 0.85, f"640x360 beauty-vs-ID IoU {iou_640:.4f} < 0.85"
        assert iou_320 >= 0.85, f"320x180 secondary beauty-vs-ID IoU {iou_320:.4f} < 0.85"
        assert iou_neg < 0.50, f"shifted-camera negative control IoU {iou_neg:.4f} >= 0.50"
        import shutil
        for tmp_name in ("_iou_bg_640.png", "_iou_bg_320.png", "_iou_fg_640.png", "_iou_fg_320.png", "_iou_id_640", "_iou_id_320", "_iou_id_shifted"):
            p = ev_dir / tmp_name
            if p.is_dir():
                shutil.rmtree(p, ignore_errors=True)
            elif p.exists():
                p.unlink(missing_ok=True)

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

        # Unbroken control run on boot_playable("orb rush") + "scene": "current" MUST PASS before mutating!
        clear_unified_scene(base_url)
        must_call(base_url, "boot_playable", {"goal": "orb rush"})
        pt_control, _ = must_call(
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
        assert pt_control["passed"] is True and pt_control["outcome"] == "won"

        # Broken #1: remove goal_orb from the exact same booted scene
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
        clear_unified_scene(base_url)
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
            "git_dirty": git_dirty,
            "git_untracked_files": git_untracked,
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
                    "lantern_640x360": cap_640_summary,
                    "lantern_320x180_custom_cam": cap_320,
                },
                "capture_buffers": {
                    "lantern": bufs_lantern,
                    "beauty_vs_id_silhouette_iou": {
                        "native_640x360_iou": round(iou_640, 4),
                        "custom_secondary_320x180_iou": round(iou_320, 4),
                        "shifted_camera_negative_control_iou": round(iou_neg, 4),
                    },
                },
                "query_screen": {
                    "lantern_visible_count": qs_lantern["visible_count"],
                    "ground_truth_analytic_projection_and_occlusion": {
                        "front_id": gt_ents[next(iter(gt_ents))]["entity_id"],
                        "front_bbox_px": gt_ents[by_name["front_box"]]["bbox_px"],
                        "front_analytic_bbox_px": [round(x, 2) for x in front_analytic],
                        "front_max_bbox_err_px": round(front_bbox_err, 2),
                        "front_coverage_pct": gt_ents[by_name["front_box"]]["coverage_pct"],
                        "front_analytic_coverage_pct": round(analytic_front_cov, 4),
                        "front_coverage_err_pct": round(front_cov_err, 4),
                        "side_bbox_px": gt_ents[by_name["side_box"]]["bbox_px"],
                        "side_analytic_bbox_px": [round(x, 2) for x in side_analytic],
                        "side_max_bbox_err_px": round(side_bbox_err, 2),
                        "hidden_id": hidden_id,
                        "hidden_in_query_screen": hidden_id in gt_ents,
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
                    "unbroken_control_current": {
                        "passed": pt_control["passed"],
                        "outcome": pt_control["outcome"],
                        "assertions": pt_control["assertions"],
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
