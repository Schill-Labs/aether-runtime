"""Capture or qualify the geometry profile of an aether.render-run/1 receipt."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
from uuid import uuid4

from preflight import (OBSERVATION, RECEIPT, ROLES, artifact, filled, is_digest,
                       json_text, keys, payload_frames, read_json, require, validate_payloads)

WORKLOADS = (
    "shared_asset", "over_budget", "mixed_scene", "entity_churn",
    "cold_travel", "read_faults_and_replacement",
)
PAGE_FIELDS = (
    "budget_bytes", "resident_geometry_bytes", "resident_pages", "staging_bytes", "temporary_bytes",
    "requests", "uploads", "upload_bytes", "misses", "evictions",
)
ALLOCATION_FIELDS = (
    "vertex_bytes", "index_bytes", "descriptor_bytes", "instance_bytes", "scratch_buffer_bytes",
    "diagnostics_readback_bytes",
)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def entry(path):
    with path.open("rb") as stream:
        return {"path": path.name, "sha256": hashlib.file_digest(stream, "sha256").hexdigest()}


def write(path, value):
    path.write_text(json_text(value) + "\n", encoding="utf-8")
    return entry(path)


def baseline_checks(name, frames, captures, extent):
    if name != "shared_asset":
        return {}
    # The final frames hold the same pose and camera after moving away.
    stride = extent[0] * extent[1] * 4
    checks = {}
    near = next((f for f in reversed(frames[:4]) if f["cull"]["detail_clusters"]), None)
    far = next((f for f in frames[4:] if f["cull"]["coarse_clusters"]), None)
    if near and far and far["cull"]["indirect_triangles"] < near["cull"]["indirect_triangles"]:
        checks["detail_transition"] = [near["tick"], far["tick"]]
    if captures[-2 * stride:-stride] == captures[-stride:]:
        checks["temporal_stability"] = [f["tick"] for f in frames[-2:]]
    return checks


def record_run(root, name, capture, invocation):
    """Use the same receipt, observation roles, and raw payload encodings as strict preflight."""
    run_id = str(uuid4())
    root = root / name
    frames = read_json(root / "frames.json")
    ticks = [f["tick"] for f in frames]
    tick_hash = sha(json_text(ticks).encode())
    render_px = capture["extent"]
    trace = entry(root / "trace.json")
    geometry = entry(root / "geometry.bin")
    identity = {"run_id": run_id, "engine": "Aether", "build_sha256": entry(Path(capture["build"]))["sha256"]}
    state = {
        "workload": {
            "warmup_ticks": capture["warmup_ticks"], "measured_ticks": len(ticks),
            "frame_ids_sha256": tick_hash, "scene_state_sha256": trace["sha256"],
        },
        "assets": {"geometry_sha256": geometry["sha256"]},
        "targets": {"render_px": render_px, "output_px": render_px},
        "device": capture["adapter"],
    }
    image = {
        "capture_ticks": ticks, "dimensions_px": render_px, "stage": "post-tonemap-offscreen",
        "channels": ["R", "G", "B", "A"], "pixel_format": "rgba8unorm",
        "alpha_mode": "straight", "orientation": "top-left", "color_space": "srgb",
    }
    timing = {
        "domain": "wgpu-queue-timestamp", "begin": "start-of-frame-encoder",
        "end": "end-of-frame-encoder-before-evidence-copies", "queue_coverage": ["graphics"],
        "presentation_included": False, "unit": "ns", "frame_ids_sha256": tick_hash,
        "valid_ticks": len(ticks), "instrumentation_state": "geometry-telemetry-on",
    }
    presentation = {
        "mode": "offscreen", "entry": "offscreen-frame-encode", "exit": "offscreen-frame-submit",
        "compositor": "none", "vsync": False, "refresh_hz": None, "limiter_hz": None,
        "buffer_count": None, "unavailable_reason": "No swapchain or display",
    }
    state_payload = {
        "schema": "aether.render-geometry-state/1", "run_id": run_id, "scenario": name,
        "invocation": invocation, "requested": capture["requested"], "capabilities": capture["capabilities"],
        "inputs": {"geometry": geometry, "trace": trace}, "frames": frames,
        "checks": baseline_checks(name, frames, (root / "frames.rgba").read_bytes(), render_px),
    }
    payloads = {
        "state": (state, write(root / "state-payload.json", state_payload)),
        "image": ({"image": image}, entry(root / "frames.rgba")),
        "timing": ({"timing": timing}, write(root / "timing-payload.json", {
            "schema": "aether.render-timestamps/1", "run_id": run_id,
            "frames": [{"tick": f["tick"], "start_ns": f["timestamp_ns"][0], "end_ns": f["timestamp_ns"][1]}
                       for f in frames],
        })),
        "presentation": ({"presentation": presentation}, write(root / "presentation-payload.json", {
            "schema": "aether.render-presentation/1", "run_id": run_id,
            "frames": [{"tick": tick, "entry": presentation["entry"], "exit": presentation["exit"]} for tick in ticks],
        })),
    }
    observations = {
        role: write(root / f"{role}.json", {
            "schema": OBSERVATION, **identity, "role": role, "facts": facts, "payload": payload,
        }) for role, (facts, payload) in payloads.items()
    }
    return write(root / "run.json", {"schema": RECEIPT, "profile": "geometry", **identity, "observations": observations})


def capture(args):
    repo = Path(__file__).resolve().parents[2]
    root = args.output.resolve()
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
    dirty = bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=repo, text=True).strip())
    root.mkdir(parents=True)
    command = ["cargo", "test", "--locked", "-p", "aether-render", "--test", "geometry_qualification",
               "--", "geometry_qualification_capture", "--exact", "--nocapture"]
    if args.release:
        command.insert(2, "--release")
    env = dict(os.environ)
    env["AETHER_GEOMETRY_CAPTURE"] = str(root)
    if args.backend:
        env["AETHER_GEOMETRY_BACKEND"] = args.backend
    if args.require_adapter:
        env["AETHER_REQUIRE_GPU"] = "1"
    if args.software:
        env["AETHER_GEOMETRY_SOFTWARE"] = "1"
    settings = {key: env[key] for key in (
        "AETHER_REQUIRE_GPU", "AETHER_GEOMETRY_BACKEND", "AETHER_GEOMETRY_SOFTWARE", "RUSTFLAGS",
        "CARGO_PROFILE_DEV_DEBUG", "CARGO_INCREMENTAL", "AETHER_DXC_DLL",
    ) if key in env}
    invocation = {
        "source_revision": revision, "dirty": dirty, "command": command, "environment": settings,
        "os_build": platform.platform(),
    }
    with (root / "capture.log").open("wb") as log:
        exit_code = subprocess.run(command, cwd=repo, env=env, stdout=log, stderr=subprocess.STDOUT).returncode
    report_path = root / "capture.json"
    result = read_json(report_path) if report_path.exists() else {"status": "failed", "reason": "no capture record"}
    result["invocation"] = invocation
    result["log"] = entry(root / "capture.log")
    result["exit_code"] = exit_code
    write(report_path, result)
    if exit_code or result["status"] != "rendered":
        print(json_text(result))
        return 77 if not exit_code and result["status"] == "skipped" else 1
    for name in WORKLOADS:
        record_run(root, name, result, invocation)
    print(f"Archived {len(WORKLOADS)} geometry receipts in {root}")
    return 0


def uint(value):
    return type(value) is int and value >= 0


def positive(value):
    return uint(value) and value > 0


def check_path(state, supported, requested):
    keys(state, ("supported", "requested", "active", "fallback"), "geometry path")
    require(type(state["supported"]) is bool and state["supported"] is supported
            and type(state["requested"]) is bool and state["requested"] is requested
            and type(state["active"]) is bool, "geometry path state disagrees with capabilities or settings")
    if state["active"]:
        require(supported and requested and state["fallback"] is None, "active geometry path has a blocker")
    else:
        require(isinstance(state["fallback"], str) and state["fallback"].strip(), "inactive path lacks a reason")


def read_geometry_run(path):
    path = path.resolve()
    receipt = read_json(path)
    keys(receipt, ("schema", "profile", "run_id", "engine", "build_sha256", "observations"), str(path))
    run_id = receipt["run_id"]
    require(receipt["schema"] == RECEIPT and receipt["profile"] == "geometry"
            and all(isinstance(receipt[k], str) and receipt[k].strip() for k in ("run_id", "engine"))
            and is_digest(receipt["build_sha256"]), "expected an identified render-run geometry profile")
    keys(receipt["observations"], ROLES, "geometry observations")
    facts, payloads = {}, {}
    for role in ROLES:
        record_path, _ = artifact(path.parent, receipt["observations"][role], role)
        record = read_json(record_path)
        keys(record, ("schema", "run_id", "engine", "build_sha256", "role", "facts", "payload"), role)
        require(record["schema"] == OBSERVATION and record["role"] == role
                and all(record[k] == receipt[k] for k in ("run_id", "engine", "build_sha256")),
                f"{role} observation identity mismatch")
        expected = ("workload", "assets", "targets", "device") if role == "state" else (role,)
        keys(record["facts"], expected, role)
        facts.update(record["facts"])
        payload, _ = artifact(path.parent, record["payload"], role)
        require(payload != record_path and payload not in payloads.values(), f"{role} requires its own payload")
        payloads[role] = payload
    state = read_json(payloads["state"])
    require(state["schema"] == "aether.render-geometry-state/1" and state["run_id"] == run_id
            and state["scenario"] in WORKLOADS, "unexpected geometry state schema, run, or workload")
    invocation = state["invocation"]
    require(isinstance(invocation["source_revision"], str)
            and re.fullmatch("[0-9a-f]{40}", invocation["source_revision"])
            and invocation["dirty"] is False and isinstance(invocation["command"], list)
            and invocation["command"] and filled(invocation["command"])
            and isinstance(invocation["environment"], dict) and filled(invocation["os_build"]),
            "geometry evidence must identify the clean source revision and command")
    for field in ("name", "backend", "class", "device_type"):
        require(isinstance(facts["device"][field], str) and filled(facts["device"][field]), f"missing device {field}")
    require(any(isinstance(facts["device"][k], str) and filled(facts["device"][k])
                for k in ("driver", "driver_info")), "missing driver identity")
    for kind, group, key in (("geometry", "assets", "geometry_sha256"), ("trace", "workload", "scene_state_sha256")):
        _, digest = artifact(path.parent, state["inputs"][kind], kind)
        require(digest == facts[group][key], f"{kind} differs from observed state")
    extent = facts["image"]["dimensions_px"]
    require(isinstance(extent, list) and len(extent) == 2 and all(positive(v) for v in extent)
            and extent == facts["targets"]["output_px"] and all(positive(v) for v in facts["targets"]["render_px"])
            and facts["image"]["pixel_format"] in ("rgba8unorm", "rgba16f-le")
            and facts["image"]["channels"] == ["R", "G", "B", "A"], "invalid capture target")
    workload, timing = facts["workload"], facts["timing"]
    require(timing["unit"] == "ns" and timing["domain"] == "wgpu-queue-timestamp"
            and timing["queue_coverage"] == ["graphics"] and timing["presentation_included"] is False
            and all(filled(timing[k]) for k in ("begin", "end", "instrumentation_state"))
            and timing["valid_ticks"] == workload["measured_ticks"] and positive(workload["measured_ticks"])
            and timing["frame_ids_sha256"] == workload["frame_ids_sha256"] and uint(workload["warmup_ticks"]),
            "invalid or inconsistent frame timing scope")
    validate_payloads(payloads, run_id, facts)
    timestamps = payload_frames(payloads["timing"], run_id, "timestamps")
    ticks = [frame["tick"] for frame in timestamps]
    require(ticks == list(range(workload["warmup_ticks"], workload["warmup_ticks"] + len(ticks)))
            and facts["image"]["capture_ticks"] == ticks, "geometry captures must cover every measured tick")
    require([f["tick"] for f in state["frames"]] == ticks, "frame telemetry ticks do not match timestamps")
    frame_ids = [f["frame_id"] for f in state["frames"]]
    require(all(uint(i) for i in frame_ids)
            and frame_ids == list(range(frame_ids[0], frame_ids[0] + len(ticks))), "frame IDs are not consecutive")
    capabilities, requested = state["capabilities"], state["requested"]
    for key in ("micromesh", "visibility_buffer", "gpu_paging", "gpu_timestamps"):
        require(type(capabilities[key]) is bool, f"missing capability {key}")
    require(capabilities["gpu_timestamps"] and filled(capabilities["enabled_features"]), "timestamps need device support")
    for frame, timestamp in zip(state["frames"], timestamps):
        require(frame["gpu_submitted"] is True and frame["timestamp_ns"] == [timestamp["start_ns"], timestamp["end_ns"]]
                and all(uint(frame[k]) for k in ("cpu_prepare_ns", "cpu_submit_ns", "cpu_scene_sync_ns")),
                "missing submission or per-frame timing telemetry")
        for key in ("micromesh", "visibility_buffer"):
            check_path(frame[key], capabilities[key], requested[key])
        require(not frame["visibility_buffer"]["active"] or frame["micromesh"]["active"],
                "visibility buffer requires active MicroMesh")
        require(frame["pixel_error"] == requested["pixel_error"], "geometry pixel error changed")
        source = frame["source"]
        require(source is not None and all(uint(source[k]) for k in (
            "instances", "unique_assets", "unique_source_triangles", "potential_full_detail_triangles",
        )) and source["unique_assets"] <= source["instances"]
            and source["unique_source_triangles"] <= source["potential_full_detail_triangles"],
            "missing or inconsistent source geometry counts")
        if frame["micromesh"]["active"]:
            allocation, cull = frame["allocation"], frame["cull"]
            require(allocation is not None and allocation["kind"] == "wgpu-logical-buffer-size"
                    and positive(allocation["id"]) and positive(frame["micromesh_instance_upload_bytes"])
                    and all(uint(allocation[key]) for key in ALLOCATION_FIELDS)
                    and positive(allocation["vertex_bytes"]) and positive(allocation["index_bytes"]),
                    "active geometry needs real allocation evidence")
            require(positive(frame["micromesh_instances"]) and cull is not None and all(uint(cull[k]) for k in (
                "selected_clusters", "selected_triangles", "indirect_triangles", "coarse_clusters", "detail_clusters",
            )) and 0 <= cull["indirect_triangles"] <= cull["selected_triangles"], "invalid GPU cull counters")
        pages = frame["page_activity"]
        if pages is not None:
            keys(pages, PAGE_FIELDS, "GPU page activity")
            require(capabilities["gpu_paging"] and all(uint(pages[k]) for k in PAGE_FIELDS)
                    and positive(pages["budget_bytes"])
                    and pages["resident_geometry_bytes"] <= pages["budget_bytes"],
                    "GPU page activity disagrees with capability or residency budget")
    return run_id, state, facts, payloads["image"]


def check_images(state, image_path, facts, expected):
    # The named checks are audited against pinned whole-frame reference captures.
    # A matching self-reported boolean cannot satisfy the release gate.
    checks = state["checks"]
    width, height = facts["image"]["dimensions_px"]
    stride = width * height * (4 if facts["image"]["pixel_format"] == "rgba8unorm" else 8)
    ticks = facts["image"]["capture_ticks"]
    data = image_path.read_bytes()
    for name, references in expected.items():
        require(isinstance(references, dict) and len(references) >= 2
                and all(is_digest(digest) for digest in references.values()), f"{name} needs pinned frame references")
        observed = checks.get(name)
        require(isinstance(observed, list) and all(uint(tick) and tick in ticks for tick in observed)
                and len(set(observed)) == len(observed) and set(map(str, observed)) == references.keys(),
                f"missing executed {name} check")
        for tick in observed:
            i = ticks.index(tick) * stride
            require(sha(data[i:i + stride]) == references[str(tick)], f"{name} capture differs at tick {tick}")


def qualify(contract, receipts):
    keys(contract, ("schema", "profile", "workloads"), "geometry contract")
    require(contract["schema"] == "aether.render-match/1" and contract["profile"] == "geometry",
            "expected an aether.render-match/1 geometry profile")
    keys(contract["workloads"], WORKLOADS, "qualification workloads")
    errors, seen, run_ids = [], set(), set()
    for path in receipts:
        try:
            run_id, state, facts, image = read_geometry_run(path)
            name = state["scenario"]
            require(name not in seen and run_id not in run_ids, "workloads need independent capture identities")
            seen.add(name)
            run_ids.add(run_id)
            expected = contract["workloads"][name]
            keys(expected, ("facts", "settings", "reference_frames"), name)
            require(expected["facts"] == facts and expected["settings"] == state["requested"],
                    f"{name} observed inputs, settings, or timing differ from the pinned contract")
            device = facts["device"]
            require(device["class"] == "Physical" and device["device_type"] in ("DiscreteGpu", "IntegratedGpu"),
                    f"{name} requires a physical GPU")
            frames = state["frames"]
            active = [f for f in frames if f["micromesh"]["active"] and f["cull"]["indirect_triangles"] > 0]
            require(active, f"{name} did not draw with MicroMesh")
            if name == "shared_asset":
                require(len({f["source"]["instances"] for f in active if f["source"]["unique_assets"] == 1}) >= 2
                        and len({tuple(f["allocation"][k] for k in ("id", *ALLOCATION_FIELDS[:3]))
                                 for f in active}) == 1,
                        "shared_asset must reuse one geometry allocation as instance count changes")
                require(any(f["cull"]["detail_clusters"] for f in active)
                        and any(f["cull"]["coarse_clusters"] for f in active), "detail transition was not exercised")
            if name == "mixed_scene":
                require(any(f["skinned"] and f["water"] and f["visibility_buffer"]["active"] for f in active),
                        "mixed_scene requires active scenery alongside skinning and water")
            if name in ("over_budget", "cold_travel", "read_faults_and_replacement"):
                require(state["capabilities"]["gpu_paging"] and all(f["page_activity"] for f in frames),
                        f"{name} requires actual GPU page activity")
                pages = [f["page_activity"] for f in frames]
                require(any(p["requests"] and p["misses"] for p in pages)
                        and any(p["uploads"] and p["upload_bytes"] for p in pages), f"{name} did not exercise page IO")
                if name in ("over_budget", "cold_travel"):
                    require(positive(state.get("unpaged_geometry_bytes"))
                            and all(state["unpaged_geometry_bytes"] > p["budget_bytes"] for p in pages)
                            and any(p["evictions"] for p in pages),
                            f"{name} did not demonstrate oversubscription and eviction")
                if name == "read_faults_and_replacement":
                    outcomes = {event["outcome"] for event in state.get("page_read_events", [])
                                if any(f["tick"] == event["tick"] for f in frames)}
                    require({"delayed", "failed", "generation_replaced"} <= outcomes,
                            "missing observed delayed read, failed read, or asset-generation replacement")
            required_checks = {
                "shared_asset": {"detail_transition", "temporal_stability"},
                "over_budget": {"coarse_fallback"},
                "mixed_scene": {"mixed_depth", "temporal_stability"},
                "entity_churn": {"temporal_stability"},
                "cold_travel": {"coarse_fallback", "temporal_stability"},
                "read_faults_and_replacement": {"delayed_read", "failed_read", "generation_replacement"},
            }
            keys(expected["reference_frames"], required_checks[name], f"{name} reference frame checks")
            check_images(state, image, facts, expected["reference_frames"])
        except (OSError, ValueError, KeyError, TypeError) as exc:
            errors.append(f"{path}: {exc}")
    if missing := set(WORKLOADS) - seen:
        errors.append(f"missing workloads: {', '.join(sorted(missing))}")
    return {"qualified": not errors, "workloads": sorted(seen), "errors": errors}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    run = modes.add_parser("capture")
    run.add_argument("output", type=Path)
    run.add_argument("--backend", choices=("dx12", "vulkan", "metal"))
    run.add_argument("--release", action="store_true")
    adapter = run.add_mutually_exclusive_group()
    adapter.add_argument("--require-adapter", action="store_true")
    adapter.add_argument("--software", action="store_true")
    gate = modes.add_parser("qualify")
    gate.add_argument("contract", type=Path)
    gate.add_argument("receipts", type=Path, nargs="+")
    args = parser.parse_args()
    try:
        if args.mode == "capture":
            return capture(args)
        result = qualify(read_json(args.contract), args.receipts)
        print(json_text(result))
        return 0 if result["qualified"] else 1
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as exc:
        print(str(exc), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
