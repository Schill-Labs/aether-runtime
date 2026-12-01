from bisect import bisect_left
import csv
from hashlib import file_digest
import json
import sys
import math
from pathlib import Path

import numpy as np
from PIL import Image

base = Path(sys.argv[1]).resolve()

def describe(values):
    return {
        "p50_ms": float(np.median(values)),
        "p95_ms": float(np.percentile(values, 95)),
        "p99_ms": float(np.percentile(values, 99)),
        "mean_ms": float(np.mean(values)),
        "max_ms": float(np.max(values)),
    }

def frame_intervals(tag):
    path = base / "Logs" / "insights" / f"{tag}-graphics.csv"
    with path.open(newline="", encoding="utf-8-sig") as source:
        events = list(csv.DictReader(source))
    assert len(events) > 150
    assert all(row["ThreadId"] == "65536" for row in events)
    lumen = sorted(float(row["StartTime"]) for row in events if row["TimerName"] == "LumenReflections")
    raw_frames = sorted(
        (float(row["StartTime"]), float(row["EndTime"]), float(row["Duration"]))
        for row in events if row["TimerName"] == "Frame" and row["Depth"] == "0"
    )
    assert raw_frames, "No outer graphics Frame scopes"
    valid = []
    for start, end, duration in raw_frames:
        idx = bisect_left(lumen, start - 1e-6)
        if idx < len(lumen) and lumen[idx] <= end + 1e-6:
            assert math.isfinite(duration) and duration > 0 and end > start
            valid.append((start, end, duration))
    render_frames = valid[30:]
    assert len(render_frames) >= 120, f"{tag} has just {len(render_frames)} measured Lumen frames"
    assert all(right[0] >= left[1] - 1e-6 for left,right in zip(render_frames, render_frames[1:]))
    durations = np.array([duration * 1000 for _, _, duration in render_frames])
    cadence = np.diff([start * 1000 for start, _, _ in render_frames])
    return {
        "outer_graphics_frame_scope_count": len(raw_frames),
        "lumen_reflection_scopes": len(lumen),
        "matched_lumen_frame_count": len(valid),
        "warmup_lumen_frames_excluded": 30,
        "measured_frames": len(render_frames),
        "graphics_frame_gpu": describe(durations),
        "graphics_frame_inter_start_cadence": describe(cadence),
        "first_measured_scope_start_seconds": render_frames[0][0],
        "last_measured_scope_end_seconds": render_frames[-1][1],
    }

def viewport(tag, width, height):
    image = base / "Images" / f"{tag}.png"
    with Image.open(image) as screenshot:
        assert screenshot.size == (width,height), screenshot.size
        rgb = np.asarray(screenshot.convert("RGB"))
    # Before the floor horizon, only the calibrated Lantern can fill the backdrop.
    region = rgb[:int(0.34 * height)]
    bg = rgb[0,0]
    y,x = np.where(np.max(np.abs(region.astype(np.int16) - bg), axis=-1) > 6)
    bounds = np.array([x.min()/width,y.min()/height,x.max()/width,y.max()/height])
    assert np.all(np.abs(bounds - np.array([453/1280,26/720,812/1280,.34])) < .025), (
        f"{tag} viewport does not show the calibrated Lantern camera", bounds.tolist()
    )
    with image.open("rb") as file:
        sha = file_digest(file, "sha256").hexdigest()
    log = (base / "Logs" / f"{tag}-game.log").read_text("utf-8", errors="replace")
    checked = [
        'r.ScreenPercentage = "100"', 'r.SecondaryScreenPercentage.GameViewport = "100"',
        'r.DynamicRes.OperationMode = "0"', 'r.TemporalAA.Upsampling = "0"',
        'r.AntiAliasingMethod = "2"', 'r.VSync = "0"', 't.MaxFPS = "0"',
        'LogLoad: LoadMap: /Game/Studio/LanternStudio',
    ]
    for entry in checked:
        assert entry in log, f"Runtime log missing {entry!r}"
    return {
        "viewport_pixels": [width,height],
        "capture_sha256": sha,
        "capture_normalized_upper_object_bounds": bounds.tolist(),
        "verified_runtime_settings": checked,
        "aa": "native Temporal AA",
        "present": "offscreen, no physical display present measured",
        **frame_intervals(tag),
    }

receipt = base / "Logs" / "viewport-profiles.json"
profiles = json.loads(receipt.read_text("utf-8-sig")) if receipt.exists() else {
    "720p": (1280, 720), "4k": (3840, 2160),
}
result = {tag: viewport(tag, *size) for tag, size in profiles.items()}
(base / "Logs" / "realtime-benchmark.json").write_text(json.dumps(result, indent=2)+"\n", encoding="utf-8")
print(json.dumps(result))
