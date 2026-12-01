#!/usr/bin/env python3
"""Headless Blender → glTF for Aether BlenderConnect.

Usage (when Blender is installed):
  blender -b hero.blend --python scripts/blender_export_headless.py -- \\
    --scene Scene --out /tmp/hero.gltf

Without Blender: Rust/TS paths use the embedded stub→fixture glTF and still
seal + feed GltfLatch. Do not claim full Blender feature parity.
"""
from __future__ import annotations

import argparse
import sys


def parse_args(argv: list[str]) -> argparse.Namespace:
    # Blender forwards args after `--`
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    p = argparse.ArgumentParser(description="Aether BlenderConnect headless glTF export")
    p.add_argument("--scene", default="Scene")
    p.add_argument("--out", required=True, help="Output .gltf path")
    return p.parse_args(argv)


def main() -> int:
    args = parse_args(sys.argv)
    try:
        import bpy  # type: ignore
    except ImportError:
        print("bpy unavailable — use Aether fixture path (stub://blender_connect/cube.gltf)", file=sys.stderr)
        return 2

    if args.scene and args.scene in bpy.data.scenes:
        bpy.context.window.scene = bpy.data.scenes[args.scene]

    bpy.ops.export_scene.gltf(
        filepath=args.out,
        export_format="GLTF_SEPARATE" if args.out.endswith(".gltf") else "GLB",
        use_selection=False,
    )
    print(f"aether_blender_connect exported {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
