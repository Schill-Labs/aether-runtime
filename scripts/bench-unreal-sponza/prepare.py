"""Prepare the pinned Sponza input and common camera trajectory for Unreal."""
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import shutil
import sys

import numpy as np


WARMUP, MEASURED = 30, 120
SIZE, FOV = (1920, 1080), 65


def srgb_to_linear(rgb):
    return np.where(rgb <= .04045, rgb / 12.92, ((rgb + .055) / 1.055) ** 2.4)


def hex_rgb(value):
    return srgb_to_linear(np.array(list(bytes.fromhex(value)), dtype=float) / 255)


def studio_cubemap(path):
    # Match Aether's courtyard procedural equirectangular texture, including its
    # quantization and sRGB upload. HDR scanlines start at the north pole.
    y, x = np.indices((256, 256), dtype=float) / 255.0
    sky, ground, sun = map(hex_rgb, ("d0dff3", "51483e", "ffe9c8"))
    blend = y ** 1.2
    diffuse = sky + (ground - sky) * blend[..., None]
    hotspot = .85 * np.exp(-40 * ((x - .72) ** 2 + (y - .28) ** 2))
    stored = np.floor((diffuse + (sun - diffuse) * hotspot[..., None]) * 255)
    linear = np.repeat(srgb_to_linear(stored[::-1] / 255), 2, axis=1)
    m = linear.max(axis=2)
    mantissa, exponent = np.frexp(m)
    rgb = np.floor(linear * (mantissa * 256 / m)[..., None]).astype(np.uint8)
    rgbe = np.concatenate((rgb, (exponent + 128).astype(np.uint8)[..., None]), axis=-1)
    with path.open("wb") as hdr:
        hdr.write(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 256 +X 512\n")
        for scanline in rgbe:
            hdr.write(bytes([2, 2, 2, 0]))
            for channel in scanline.T:
                for begin in range(0, 512, 128):
                    hdr.write(bytes([128]) + channel[begin:begin + 128].tobytes())


def poses(traversal):
    out = [deepcopy(traversal[0]) for _ in range(WARMUP)]
    for i in range(MEASURED):
        position = i / (MEASURED - 1) * (len(traversal) - 1)
        index = min(int(position), len(traversal) - 2)
        t = position - index
        out.append({key: [a + (b - a) * t
                          for a, b in zip(traversal[index][key], traversal[index + 1][key], strict=True)]
                    for key in ("eye", "aim")})
    return out


def prepare(browser_root, project):
    source = browser_root / "scenes/sponza"
    input_dir = project / "Input"
    input_dir.mkdir()
    manifest = json.loads((source / "khronos-sponza-assets.json").read_text())
    for filename, entry in manifest["files"].items():
        name = Path(filename)
        assert name.name == filename
        data = (source / name).read_bytes()
        assert len(data) == entry["bytes"] and hashlib.sha256(data).hexdigest() == entry["sha256"], name
        (input_dir / name).write_bytes(data)
    shutil.copyfile(source / "khronos-sponza-assets.json", input_dir / "khronos-sponza-assets.json")
    scene = json.loads((browser_root / "scenes/sponza.json").read_text())
    assert scene["mood"] == "courtyard" and scene["model"]["scale"] == 1
    assert scene["model"]["translation"] == [0, 0, 0]
    gltf = json.loads((source / "Sponza.gltf").read_text())
    root, = gltf["nodes"]
    mesh, = gltf["meshes"]
    assert set(root) == {"mesh", "scale"} and root["mesh"] == 0
    assert gltf["scenes"] == [{"nodes": [0]}]
    prim = mesh["primitives"]
    assert len(prim) == 103
    parts = []
    minimum, maximum = [], []
    for i, primitive in enumerate(prim):
        triangles = gltf["accessors"][primitive["indices"]]["count"] // 3
        pos = gltf["accessors"][primitive["attributes"]["POSITION"]]
        minimum.append(pos["min"])
        maximum.append(pos["max"])
        parts.append({"name": f"SponzaPart{i:03}", "triangles": triangles,
                      "material": primitive["material"]})

    # The browser loader creates one drawable per primitive. Preserve that
    # granularity in Unreal and share the original accessors and texture bytes.
    gltf["nodes"] = [{"mesh": i, "scale": root["scale"], "name": row["name"]} for i, row in enumerate(parts)]
    gltf["meshes"] = [{"name": row["name"], "primitives": [primitive]} for row, primitive in zip(parts, prim, strict=True)]
    gltf["scenes"] = [{"nodes": list(range(len(parts)))}]
    (input_dir / "SponzaPrimitives.gltf").write_text(json.dumps(gltf, separators=(",", ":")) + "\n")
    studio_cubemap(input_dir / "Courtyard.hdr")

    report = {
        "source_scene_sha256": hashlib.sha256((browser_root / "scenes/sponza.json").read_bytes()).hexdigest(),
        "source_manifest_sha256": hashlib.sha256((source / "khronos-sponza-assets.json").read_bytes()).hexdigest(),
        "primitive_count": len(parts),
        "source_triangles": sum(p["triangles"] for p in parts),
        "materials": len(gltf["materials"]),
        "masked_materials": sum(m.get("alphaMode") == "MASK" for m in gltf["materials"]),
        "tangent_primitives": sum("TANGENT" in p["attributes"] for p in prim),
        "source_images": len(gltf["images"]),
        "scene_bounds_aether_metres": [
            (np.min(minimum, axis=0) * root["scale"]).tolist(),
            (np.max(maximum, axis=0) * root["scale"]).tolist(),
        ],
        "times": {"fps": 60, "warmup_frames": WARMUP, "sample_frames": MEASURED},
        "extent": SIZE, "vertical_fov": FOV,
        "traversal": scene["traversal"], "poses": poses(scene["traversal"]),
        "lights": {
            "direct_sun_direction": [18, 28, 10], "sun_srgb": "ffe9c8", "sun_intensity": 3.1,
            "direct_fill_direction": [-12, 18, -8], "fill_srgb": "9ec9ff", "fill_intensity": .35,
            "environment": "quantized Aether courtyard texture, linear RGBE, UE basis correction +270 degrees",
            "exposure_multiplier": 1.05,
        },
        "parts": parts,
    }
    (input_dir / "contract.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({k: v for k, v in report.items() if k not in ("poses", "parts", "traversal")}))


prepare(*map(Path, sys.argv[1:]))
