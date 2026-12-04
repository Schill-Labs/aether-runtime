#!/usr/bin/env python3
"""Live audit of existing capture, measure, query, and simulation-step tools on aether-host HTTP /aether/call."""

import argparse
import json
import os
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUT = REPO_ROOT / "evidence" / "agent" / "eyes" / "2026-12-04" / "existing_tools_audit.json"


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_get_json(url: str, timeout: float = 5.0):
    req = urllib.request.Request(url, method="GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.status, json.loads(resp.read().decode("utf-8"))


def call_tool(base_url: str, tool: str, args: dict, timeout: float = 30.0):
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


def wait_ready(base_url: str, timeout_s: float = 30.0):
    deadline = time.time() + timeout_s
    last_err = None
    while time.time() < deadline:
        try:
            status, body = http_get_json(f"{base_url}/health", timeout=2.0)
            if status == 200:
                return body
        except Exception as e:
            last_err = str(e)
        time.sleep(0.1)
    raise RuntimeError(f"aether-host did not become ready at {base_url}: {last_err}")


def summarize_result(body: dict):
    if not isinstance(body, dict):
        return {"raw_type": type(body).__name__}
    res = body.get("result")
    if isinstance(res, dict):
        keys = sorted(res.keys())
        return {"ok": body.get("ok"), "keys": keys[:20], "key_count": len(keys)}
    return {"ok": body.get("ok"), "error": body.get("error")}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default=str(REPO_ROOT / "target" / "debug" / "aether-host.exe"))
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    args = parser.parse_args()

    bin_path = Path(args.bin)
    if not bin_path.is_file():
        print(f"ERROR: aether-host binary not found at {bin_path}", file=sys.stderr)
        sys.exit(2)

    port = find_free_port()
    base_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [str(bin_path), "--agent-http", f"127.0.0.1:{port}", "--vulkan", "--width", "640", "--height", "360"],
        cwd=str(REPO_ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )

    records = []
    try:
        health = wait_ready(base_url)

        # Boot real scene: agent_demo (Orb Rush)
        st, boot_res, ms = call_tool(base_url, "boot_playable", {"goal": "orb rush"})
        records.append({
            "tool": "boot_playable",
            "category": "setup",
            "scene": "agent_demo",
            "http_status": st,
            "ms": ms,
            "ok": bool(boot_res.get("ok")),
            "real_work": bool(boot_res.get("ok")),
            "summary": summarize_result(boot_res),
        })

        def probe(category: str, tool: str, tool_args: dict, scene: str, note_fn):
            st, body, ms = call_tool(base_url, tool, tool_args)
            ok = bool(body.get("ok"))
            real_work, notes = note_fn(ok, body)
            records.append({
                "tool": tool,
                "category": category,
                "scene": scene,
                "http_status": st,
                "ms": ms,
                "ok": ok,
                "real_work": real_work,
                "notes": notes,
                "summary": summarize_result(body),
            })
            return body

        # --- Measure / Profile ---
        probe(
            "measure",
            "native_render_status",
            {},
            "agent_demo",
            lambda ok, b: (
                ok and b.get("result", {}).get("gpu") is True,
                f"gpu={b.get('result', {}).get('gpu')}, adapter={b.get('result', {}).get('adapter')}",
            ),
        )
        h_before = probe(
            "measure",
            "world_hash",
            {},
            "agent_demo",
            lambda ok, b: (
                ok and bool(b.get("result", {}).get("hash")),
                f"hash={b.get('result', {}).get('hash')}",
            ),
        )
        probe(
            "measure",
            "native_profile_gpu",
            {"warmup": 2, "frames": 8},
            "agent_demo",
            lambda ok, b: (
                ok and (b.get("result", {}).get("total_median_ms") or 0) > 0,
                f"total_median_ms={b.get('result', {}).get('total_median_ms')}",
            ),
        )
        probe(
            "measure",
            "native_live_profiler",
            {},
            "agent_demo",
            lambda ok, b: (ok, "returns host/render profiler snapshot"),
        )
        probe(
            "measure",
            "native_engine_introspect",
            {},
            "agent_demo",
            lambda ok, b: (ok, "returns engine introspection state"),
        )
        probe(
            "measure",
            "native_graphics_capabilities",
            {},
            "agent_demo",
            lambda ok, b: (ok, "returns adapter graphics capability flags"),
        )
        probe(
            "measure",
            "benchmark",
            {},
            "agent_demo",
            lambda ok, b: (ok, "runs microbenchmark loop (observe/ping/spawn)"),
        )
        probe(
            "measure",
            "scorecard",
            {},
            "agent_demo",
            lambda ok, b: (False, "constant-based scorecard stub (do not build on)"),
        )

        # --- Capture ---
        probe(
            "capture",
            "native_render_frame",
            {"frames": 2},
            "agent_demo",
            lambda ok, b: (
                ok and b.get("result", {}).get("gpu") is True,
                f"gpu={b.get('result', {}).get('gpu')}, instances={b.get('result', {}).get('instances')}",
            ),
        )
        audit_dir = REPO_ROOT / "target" / "agent_eyes_audit"
        audit_dir.mkdir(parents=True, exist_ok=True)
        cap_png_rel = "target/agent_eyes_audit/native_capture.png"
        probe(
            "capture",
            "native_capture_png",
            {"frames": 2, "path": cap_png_rel},
            "agent_demo",
            lambda ok, b: (
                ok and (b.get("result", {}).get("png_bytes") or 0) > 100,
                f"png_bytes={b.get('result', {}).get('png_bytes')}; lacks named camera, custom resolution, frame_ms, path sandbox",
            ),
        )
        for mode in ("beauty", "albedo", "depth", "lighting_heatmap", "wireframe"):
            probe(
                "capture",
                "capture_diagnostic",
                {"mode": mode, "path": f"target/agent_eyes_audit/diag_{mode}.png"},
                "agent_demo",
                lambda ok, b, m=mode: (
                    ok and bool(b.get("result", {}).get("views")),
                    f"mode={m}; real GPU capture, but resamples resolution on CPU and lacks object-ID / world-normal / path sandbox",
                ),
            )

        # --- Query ---
        probe(
            "query",
            "list_scenes",
            {},
            "agent_demo",
            lambda ok, b: (ok and len(b.get("result", {}).get("scenes", [])) > 0, f"scenes={b.get('result', {}).get('scenes')}"),
        )
        probe(
            "query",
            "observe",
            {"compact": True},
            "agent_demo",
            lambda ok, b: (ok and (b.get("result", {}).get("n") or 0) > 0, f"n={b.get('result', {}).get('n')}"),
        )
        probe(
            "query",
            "native_scene_graph",
            {"action": "inspect"},
            "agent_demo",
            lambda ok, b: (ok and isinstance(b.get("result", {}).get("nodes"), list), f"nodes={len(b.get('result', {}).get('nodes', []))}"),
        )
        probe(
            "query",
            "native_pick_object",
            {"x": 320, "y": 180},
            "agent_demo",
            lambda ok, b: (
                ok,
                f"entity_id={b.get('result', {}).get('entity_id')}; returns only ID, no world_pos/normal/material, no OOB error",
            ),
        )
        probe(
            "query",
            "native_raycast",
            {"origin": [0.0, 2.0, 10.0], "direction": [0.0, -1.0, 0.0], "max_dist": 20.0},
            "agent_demo",
            lambda ok, b: (ok, f"hit={b.get('result', {}).get('hit')}"),
        )
        probe(
            "query",
            "audit_overlaps",
            {},
            "agent_demo",
            lambda ok, b: (ok, "checks collider overlaps"),
        )
        probe(
            "query",
            "playtest_critic",
            {"mode": "unified"},
            "agent_demo",
            lambda ok, b: (ok, "static navmesh/physics audit; not fixed-tick scripted input playtest or replay"),
        )

        # --- Step simulation ---
        probe(
            "step",
            "sim_step",
            {"seconds": 0.1},
            "agent_demo",
            lambda ok, b: (ok and (b.get("result", {}).get("elapsed") or 0) > 0, f"elapsed={b.get('result', {}).get('elapsed')}"),
        )
        h_after = probe(
            "measure",
            "world_hash",
            {},
            "agent_demo",
            lambda ok, b: (
                ok and bool(b.get("result", {}).get("hash")),
                f"hash_after_sim_step={b.get('result', {}).get('hash')}",
            ),
        )
        probe(
            "step",
            "native_physics_step",
            {"steps": 5, "dt": 1.0 / 60.0, "spawn_bodies": [{"position": [0.0, 3.0, 0.0], "mass": 1.0, "radius": 0.5}]},
            "agent_demo",
            lambda ok, b: (ok and (b.get("result", {}).get("body_count") or 0) >= 2, f"body_count={b.get('result', {}).get('body_count')}"),
        )
        probe(
            "step",
            "native_physics_step",
            {"backend": "parry3d", "steps": 5, "dt": 1.0 / 60.0, "reset": True, "spawn_bodies": [{"position": [0.0, 3.0, 0.0], "mass": 1.0, "radius": 0.5}]},
            "agent_demo",
            lambda ok, b: (ok and b.get("result", {}).get("backend") == "parry3d", f"backend={b.get('result', {}).get('backend')}"),
        )
        probe(
            "step",
            "native_shooter_step",
            {"dt": 1.0 / 60.0},
            "agent_demo",
            lambda ok, b: (ok, "steps isolated TacticalSandbox"),
        )
        probe(
            "step",
            "native_survival_step",
            {"dt": 1.0 / 60.0},
            "agent_demo",
            lambda ok, b: (ok, "steps isolated SurvivalWorld"),
        )
        probe(
            "step",
            "native_human_ai_step",
            {"dt": 1.0 / 60.0},
            "agent_demo",
            lambda ok, b: (ok, "steps isolated HumanAutonomySystem"),
        )

        # --- Real glTF asset import probe (Lantern.glb) ---
        lantern_rel = "public/scenes/photoreal-studio/Lantern.glb"
        probe(
            "setup",
            "native_import_asset",
            {"path": lantern_rel, "normalize_extent": 4.0},
            "Lantern.glb",
            lambda ok, b: (
                ok and (b.get("result", {}).get("imported", {}).get("triangles") or 0) > 0,
                f"triangles={b.get('result', {}).get('imported', {}).get('triangles')}",
            ),
        )
        probe(
            "capture",
            "native_capture_png",
            {"frames": 2, "path": "target/agent_eyes_audit/lantern_capture.png"},
            "Lantern.glb",
            lambda ok, b: (
                ok and (b.get("result", {}).get("png_bytes") or 0) > 100,
                f"png_bytes={b.get('result', {}).get('png_bytes')}, quality_pass={b.get('result', {}).get('quality', {}).get('gates_pass')}",
            ),
        )

        out_path = Path(args.out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        report = {
            "health": {
                "gpu": health.get("gpu"),
                "adapter": health.get("adapter"),
                "backend": health.get("backend"),
                "width": health.get("width"),
                "height": health.get("height"),
            },
            "world_hash_before_step": h_before.get("result", {}).get("hash"),
            "world_hash_after_step": h_after.get("result", {}).get("hash"),
            "missing_required_tools": [
                "capture_frame",
                "capture_buffers",
                "query_screen",
                "pick",
                "compare_image",
                "playtest_run",
                "playtest_replay",
            ],
            "audited_tools": records,
        }
        out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
        print(f"Wrote existing tools audit to {out_path} ({len(records)} probes, gpu={health.get('gpu')})")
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
