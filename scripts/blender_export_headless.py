#!/usr/bin/env python3
"""Headless Blender 5.2 -> glTF/GLB pipeline for Aether Engine.

Supports:
  --mode blend|fbx|usd|map   Input pipeline mode (default: blend)
  --in <path>                Input .blend/.fbx/.usd/.usda/.usdc/.map path
  --scene <name>             Blender scene name to export (default: Scene)
  --out <path>               Output .glb or .gltf path (required)
  --strict-root              Fail if any armature lacks a 'root' deform bone
  --pack-orm                 Force ORM (AO/Roughness/Metallic) texture packing

Usage:
  blender -b --factory-startup -noaudio --python scripts/blender_export_headless.py -- \\
    --mode fbx --in hero.fbx --out hero.glb
"""
from __future__ import annotations

import argparse
import os
import re
import sys
from typing import Any


def parse_args(argv: list[str]) -> tuple[argparse.Namespace, bool]:
    """Parse CLI arguments occurring after `--` (if present)."""
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = argv[1:]
    scene_explicit = any(a == "--scene" or a.startswith("--scene=") for a in argv)
    p = argparse.ArgumentParser(description="Aether Blender 5.2 headless glTF/GLB export")
    p.add_argument(
        "--mode",
        choices=["blend", "fbx", "usd", "map"],
        default="blend",
        help="Input asset pipeline mode (default: blend)",
    )
    p.add_argument("--in", dest="input_path", default=None, help="Input file path for fbx/usd/map/blend")
    p.add_argument("--scene", default="Scene", help="Scene name to export (default: Scene)")
    p.add_argument("--out", required=True, help="Output .glb or .gltf path")
    p.add_argument(
        "--strict-root",
        action="store_true",
        help="Fail with exit code 2 if any armature lacks a deform bone named 'root'",
    )
    p.add_argument(
        "--pack-orm",
        action="store_true",
        help="Pack separate AO/Roughness/Metallic textures into an ORM linear image",
    )
    return p.parse_args(argv), scene_explicit


def _ensure_object_mode(bpy_mod: Any) -> None:
    active = getattr(bpy_mod.context, "active_object", None)
    if active is not None and getattr(active, "mode", "OBJECT") != "OBJECT":
        bpy_mod.ops.object.mode_set(mode="OBJECT")


def _apply_transforms(bpy_mod: Any, objects: list[Any]) -> None:
    if not objects:
        return
    _ensure_object_mode(bpy_mod)
    view_layer_objs = set(bpy_mod.context.view_layer.objects.keys())
    eligible = [o for o in objects if o.name in view_layer_objs]
    for obj in eligible:
        if obj.type == "MESH" and obj.data is not None and obj.data.users > 1:
            obj.data = obj.data.copy()

    # Apply per-object safely: skip shape-key meshes, armatures, and skinned meshes
    # parented to an armature (Mixamo FBX armatures carry 0.01 cm scale + bone f-curves
    # which glTF export converts to Y-up meters cleanly without corrupting animation tracks).
    for obj in eligible:
        if obj.type == "ARMATURE":
            continue
        if obj.parent is not None and obj.parent.type == "ARMATURE":
            continue
        if any(getattr(m, "type", None) == "ARMATURE" for m in getattr(obj, "modifiers", [])):
            continue
        if obj.type == "MESH" and obj.data is not None and getattr(obj.data, "shape_keys", None) is not None:
            continue
        bpy_mod.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy_mod.context.view_layer.objects.active = obj
        try:
            bpy_mod.ops.object.transform_apply(location=False, rotation=True, scale=True)
        except RuntimeError as exc:
            print(f"WARNING: transform_apply skipped on '{obj.name}': {exc}", file=sys.stderr)


