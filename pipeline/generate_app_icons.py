#!/usr/bin/env python3
"""Generate crisp multi-resolution Windows ICO and MSIX PNG icons for Aether Studio."""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw


def _render_aether_emblem(size: int) -> Image.Image:
    # Supersample 4x for crisp anti-aliased edges
    ss = max(size * 4, 256)
    img = Image.new("RGBA", (ss, ss), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    # Rounded dark obsidian tile with subtle cyan-blue rim
    pad = int(ss * 0.06)
    radius = int(ss * 0.22)
    draw.rounded_rectangle(
        [pad, pad, ss - pad, ss - pad],
        radius=radius,
        fill=(18, 22, 32, 255),
        outline=(56, 189, 248, 255),
        width=max(2, ss // 48),
    )

    # Inner diamond glow ring
    cx, cy = ss * 0.5, ss * 0.52
    r_outer = ss * 0.34
    pts_outer = [
        (cx, cy - r_outer),
        (cx + r_outer * 0.88, cy + r_outer * 0.72),
        (cx - r_outer * 0.88, cy + r_outer * 0.72),
    ]
    draw.polygon(pts_outer, fill=(14, 116, 144, 255))

    # Crisp geometric 'A' prism
    r_mid = ss * 0.28
    pts_a = [
        (cx, cy - r_mid * 1.05),
        (cx + r_mid * 0.80, cy + r_mid * 0.68),
        (cx + r_mid * 0.42, cy + r_mid * 0.68),
        (cx, cy - r_mid * 0.22),
        (cx - r_mid * 0.42, cy + r_mid * 0.68),
        (cx - r_mid * 0.80, cy + r_mid * 0.68),
    ]
    draw.polygon(pts_a, fill=(224, 242, 254, 255))

    # Crossbar accent in electric cyan
    bar_y1 = cy + r_mid * 0.16
    bar_y2 = cy + r_mid * 0.36
    bar_dx = r_mid * 0.40
    draw.polygon(
        [
            (cx - bar_dx, bar_y1),
            (cx + bar_dx, bar_y1),
            (cx + bar_dx * 1.15, bar_y2),
            (cx - bar_dx * 1.15, bar_y2),
        ],
        fill=(56, 189, 248, 255),
    )

    # Apex sparkle dot
    dot_r = max(2.0, ss * 0.032)
    apex_y = cy - r_outer * 1.05
    draw.ellipse(
        [cx - dot_r, apex_y - dot_r, cx + dot_r, apex_y + dot_r],
        fill=(125, 211, 252, 255),
    )

    return img.resize((size, size), Image.Resampling.LANCZOS)


def _render_wide_tile(width: int, height: int) -> Image.Image:
    img = Image.new("RGBA", (width, height), (18, 22, 32, 255))
    emblem = _render_aether_emblem(int(height * 0.78))
    ox = (width - emblem.width) // 2
    oy = (height - emblem.height) // 2
    img.alpha_composite(emblem, (ox, oy))
    return img


def generate_icons(out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    ico_path = out_dir / "AetherStudio.ico"
    base_256 = _render_aether_emblem(256)
    base_256.save(
        ico_path,
        format="ICO",
        sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )

    png_specs = {
        "StoreLogo.png": (50, 50),
        "Square44.png": (44, 44),
        "Square150.png": (150, 150),
        "Wide310x150.png": (310, 150),
    }
    written = [str(ico_path)]
    for name, (w, h) in png_specs.items():
        p = out_dir / name
        im = _render_aether_emblem(w) if w == h else _render_wide_tile(w, h)
        im.save(p, format="PNG")
        written.append(str(p))

    return {"ok": True, "out_dir": str(out_dir), "files": written}


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate Aether Studio Windows icons")
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path(__file__).resolve().parent / "assets",
    )
    args = parser.parse_args()
    print(json.dumps(generate_icons(args.out_dir), indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
