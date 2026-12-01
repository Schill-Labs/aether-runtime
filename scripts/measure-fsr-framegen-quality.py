"""Score full-tick FSR output and baselines against independently rendered midpoints."""

import hashlib
import json
import math
from pathlib import Path
import sys

import numpy as np


METHODS = ("fsr", "previous_endpoint", "linear_blend")
REGIONS = ("all", "moving_foreground", "static_visible_background", "disoccluded_background")


def read_frame(path, width, height):
    data = path.read_bytes()
    if len(data) != width * height * 8:
        raise ValueError(f"Unexpected RGBA16F size in {path}")
    rgba = np.frombuffer(data, dtype="<f2").reshape(height, width, 4)
    if not np.isfinite(rgba).all():
        raise ValueError(f"Nonfinite data in {path}")
    return rgba[:, :, :3].astype(np.float32), hashlib.sha256(data).hexdigest()


def coverage(projected, center, half_size):
    return np.all(np.abs(projected - center) < half_size, axis=-1)


def masks(capture, pair, width, height):
    fixture = capture["fixture"]
    foreground_depth = fixture["camera_z"] - fixture["foreground_z"]
    background_depth = fixture["camera_z"] - fixture["background_z"]
    half_size = np.asarray(fixture["foreground_half_extents"])
    focal = height / (2 * math.tan(math.radians(fixture["vertical_fov_deg"]) / 2))
    yy, xx = np.indices((height, width), dtype=np.float64)
    rays = np.stack(((xx + .5 - width/2) / focal, (height/2 - yy - .5) / focal), axis=-1)

    mid = pair["midpoint"]
    foreground = coverage(np.asarray(mid["camera_xy"]) + rays * foreground_depth,
                          mid["foreground_xy"], half_size)
    background_points = np.asarray(mid["camera_xy"]) + rays * background_depth

    def from_endpoint(endpoint):
        relative = background_points - endpoint["camera_xy"]
        occluded = coverage(np.asarray(endpoint["camera_xy"]) + relative * foreground_depth / background_depth,
                            endpoint["foreground_xy"], half_size)
        screen = relative * focal / background_depth
        in_view = np.all(np.abs(screen) < [width/2, height/2], axis=-1)
        return occluded, in_view

    prior_occluded, prior_in_view = from_endpoint(pair["previous"])
    current_occluded, current_in_view = from_endpoint(pair["current"])
    return {
        "all": np.ones((height, width), dtype=bool),
        "moving_foreground": foreground,
        "static_visible_background": ~foreground & ~prior_occluded & ~current_occluded & prior_in_view & current_in_view,
        "disoccluded_background": ~foreground & prior_occluded & prior_in_view,
    }


def summarize(squared, absolute, pixels):
    channels = pixels * 3
    return {
        "pixels": pixels,
        "linear_rgb_rmse": math.sqrt(squared / channels),
        "linear_rgb_mae": absolute / channels,
    }


def score(capture_dir, report_path):
    capture_dir = Path(capture_dir)
    capture = json.loads((capture_dir / "capture.json").read_text())
    width, height = capture["render_extent"]
    if capture["generated_extent"] != [width, height] or capture["jitter_px"] != [0.0, 0.0]:
        raise ValueError("Expected matching extents and zero raster jitter")
    totals = {region: np.zeros((len(METHODS), 3), dtype=np.float64) for region in REGIONS}
    pairs = []
    for pair in capture["pairs"]:
        tick = pair["end_tick"]
        folder = capture_dir / f"pair-{tick:02}"
        frames = {}
        hashes = {}
        for name in ("previous", "current", "generated", "midpoint"):
            frames[name], hashes[name] = read_frame(folder / f"{name}.rgba16f", width, height)
        if hashes["generated"] in (hashes["previous"], hashes["current"]):
            raise ValueError(f"Generated frame repeats an endpoint at tick {tick}")
        support = masks(capture, pair, width, height)
        foreground = support["moving_foreground"]
        # Validate geometry projection only against the independently rendered red foreground.
        rendered_foreground = frames["midpoint"][:, :, 0] > 1.6 * frames["midpoint"][:, :, 1]
        iou = (foreground & rendered_foreground).sum() / (foreground | rendered_foreground).sum()
        if iou < 0.995:
            raise ValueError(f"Foreground projection disagrees with rendered midpoint at {tick}: IoU={iou:.6f}")
        if (support["moving_foreground"] & support["disoccluded_background"]).any() or (
            support["static_visible_background"] & support["disoccluded_background"]
        ).any():
            raise ValueError("Projected masks overlap")

        candidates = (frames["generated"], frames["previous"], (frames["previous"] + frames["current"]) * 0.5)
        differences = [frame - frames["midpoint"] for frame in candidates]
        metrics = {}
        for region, mask in support.items():
            metrics[region] = {}
            pixels = int(mask.sum())
            if pixels == 0:
                raise ValueError(f"Empty {region} mask at tick {tick}")
            for index, (method, error) in enumerate(zip(METHODS, differences, strict=True)):
                selected = error[mask]
                squared = float(np.square(selected).sum(dtype=np.float64))
                absolute = float(np.abs(selected).sum(dtype=np.float64))
                totals[region][index] += [squared, absolute, pixels]
                metrics[region][method] = summarize(squared, absolute, pixels)
        pairs.append({"end_tick": tick, "rendered_foreground_iou": float(iou),
                      "sha256": hashes, "metrics": metrics})

    aggregate = {
        region: {
            method: summarize(row[0], row[1], int(row[2]))
            for method, row in zip(METHODS, values, strict=True)
        }
        for region, values in totals.items()
    }
    report = {
        "capture": capture,
        "scope": "scene-linear RGB, native dimensions, 0.5-tick ground truth",
        "baselines": {"previous_endpoint": "choose previous on midpoint tie", "linear_blend": "0.5 per endpoint"},
        "regions": {
            "all": "every pixel",
            "moving_foreground": "moving rectangle visible at reference midpoint",
            "static_visible_background": "midpoint background point in both endpoint frusta and unoccluded in both",
            "disoccluded_background": "midpoint background point in previous frustum but covered by previous rectangle",
        },
        "aggregate": aggregate,
        "pairs": pairs,
    }
    Path(report_path).write_text(json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf8")
    print(json.dumps(aggregate, indent=2, allow_nan=False))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: measure-fsr-framegen-quality.py <capture-dir> <report.json>")
    score(*sys.argv[1:])