def _normalize_rig_and_weights(bpy_mod: Any, objects: list[Any], strict_root: bool) -> bool:
    for obj in objects:
        if obj.type == "MESH" and obj.vertex_groups and obj.data is not None:
            if any(len(v.groups) > 0 for v in obj.data.vertices):
                _ensure_object_mode(bpy_mod)
                bpy_mod.ops.object.select_all(action="DESELECT")
                obj.select_set(True)
                bpy_mod.context.view_layer.objects.active = obj
                bpy_mod.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
                bpy_mod.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)

    for obj in objects:
        if obj.type != "ARMATURE" or obj.data is None:
            continue
        has_root = any(b.name.lower() == "root" and b.use_deform for b in obj.data.bones)
        if not has_root:
            msg = f"Armature '{obj.name}' lacks a 'root' deform bone"
            if strict_root:
                print(f"ERROR: {msg}", file=sys.stderr)
                return False
            print(f"WARNING: {msg}", file=sys.stderr)
    return True


def _stash_nla_actions(scene: Any) -> int:
    stashed = 0
    for obj in scene.objects:
        ad = getattr(obj, "animation_data", None)
        if ad is None or ad.action is None:
            continue
        existing = {
            strip.action
            for track in ad.nla_tracks
            for strip in track.strips
            if strip.action is not None
        }
        if ad.action not in existing:
            act = ad.action
            track = ad.nla_tracks.new()
            track.name = act.name
            start_frame = int(act.frame_range[0]) if act.frame_range else 1
            track.strips.new(act.name, start_frame, act)
            ad.action = None
            stashed += 1
    return stashed


