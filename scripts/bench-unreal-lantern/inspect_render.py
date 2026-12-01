from collections import defaultdict
from hashlib import file_digest
import json
import sys
from pathlib import Path
import re

import numpy as np
import OpenEXR
from PIL import Image

base = Path(sys.argv[1]).resolve()


def file_receipt(path):
    with path.open("rb") as source:
        return {
            "path": path.relative_to(base).as_posix(),
            "bytes": path.stat().st_size,
            "sha256": file_digest(source, "sha256").hexdigest(),
        }


def pixel_bbox(mask):
    y, x = np.where(mask)
    return [int(x.min()), int(y.min()), int(x.max()), int(y.max())] if x.size else None


def png_receipt(path):
    with Image.open(path) as picture:
        pix = np.asarray(picture.convert("RGBA"))
        rgb = pix[:, :, :3]
        alpha = pix[:, :, 3]
        center = rgb[100:650, 440:835].copy()
        corners = rgb[[0, -1], :, :][:, [0, -1], :]
        return {
            **file_receipt(path),
            "mode": picture.mode,
            "size": list(picture.size),
            "rgb_unique_count": int(np.unique(rgb.reshape(-1, 3), axis=0).shape[0]),
            "near_black_fraction": float(np.mean(np.max(rgb, axis=2) <= 4)),
            "center_std_8bit": float(np.std(center)),
            "corner_rgb": corners.reshape(-1, 3).tolist(),
            "alpha_range": [int(alpha.min()), int(alpha.max())],
            "alpha_opaque_fraction": float(np.mean(alpha == 255)),
            "alpha_nonzero_bbox": pixel_bbox(alpha > 0),
        }


def exr_receipt(path):
    with OpenEXR.File(str(path), separate_channels=True) as picture:
        header = picture.header()
        lo, hi = header["dataWindow"]
        channels = {}
        for name, channel in picture.channels().items():
            pix = channel.pixels
            finite = pix[np.isfinite(pix)]
            channels[name] = {
                "dtype": str(pix.dtype),
                "nonfinite": int(pix.size - finite.size),
                "min": float(finite.min()),
                "median": float(np.median(finite)),
                "max": float(finite.max()),
            }
        return {
            **file_receipt(path),
            "size": (hi - lo + 1).tolist(),
            "compression": str(header.get("compression")),
            "channels": channels,
        }


def validated_render(preset):
    render_dir = base / "Images" / preset
    pngs = [png_receipt(p) for p in render_dir.rglob("*.png")]
    exrs = [exr_receipt(p) for p in render_dir.rglob("*.exr")]
    reasons = []
    if len(pngs) != 1 or len(exrs) != 1:
        reasons.append("Expected exactly one PNG and one EXR")
    for png in pngs:
        if png["size"] != [1280, 720] or png["rgb_unique_count"] < 100:
            reasons.append("PNG dimensions or pixel variation differ from expected")
    for exr in exrs:
        if exr["size"] != [1280, 720] or len(exr["channels"]) < 3:
            reasons.append("EXR dimensions or channels differ from expected")
        if any(channel["nonfinite"] for channel in exr["channels"].values()):
            reasons.append("EXR contains nonfinite samples")
    log = base / "Logs" / f"{preset}-gpu.log"
    markers = defaultdict(list)
    for line in log.read_text("utf-8", errors="replace").splitlines():
        if "LogMovieRenderPipeline" in line and not re.search(r"Cached original|Setting CVar", line):
            markers["movie_render_pipeline"].append(line)
        if re.search(r"LogD3D12RHI:.*(RTX|Ray Tracing|Driver Version)|LogRHI:.*(D3D12|GPU)", line):
            markers["device"].append(line)
    process_receipt = base / "Logs" / f"{preset}-receipt.json"
    process = json.loads(process_receipt.read_text("utf-8-sig")) if process_receipt.exists() else None
    return {
        "basic_pixel_checks_passed": not reasons,
        "basic_pixel_check_errors": reasons,
        "pngs": pngs,
        "exrs": exrs,
        "process": process,
        "log_markers": dict(markers),
    }


receipt = {preset: validated_render(preset) for preset in ("Lumen", "PathReference", "PathConverged")}
output = base / "Logs" / "image-receipt.json"
output.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
for preset, render in receipt.items():
    print(preset, json.dumps({k: v for k, v in render.items() if k != "log_markers"}))
