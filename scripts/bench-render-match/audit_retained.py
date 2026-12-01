"""Audit retained Studio and Sponza captures without calculating comparison scores."""

import argparse
from collections import Counter
import csv
import hashlib
import json
from pathlib import Path
import re
import struct

from preflight import read_json, require


BROWSER = {
    "studio": "photoreal-studio/studio-local-lighting-release/frame-timings/browser-benchmark.json",
    "sponza": "photoreal-studio/sponza-traversal-daylight/browser-benchmark.json",
}
UNREAL = {
    "studio": ("unreal-photoreal-three-resolution", "1080p", "1080p.png",
               "studio-graphics-scope-audit.csv", "/Game/Studio/LanternStudio"),
    "sponza": ("unreal-sponza-traversal", "timing", "sponza-1080p.png",
               "graphics-scope-audit.csv", "/Game/Sponza/Traversal"),
}
SHARED_DIFFERENCES = (
    "Aether's spatial SMAA and Unreal's steady-state temporal TAA use different resolve and history.",
    "Hardware Lumen diffuse GI and reflections run in Unreal. Aether uses environment and local-light approximations.",
    "Aether's ACESFilmic/sRGB display and Unreal's stock display pipeline lack identical transfer/readback evidence.",
    "Browser rAF/WebGL query wraps renderer.render; UE Insights GPU Graphics0 outer Frame spans different work.",
    "Aether submits a WebGL canvas to headless Chromium; UE uses -RenderOffscreen. No common compositor or swapchain boundary.",
    "The records lack identical per-tick image target, pose/projection readback, and timer-domain evidence.",
    "Texture source identity does not prove equal decoded mips, filtering, tangent reconstruction or alpha cutoffs.",
)
DIFFERENCES = {
    "studio": (
        "Aether reads the HDRI with an authored ground visibility map and local probe; UE uses a rotated Skylight cubemap and Lumen. The decoded directional radiance and filtering were not recorded in both runtimes.",
        "The environment-only Studio has no analytical sun or fill. The receipts have no strict observed lighting inventory or identical display transform.",
    ),
    "sponza": (
        "Aether courtyard generated LDR sRGB environment and the UE RGBE derivative have distinct storage, projection and filtering. Common decoded world-space radiance is unproven.",
        "Both author sun and fill cues; Aether also uses ambient and hemisphere lights. UE has no equivalent light terms in the saved assembly.",
        "Aether balanced enables VSM shadows and bloom and uses courtyard fog. UE records ShadowDepths and Lumen; bloom is configured off and the Aether fog is absent from the assembly.",
    ),
}


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def png_extent(path):
    with path.open("rb") as stream:
        header = stream.read(24)
    require(header[:8] == b"\x89PNG\r\n\x1a\n" and header[12:16] == b"IHDR", f"Not a PNG: {path}")
    return list(struct.unpack(">II", header[16:24]))


def trace_scopes(path):
    with path.open(newline="", encoding="utf-8-sig") as stream:
        scopes = Counter()
        for row in csv.DictReader(stream):
            require(row["ThreadId"] == "65536", f"{path}: non-Graphics0 event")
            name = row["TimerName"]
            if name in ("TAA", "TemporalSuperResolution", "LumenScreenProbeGather", "LumenReflections",
                        "ShadowDepths", "PostProcessing") or (name == "Frame" and row["Depth"] == "0"):
                scopes[name] += 1
    require(all(scopes[name] > 30 for name in ("Frame", "TAA", "LumenReflections",
                                               "LumenScreenProbeGather", "PostProcessing")),
            f"{path}: missing steady-state Lumen or native TAA scopes")
    return dict(scopes)


def capture(root, scene):
    browser = root / BROWSER[scene]
    receipt = read_json(browser)
    selected, = (item for item in receipt["scenarios"] if item["canvas_px"] == [1920, 1080])
    browser_png = browser.parent / selected["capture"]
    ue, tag, png, scope_file, level = UNREAL[scene]
    log_file = root / ue / "Logs" / f"{tag}-game.log"
    log = log_file.read_text(encoding="utf-8", errors="replace")
    expected = ("-RenderOffscreen", f"LoadMap: {level}", "r.Lumen.HardwareRayTracing:1",
                'r.ScreenPercentage = "100"', 'r.DynamicRes.OperationMode = "0"',
                'r.AntiAliasingMethod = "2"')
    for marker in expected:
        require(marker in log, f"{log_file}: missing {marker}")
    later = dict(re.findall(r'\b(r\.(?:AntiAliasingMethod|BloomQuality|VSync)) = "([^"]+)"', log))
    ue_png = root / ue / "Images" / png
    trace = root / UNREAL["sponza"][0] / "Logs" / scope_file
    report = {
        "eligible": False,
        "aether": {
            "browser": receipt["browser"], "headed": receipt["headed"], "scene": selected["scene"],
            "tier": selected["tier"], "adapter": selected["gpu"], "canvas_px": selected["canvas_px"],
            "composer_px": selected["composer_px"], "image_px": png_extent(browser_png),
            "warmup_ticks": receipt["warmup_frames"], "sample_ticks": receipt["measured_frames"],
            "timer_status": selected["gpu_timer_status"], "harness_revision": receipt["harness_revision"],
        },
        "unreal": {
            "image_px": png_extent(ue_png), "log_markers": list(expected), "last_echoed_cvars": later,
            "gpu_scope_occurrences": trace_scopes(trace),
        },
        "mismatches_or_missing_evidence": [*SHARED_DIFFERENCES, *DIFFERENCES[scene]],
        "source_sha256": {path.relative_to(root).as_posix(): sha(path)
                          for path in (browser, browser_png, log_file, ue_png, trace)},
    }
    if scene == "sponza":
        assembly = root / ue / "Input/contract.json"
        imported = root / ue / "Logs/import.json"
        assembly_data = read_json(assembly)
        import_data = read_json(imported)
        meshes = import_data["meshes"]
        triangles = sum(part["triangles_if_render_data_available"] for part in meshes.values())
        require(len(meshes) == selected["model"]["primitives"] == 103
                and triangles == selected["model"]["triangles"] == 262267
                and len(import_data["textures"]) == assembly_data["source_images"] == 69
                and import_data["material_count"] == selected["model"]["materials"] == 25,
                "Sponza import geometry/material contract drift")
        require(receipt["asset_manifest_sha256"] == assembly_data["source_manifest_sha256"]
                and receipt["scene_sha256"] == assembly_data["source_scene_sha256"]
                and receipt["camera_traversal"] == assembly_data["traversal"],
                "Sponza source hash or key-pose mismatch")
        report["shared_scene_inputs"] = {"primitives": len(meshes), "triangles": triangles,
                                         "materials": import_data["material_count"], "images": 69,
                                         "camera_key_poses": len(receipt["camera_traversal"]),
                                         "manifest_sha256": receipt["asset_manifest_sha256"],
                                         "scene_sha256": receipt["scene_sha256"]}
        for path in (assembly, imported, root / ue / "Input/Courtyard.hdr"):
            report["source_sha256"][path.relative_to(root).as_posix()] = sha(path)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    root = args.evidence.resolve()
    print(json.dumps({name: capture(root, name) for name in BROWSER}, indent=2))


if __name__ == "__main__":
    main()