def _read_image_luma(img: Any, target_w: int, target_h: int) -> list[float] | None:
    try:
        w, h = int(img.size[0]), int(img.size[1])
        if w <= 0 or h <= 0:
            return None
        pixels = list(img.pixels[:])
    except Exception:
        return None
    if len(pixels) < w * h * 4:
        return None

    out = [0.0] * (target_w * target_h)
    for ty in range(target_h):
        sy = min(h - 1, (ty * h) // target_h)
        for tx in range(target_w):
            sx = min(w - 1, (tx * w) // target_w)
            idx = (sy * w + sx) * 4
            r, g, b = pixels[idx], pixels[idx + 1], pixels[idx + 2]
            if abs(r - g) < 1e-4 and abs(g - b) < 1e-4:
                out[ty * target_w + tx] = float(r)
            else:
                out[ty * target_w + tx] = float(0.2126 * r + 0.7152 * g + 0.0722 * b)
    return out


def _linked_tex_image(socket: Any) -> Any | None:
    if socket is None or not socket.is_linked:
        return None
    node = socket.links[0].from_node
    if node.type == "TEX_IMAGE" and getattr(node, "image", None) is not None:
        return node
    return None


def _ensure_gltf_output_node(bpy_mod: Any, node_tree: Any) -> Any | None:
    for node in node_tree.nodes:
        if node.type == "GROUP" and node.node_tree is not None and node.node_tree.name == "glTF Material Output":
            return node
    ng = bpy_mod.data.node_groups.get("glTF Material Output")
    if ng is None:
        ng = bpy_mod.data.node_groups.new("glTF Material Output", "ShaderNodeTree")
        ng.interface.new_socket(name="Occlusion", in_out="INPUT", socket_type="NodeSocketFloat")
    grp = node_tree.nodes.new("ShaderNodeGroup")
    grp.node_tree = ng
    return grp


def pack_orm_materials(bpy_mod: Any, force: bool = False) -> int:
    """Pack separate AO / Roughness / Metallic images into linear R=AO, G=Roughness, B=Metallic."""
    packed_count = 0
    ao_pattern = re.compile(r"(^|[_\-.])(ao|occlusion|ambient)([_\-.]|$)", re.IGNORECASE)

    for mat in bpy_mod.data.materials:
        nt = getattr(mat, "node_tree", None)
        if nt is None:
            continue
        bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is None:
            continue

        rough_node = _linked_tex_image(bsdf.inputs.get("Roughness"))
        metal_node = _linked_tex_image(bsdf.inputs.get("Metallic"))
        ao_node = None
        for node in nt.nodes:
            if node.type == "GROUP" and node.node_tree is not None and node.node_tree.name == "glTF Material Output":
                ao_node = _linked_tex_image(node.inputs.get("Occlusion"))
                if ao_node is not None:
                    break
        if ao_node is None:
            for node in nt.nodes:
                if node.type == "TEX_IMAGE" and getattr(node, "image", None) is not None:
                    if node in (rough_node, metal_node):
                        continue
                    if ao_pattern.search(node.name) or ao_pattern.search(node.image.name):
                        ao_node = node
                        break

        candidates = [n.image for n in (ao_node, rough_node, metal_node) if n is not None and n.image is not None]
        distinct_imgs = list(dict.fromkeys(candidates))
        if not distinct_imgs:
            continue
        if len(distinct_imgs) < 2 and not force:
            continue
        if len(distinct_imgs) == 1 and distinct_imgs[0].name.endswith("_ORM"):
            continue

        valid_dims = [(int(img.size[0]), int(img.size[1])) for img in distinct_imgs if int(img.size[0]) > 0 and int(img.size[1]) > 0]
        if not valid_dims:
            continue
        w = max(d[0] for d in valid_dims)
        h = max(d[1] for d in valid_dims)

        ao_chan = _read_image_luma(ao_node.image, w, h) if ao_node is not None else None
        rough_chan = _read_image_luma(rough_node.image, w, h) if rough_node is not None else None
        metal_chan = _read_image_luma(metal_node.image, w, h) if metal_node is not None else None

        if ao_chan is None and rough_chan is None and metal_chan is None:
            continue

        default_rough = float(bsdf.inputs["Roughness"].default_value) if "Roughness" in bsdf.inputs else 1.0
        default_metal = float(bsdf.inputs["Metallic"].default_value) if "Metallic" in bsdf.inputs else 0.0

        total = w * h
        orm_pixels = [0.0] * (total * 4)
        for i in range(total):
            base = i * 4
            orm_pixels[base] = ao_chan[i] if ao_chan is not None else 1.0
            orm_pixels[base + 1] = rough_chan[i] if rough_chan is not None else default_rough
            orm_pixels[base + 2] = metal_chan[i] if metal_chan is not None else default_metal
            orm_pixels[base + 3] = 1.0

        orm_img = bpy_mod.data.images.new(name=f"{mat.name}_ORM", width=w, height=h, alpha=False, float_buffer=False)
        orm_img.colorspace_settings.name = "Non-Color"
        orm_img.pixels.foreach_set(orm_pixels)
        orm_img.pack()

        for old_node, sock_name in ((rough_node, "Roughness"), (metal_node, "Metallic")):
            if old_node is not None and sock_name in bsdf.inputs:
                for link in list(bsdf.inputs[sock_name].links):
                    nt.links.remove(link)

        tex_node = nt.nodes.new("ShaderNodeTexImage")
        tex_node.name = f"{mat.name}_ORM_Tex"
        tex_node.image = orm_img

        sep_node = nt.nodes.new("ShaderNodeSeparateColor")
        sep_node.mode = "RGB"
        nt.links.new(tex_node.outputs["Color"], sep_node.inputs["Color"])
        if "Roughness" in bsdf.inputs:
            nt.links.new(sep_node.outputs["Green"], bsdf.inputs["Roughness"])
        if "Metallic" in bsdf.inputs:
            nt.links.new(sep_node.outputs["Blue"], bsdf.inputs["Metallic"])

        if ao_chan is not None:
            gltf_out = _ensure_gltf_output_node(bpy_mod, nt)
            if gltf_out is not None and "Occlusion" in gltf_out.inputs:
                for link in list(gltf_out.inputs["Occlusion"].links):
                    nt.links.remove(link)
                nt.links.new(sep_node.outputs["Red"], gltf_out.inputs["Occlusion"])

        packed_count += 1
    return packed_count


def _import_input(bpy_mod: Any, mode: str, input_path: str | None) -> str | None:
    if mode == "blend":
        if input_path:
            if not os.path.isfile(input_path):
                return f"Input .blend file not found: {input_path}"
            try:
                bpy_mod.ops.wm.open_mainfile(filepath=input_path)
            except Exception as exc:
                return f"Failed to open .blend '{input_path}': {exc}"
        return None

    if not input_path or not os.path.isfile(input_path):
        return f"Input file for --mode {mode} not found: {input_path}"

    if mode == "fbx":
        bpy_mod.ops.wm.read_factory_settings(use_empty=True)
        try:
            res = bpy_mod.ops.import_scene.fbx(filepath=input_path)
        except Exception as exc:
            return f"FBX import failed for '{input_path}': {exc}"
        if "FINISHED" not in res:
            return f"FBX import returned {res} for '{input_path}'"
        if not any(o.type in {"MESH", "ARMATURE"} for o in bpy_mod.data.objects):
            return f"FBX import produced no mesh or armature objects: '{input_path}'"
        return None

    if mode == "usd":
        bpy_mod.ops.wm.read_factory_settings(use_empty=True)
        try:
            res = bpy_mod.ops.wm.usd_import(filepath=input_path)
        except Exception as exc:
            return f"USD import failed for '{input_path}': {exc}"
        if "FINISHED" not in res:
            return f"USD import returned {res} for '{input_path}'"
        if not any(o.type in {"MESH", "ARMATURE"} for o in bpy_mod.data.objects):
            return f"USD import produced no mesh or armature objects: '{input_path}'"
        return None

    if mode == "map":
        bpy_mod.ops.wm.read_factory_settings(use_empty=True)
        for container_name, op_name in (
            ("import_scene", "map"),
            ("import_scene", "trenchbroom_map"),
            ("wm", "map_import"),
        ):
            container = getattr(bpy_mod.ops, container_name, None)
            op = getattr(container, op_name, None) if container is not None else None
            if op is not None:
                try:
                    res = op(filepath=input_path)
                    if "FINISHED" in res and any(o.type in {"MESH", "ARMATURE"} for o in bpy_mod.data.objects):
                        return None
                    return f"MAP import returned {res} with no mesh objects"
                except Exception as exc:
                    return f"MAP import failed for '{input_path}': {exc}"
        return "--mode map requires a TrenchBroom/.map Blender plugin or pre-converted scene (unsupported in stock Blender 5.2)"

    return f"Unsupported mode: {mode}"


def main() -> int:
    args, scene_explicit = parse_args(sys.argv)
    try:
        import bpy  # type: ignore
    except ImportError:
        print("bpy unavailable — use Aether fixture path (stub://blender_connect/cube.gltf)", file=sys.stderr)
        return 2

    err = _import_input(bpy, args.mode, args.input_path)
    if err is not None:
        print(f"ERROR: {err}", file=sys.stderr)
        return 2

    if args.scene not in bpy.data.scenes:
        if args.mode == "blend" or scene_explicit or not bpy.data.scenes:
            print(
                f"ERROR: scene '{args.scene}' not found (available: {list(bpy.data.scenes.keys())})",
                file=sys.stderr,
            )
            return 2
        target_scene = bpy.data.scenes[0]
    else:
        target_scene = bpy.data.scenes[args.scene]

    if getattr(bpy.context, "window", None) is not None:
        bpy.context.window.scene = target_scene

    scene_objs = [o for o in target_scene.objects if o.type in {"MESH", "ARMATURE"}]
    _apply_transforms(bpy, scene_objs)
    if not _normalize_rig_and_weights(bpy, scene_objs, args.strict_root):
        return 2
    _stash_nla_actions(target_scene)
    pack_orm_materials(bpy, force=args.pack_orm)

    out_abs = os.path.abspath(args.out)
    out_dir = os.path.dirname(out_abs)
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)

    # Note: Blender 5.2 glTF exporter exposes deform-only filtering via `export_def_bones=True`
    # (equivalent to `use_deform_only=True` in Aether Engine's pipeline contract).
    use_deform_only = True
    export_format = "GLTF_SEPARATE" if args.out.lower().endswith(".gltf") else "GLB"
    res = bpy.ops.export_scene.gltf(
        filepath=args.out,
        export_format=export_format,
        use_selection=False,
        export_yup=True,
        export_apply=True,
        export_def_bones=use_deform_only,
        export_skins=True,
        export_influence_nb=4,
        export_all_influences=False,
        export_morph=True,
        export_animations=True,
        export_nla_strips=True,
        export_optimize_animation_size=True,
    )
    if "FINISHED" not in res or not os.path.isfile(args.out) or os.path.getsize(args.out) == 0:
        print(f"ERROR: glTF export failed to write '{args.out}' ({res})", file=sys.stderr)
        return 2

    print(f"aether_blender_connect exported {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
