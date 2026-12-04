#!/usr/bin/env python3
"""Derive Aether-compliant PBR Normal + ORM maps and .aether.meta sidecar from an albedo image.

Produces:
  - <stem>_albedo.png  (RGBA8 copy / normalized)
  - <stem>_normal.png  (RGB8 tangent-space normal map via wrap-around Sobel height gradient)
  - <stem>_orm.png     (RGB8 packed ORM: R=Ambient Occlusion, G=Roughness, B=Metallic)
  - <stem>_albedo.png.aether.meta (128-bit UUID sidecar compatible with Aether AssetRegistry)
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import uuid
from datetime import datetime, timezone
from pathlib import Path

import numpy as np
from PIL import Image


def _deterministic_uuid(path_key: str) -> str:
    digest = bytearray(hashlib.sha256(f"aether.asset_id.v1:{path_key}".encode("utf-8")).digest()[:16])
    digest[6] = (digest[6] & 0x0F) | 0x40
    digest[8] = (digest[8] & 0x3F) | 0x80
    return str(uuid.UUID(bytes=bytes(digest)))


def extract_pbr_maps(
    input_path: Path,
    out_dir: Path,
    *,
    normal_strength: float = 2.4,
    base_roughness: float = 0.55,
    base_metallic: float = 0.05,
    seamless: bool = True,
) -> dict:
    if not input_path.is_file():
        raise FileNotFoundError(f"input image not found: {input_path}")
    out_dir.mkdir(parents=True, exist_ok=True)

    img = Image.open(input_path).convert("RGBA")
    rgba = np.asarray(img, dtype=np.float32) / 255.0
    rgb = rgba[:, :, :3]

    # Perceptual luminance height proxy (Rec.709)
    lum = 0.2126 * rgb[:, :, 0] + 0.7152 * rgb[:, :, 1] + 0.0722 * rgb[:, :, 2]

    # Wrap-around (seamless) or edge-clamped 3x3 Sobel gradients
    pad_mode = "wrap" if seamless else "edge"
    p = np.pad(lum, ((1, 1), (1, 1)), mode=pad_mode)
    gx = (
        -1.0 * p[0:-2, 0:-2] + 1.0 * p[0:-2, 2:]
        - 2.0 * p[1:-1, 0:-2] + 2.0 * p[1:-1, 2:]
        - 1.0 * p[2:, 0:-2] + 1.0 * p[2:, 2:]
    )
    gy = (
        -1.0 * p[0:-2, 0:-2] - 2.0 * p[0:-2, 1:-1] - 1.0 * p[0:-2, 2:]
        + 1.0 * p[2:, 0:-2] + 2.0 * p[2:, 1:-1] + 1.0 * p[2:, 2:]
    )

    nx = -gx * normal_strength
    ny = -gy * normal_strength
    nz = np.ones_like(lum)
    inv_len = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-8)
    nx = (nx * inv_len) * 0.5 + 0.5
    ny = (ny * inv_len) * 0.5 + 0.5
    nz = (nz * inv_len) * 0.5 + 0.5
    normal_rgb = np.clip(np.stack([nx, ny, nz], axis=-1) * 255.0, 0, 255).astype(np.uint8)

    # Local contrast for AO & roughness modulation
    blur = (
        p[0:-2, 0:-2] + p[0:-2, 1:-1] + p[0:-2, 2:]
        + p[1:-1, 0:-2] + p[1:-1, 1:-1] + p[1:-1, 2:]
        + p[2:, 0:-2] + p[2:, 1:-1] + p[2:, 2:]
    ) / 9.0
    cavity = np.clip(blur - lum, 0.0, 1.0)
    ao = np.clip(1.0 - cavity * 2.2, 0.25, 1.0)
    rough = np.clip(base_roughness + (0.5 - lum) * 0.22 + cavity * 0.25, 0.08, 0.98)
    metal = np.full_like(lum, float(np.clip(base_metallic, 0.0, 1.0)))
    orm_rgb = np.clip(np.stack([ao, rough, metal], axis=-1) * 255.0, 0, 255).astype(np.uint8)

    stem = input_path.stem
    for suffix in ("_albedo_src", "_albedo", "_diffuse", "_basecolor"):
        if stem.lower().endswith(suffix):
            stem = stem[: -len(suffix)] or stem
            break

    albedo_path = out_dir / f"{stem}_albedo.png"
    normal_path = out_dir / f"{stem}_normal.png"
    orm_path = out_dir / f"{stem}_orm.png"

    img.save(albedo_path, format="PNG")
    Image.fromarray(normal_rgb, mode="RGB").save(normal_path, format="PNG")
    Image.fromarray(orm_rgb, mode="RGB").save(orm_path, format="PNG")

    sha = hashlib.sha256(albedo_path.read_bytes()).hexdigest()
    meta_path = Path(f"{albedo_path}.aether.meta")
    meta = {
        "schema_version": 1,
        "asset_id": _deterministic_uuid(albedo_path.name),
        "kind": "texture",
        "source_hash": sha,
        "import_settings": {
            "srgb": True,
            "normal_map": normal_path.name,
            "orm_map": orm_path.name,
            "normal_strength": normal_strength,
            "base_roughness": base_roughness,
            "base_metallic": base_metallic,
            "seamless": seamless,
        },
    }
    meta_path.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")

    return {
        "ok": True,
        "width": int(img.width),
        "height": int(img.height),
        "albedo": str(albedo_path),
        "normal": str(normal_path),
        "orm": str(orm_path),
        "meta": str(meta_path),
        "uuid": meta["asset_id"],
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate Aether PBR Normal + ORM maps from an albedo image")
    parser.add_argument("input_image", type=Path)
    parser.add_argument("out_dir", type=Path)
    parser.add_argument("--normal-strength", type=float, default=2.4)
    parser.add_argument("--roughness", type=float, default=0.55)
    parser.add_argument("--metallic", type=float, default=0.05)
    parser.add_argument("--no-seamless", action="store_true")
    args = parser.parse_args()

    res = extract_pbr_maps(
        args.input_image,
        args.out_dir,
        normal_strength=args.normal_strength,
        base_roughness=args.roughness,
        base_metallic=args.metallic,
        seamless=not args.no_seamless,
    )
    print(json.dumps(res, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
