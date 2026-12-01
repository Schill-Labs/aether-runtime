"""Reject cross-engine benchmark inputs until both observed runs meet one contract."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import sys


CONTRACT = "aether.render-match/1"
RECEIPT = "aether.render-run/1"
OBSERVATION = "aether.render-observation/1"
GROUPS = {
    "workload": ("warmup_ticks", "measured_ticks", "frame_ids_sha256", "simulation_hz",
                 "camera_path_sha256", "camera_projection_sha256", "scene_state_sha256"),
    "assets": ("geometry_sha256", "transforms_sha256", "triangle_count", "texture_texels_sha256",
               "material_parameters_sha256", "texture_sampling_sha256", "lod_policy_sha256"),
    "lighting": ("environment", "direct_lights", "ambient_lights", "sky_background"),
    "color": ("working_primaries", "working_transfer", "output_primaries", "output_transfer",
              "reference_white_nits", "exposure"),
    "targets": ("render_px", "output_px", "render_scale", "dynamic_resolution",
                "depth_format", "scene_color_format"),
    "device": ("os_build", "adapter_id", "driver_version", "display_mode"),
    "image": ("capture_ticks", "dimensions_px", "stage", "channels", "pixel_format",
              "alpha_mode", "orientation", "color_space"),
    "presentation": ("mode", "entry", "exit", "compositor", "vsync", "refresh_hz",
                     "limiter_hz", "buffer_count"),
    "timing": ("domain", "begin", "end", "queue_coverage", "presentation_included",
               "unit", "frame_ids_sha256", "valid_ticks", "instrumentation_state"),
}
EFFECTS = (
    "direct_shadows", "environment_visibility", "ambient_occlusion", "diffuse_gi",
    "specular_ibl", "scene_reflections", "ray_tracing", "decals", "transparency",
    "subsurface_scattering", "volumetric_lighting", "fog", "anti_aliasing",
    "spatial_upscaling", "temporal_upscaling", "frame_generation", "exposure_adaptation",
    "tone_mapping", "color_grading", "bloom", "glare", "lens_flares", "motion_blur",
    "depth_of_field", "film_grain", "vignette", "chromatic_aberration", "distortion",
    "sharpening", "dithering",
)
ROLES = {
    "state": ("workload", "assets", "lighting", "color", "targets", "device", "effects"),
    "image": ("image",),
    "presentation": ("presentation",),
    "timing": ("timing",),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def keys(value, expected, label):
    require(isinstance(value, dict), f"{label} must be an object")
    missing = set(expected) - value.keys()
    extra = value.keys() - set(expected)
    require(not (missing or extra), f"{label} missing {sorted(missing)}; unexpected {sorted(extra)}")


def is_digest(value):
    return isinstance(value, str) and bool(re.fullmatch(r"[0-9a-f]{64}", value))


def is_number(value):
    return type(value) in (int, float) and math.isfinite(value)


def nontext(value):
    raise ValueError(f"Non-finite JSON number {value}")


def distinct_dict(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"Duplicate JSON key {key}")
        result[key] = value
    return result


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"), parse_constant=nontext,
                      object_pairs_hook=distinct_dict)


def filled(value):
    if isinstance(value, dict):
        return all(filled(item) for item in value.values())
    if isinstance(value, list):
        return all(filled(item) for item in value)
    if isinstance(value, str):
        return bool(value.strip()) and value.strip().lower() not in {
            "undefined", "unknown", "unmeasured", "unavailable", "n/a", "tbd",
        }
    return type(value) is bool or is_number(value)


def json_text(value):
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":"))


def validate_effect(value, label):
    keys(value, ("enabled", "algorithm", "parameters"), label)
    require(type(value["enabled"]) is bool, f"{label}.enabled must be boolean")
    require(isinstance(value["parameters"], dict), f"{label}.parameters must be an object")
    if value["enabled"]:
        require(isinstance(value["algorithm"], str) and value["algorithm"].strip()
                and value["algorithm"] != "off" and filled(value["algorithm"])
                and value["parameters"] and filled(value["parameters"]),
                f"{label} requires a versioned algorithm and complete parameter signature")
    else:
        require(value["algorithm"] == "off" and value["parameters"] == {},
                f"{label} must record off explicitly")


def validate_facts(facts, label):
    keys(facts, (*GROUPS, "effects"), label)
    for group, fields in GROUPS.items():
        keys(facts[group], fields, f"{label}.{group}")
        for field, value in facts[group].items():
            path = f"{label}.{group}.{field}"
            require(filled(value),
                    f"{path} requires an observed value")
            if field.endswith("_sha256"):
                require(is_digest(value), f"{path} must be a SHA-256")
            if field.endswith("_px"):
                require(isinstance(value, list) and len(value) == 2
                        and all(type(i) is int and i > 0 for i in value), f"{path} has invalid dimensions")
            if field in ("dynamic_resolution", "vsync", "presentation_included"):
                require(type(value) is bool, f"{path} must be boolean")
    keys(facts["effects"], EFFECTS, f"{label}.effects")
    for name, effect in facts["effects"].items():
        validate_effect(effect, f"{label}.effects.{name}")

    lighting = facts["lighting"]
    validate_effect(lighting["environment"], f"{label}.lighting.environment")
    if lighting["environment"]["enabled"]:
        parameters = lighting["environment"]["parameters"]
        for key in ("decoded_world_radiance_sha256", "basis_sha256", "sampler_sha256"):
            require(is_digest(parameters.get(key)), f"{label}.lighting.environment.{key} must be a SHA-256")
        require(is_number(parameters.get("multiplier")) and parameters["multiplier"] > 0,
                f"{label}.lighting.environment.multiplier needs positive linear intensity")
    for group in ("direct_lights", "ambient_lights"):
        require(isinstance(lighting[group], list), f"{label}.lighting.{group} must be a list")
        for light in lighting[group]:
            validate_effect(light, f"{label}.lighting.{group}")
            require(light["enabled"], f"{label}.lighting.{group} contains an inactive light")
    require(isinstance(lighting["sky_background"], dict) and lighting["sky_background"],
            f"{label}.lighting.sky_background requires the visible background signature")

    workload = facts["workload"]
    require(type(workload["warmup_ticks"]) is int and workload["warmup_ticks"] >= 0,
            f"{label} must record nonnegative warmup ticks")
    require(type(workload["measured_ticks"]) is int and workload["measured_ticks"] > 0,
            f"{label} must record positive measured ticks")
    require(is_number(workload["simulation_hz"]) and workload["simulation_hz"] > 0,
            f"{label} must record the simulation clock")
    require(type(facts["assets"]["triangle_count"]) is int and facts["assets"]["triangle_count"] >= 0,
            f"{label} must record the triangle count")
    require(facts["timing"]["frame_ids_sha256"] == workload["frame_ids_sha256"]
            and type(facts["timing"]["valid_ticks"]) is int
            and facts["timing"]["valid_ticks"] == workload["measured_ticks"],
            f"{label} timestamps must cover exactly the measured simulation ticks")
    image = facts["image"]
    require(image["dimensions_px"] == facts["targets"]["output_px"],
            f"{label} must read back the full output image")
    ticks = image["capture_ticks"]
    require(isinstance(ticks, list) and ticks and all(type(tick) is int and tick >= 0 for tick in ticks)
            and sorted(set(ticks)) == ticks, f"{label} must record the sorted image capture ticks")
    require(isinstance(image["pixel_format"], str) and image["pixel_format"] in ("rgba16f-le", "rgba8unorm")
            and image["channels"] == ["R", "G", "B", "A"], f"{label} requires a canonical RGBA readback")
    require(is_number(facts["color"]["reference_white_nits"]) and facts["color"]["reference_white_nits"] > 0
            and is_number(facts["color"]["exposure"]) and facts["color"]["exposure"] > 0,
            f"{label} must record reference white and exposure")
    require(isinstance(facts["timing"]["queue_coverage"], list) and facts["timing"]["queue_coverage"],
            f"{label} must name each measured queue")
    require(facts["timing"]["unit"] == "ns", f"{label} must normalize timestamps to nanoseconds")


def artifact(root, entry, label):
    keys(entry, ("path", "sha256"), label)
    require(is_digest(entry["sha256"]) and isinstance(entry["path"], str) and entry["path"],
            f"{label} requires a relative path and SHA-256")
    relative = Path(entry["path"])
    path = (root / relative).resolve()
    require(not relative.anchor and path.is_relative_to(root), f"{label} escapes the evidence directory")
    require(path.is_file() and path.stat().st_size > 0, f"{label} missing or empty: {relative}")
    with path.open("rb") as stream:
        observed = hashlib.file_digest(stream, "sha256").hexdigest()
    require(observed == entry["sha256"], f"{label} SHA-256 mismatch: {relative}")
    return path, observed


def payload_frames(path, run, kind):
    record = read_json(path)
    keys(record, ("schema", "run_id", "frames"), str(path))
    require(record["schema"] == f"aether.render-{kind}/1" and record["run_id"] == run
            and isinstance(record["frames"], list), f"{path}: capture run or schema mismatch")
    return record["frames"]


def validate_payloads(paths, run, facts):
    timestamps = payload_frames(paths["timing"], run, "timestamps")
    ticks = []
    for frame in timestamps:
        keys(frame, ("tick", "start_ns", "end_ns"), "timestamp frame")
        tick, start, end = frame["tick"], frame["start_ns"], frame["end_ns"]
        require(all(type(i) is int for i in (tick, start, end)) and tick >= 0 and 0 <= start < end,
                "Invalid per-tick hardware timestamp range")
        ticks.append(tick)
    expected_digest = hashlib.sha256(json_text(ticks).encode("utf-8")).hexdigest()
    require(len(ticks) == facts["timing"]["valid_ticks"] and sorted(set(ticks)) == ticks
            and expected_digest == facts["timing"]["frame_ids_sha256"],
            "Timestamp payload lacks the exact ordered measured ticks")

    present = facts["presentation"]
    frames = payload_frames(paths["presentation"], run, "presentation")
    for frame in frames:
        keys(frame, ("tick", "entry", "exit"), "presentation frame")
        require(type(frame["tick"]) is int
                and (frame["entry"], frame["exit"]) == (present["entry"], present["exit"]),
                "Observed presentation boundaries differ from the receipt")
    require([frame["tick"] for frame in frames] == ticks,
            "Presentation payload lacks the exact ordered measured ticks")

    image = facts["image"]
    require(set(image["capture_ticks"]) <= set(ticks), "Readback tick is outside the timed set")
    width, height = image["dimensions_px"]
    bytes_per_pixel = 8 if image["pixel_format"] == "rgba16f-le" else 4
    require(paths["image"].stat().st_size == width * height * bytes_per_pixel * len(image["capture_ticks"]),
            "Readback byte count does not match the full-frame capture descriptor")


def read_run(path):
    receipt = read_json(path)
    require(isinstance(receipt, dict) and receipt.get("schema") == RECEIPT,
            f"{path}: unsupported receipt; a legacy benchmark or launch log cannot prove render parity")
    keys(receipt, ("schema", "run_id", "engine", "build_sha256", "observations"), str(path))
    run = receipt["run_id"]
    engine = receipt["engine"]
    build = receipt["build_sha256"]
    require(isinstance(run, str) and run.strip() and isinstance(engine, str) and engine.strip()
            and is_digest(build), f"{path}: missing capture identity")
    keys(receipt["observations"], ROLES, "observations")
    facts = {}
    artifacts = set()
    payloads = {}
    for role, groups in ROLES.items():
        label = f"{engine}.{role}"
        location, _ = artifact(path.parent, receipt["observations"][role], label)
        record = read_json(location)
        keys(record, ("schema", "run_id", "engine", "build_sha256", "role", "facts", "payload"), label)
        require((record["schema"], record["run_id"], record["engine"], record["build_sha256"], record["role"])
                == (OBSERVATION, run, engine, build, role), f"{label} belongs to another run or role")
        keys(record["facts"], groups, f"{label}.facts")
        facts.update(record["facts"])
        payload, sha = artifact(path.parent, record["payload"], f"{label}.payload")
        require(payload != location and sha not in artifacts, f"{label} must reference distinct raw capture evidence")
        if role != "image":
            artifacts.add(sha)
        payloads[role] = payload
    validate_facts(facts, engine)
    validate_payloads(payloads, run, facts)
    return run, engine, facts, artifacts


def mismatches(expected, actual, path=""):
    if isinstance(expected, dict) and isinstance(actual, dict) and expected.keys() == actual.keys():
        for key in expected:
            yield from mismatches(expected[key], actual[key], f"{path}.{key}" if path else key)
    elif json_text(expected) != json_text(actual):
        yield f"{path}: expected {json_text(expected)}, observed {json_text(actual)}"


def preflight(contract_path, left_path, right_path):
    contract = read_json(contract_path)
    keys(contract, ("schema", "facts"), "contract")
    require(contract["schema"] == CONTRACT, "Unsupported comparison contract")
    validate_facts(contract["facts"], "contract")
    runs = []
    errors = []
    for path in (left_path, right_path):
        try:
            runs.append(read_run(path.resolve()))
        except (ValueError, OSError) as exc:
            errors.append(str(exc))
    for _, engine, facts, _ in runs:
        errors.extend(f"{engine}: {item}" for item in mismatches(contract["facts"], facts))
    if len(runs) == 2:
        left, right = runs
        if left[0] == right[0] or left[3] & right[3]:
            errors.append("The two runs must provide independent observations and raw capture evidence")
    return {"eligible": not errors, "runs": [run for run, _, _, _ in runs], "errors": errors}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("contract", type=Path)
    parser.add_argument("left", type=Path)
    parser.add_argument("right", type=Path)
    args = parser.parse_args()
    try:
        result = preflight(args.contract, args.left, args.right)
    except (ValueError, OSError) as exc:
        result = {"eligible": False, "runs": [], "errors": [str(exc)]}
    print(json.dumps(result, indent=2))
    return 0 if result["eligible"] else 1


if __name__ == "__main__":
    sys.exit(main())
