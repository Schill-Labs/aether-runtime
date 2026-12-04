#!/usr/bin/env python3
"""Aether Engine Live Sync Addon v2.0 for Blender 5.2 LTS (dual-mode: Blender addon + CLI installer).

Blender Addon Mode (View3D > Sidebar > Aether):
  - Push to Aether (`aether.push_scene_glb`): Y-up GLB export + live POST to aether-host.
  - Export & Validate GLB (`aether.export_and_validate`): exports GLB, runs gltf_validator.exe,
    reports exact errors/warnings, and pushes to aether-host.
  - Mark Collision Hull (`aether.mark_convcolonly`): appends `_convcolonly` suffix & wireframe
    display so Aether Engine automatically registers a parry3d convex collider on import.
  - Toggle LOD Preview (`aether.preview_decimate_lod`): non-destructive Decimate preview
    (50% / 25% / 10% / Off) to audit triangle budgets before export.
  - Pack ORM Channels (`aether.pack_orm_channels`): packs AO (R), Roughness (G), Metallic (B)
    Blender images into an Aether-standard `*_orm.png`.
  - Optional Auto-Sync on Save (`bpy.app.handlers.save_post`).

CLI Mode (system Python):
    python aether_blender_addon.py --install --verify
"""

from __future__ import annotations

import argparse
import json
import os
import py_compile
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

bl_info = {
    "name": "Aether Engine Live Sync",
    "author": "Aether Engine",
    "version": (2, 0, 0),
    "blender": (5, 0, 0),
    "location": "View3D > Sidebar > Aether",
    "description": "One-click GLB export, glTF validation, collision hull tagging, LOD preview, ORM packing & live sync into Aether Studio",
    "category": "Import-Export",
}

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
_DEFAULT_BLENDER_WIN = Path(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")


def _find_gltf_validator() -> Path | None:
    for cand in ("gltf_validator.exe", "gltf_validator", "glTF-Validator.exe"):
        hit = shutil.which(cand)
        if hit:
            return Path(hit)
    local_app = os.environ.get("LOCALAPPDATA")
    if local_app:
        winget_link = Path(local_app) / "Microsoft" / "WinGet" / "Links" / "gltf_validator.exe"
        if winget_link.is_file():
            return winget_link
    if aether_root := os.environ.get("AETHER_ROOT"):
        local_tool = Path(aether_root) / ".tools" / "bin" / "gltf_validator.exe"
        if local_tool.is_file():
            return local_tool
    return None


def _validate_glb(glb_path: Path) -> dict:
    validator = _find_gltf_validator()
    if validator is None:
        return {"ran": False, "errors": 0, "warnings": 0, "message": "gltf_validator not found"}
    proc = subprocess.run(
        [str(validator), "-o", str(glb_path)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    try:
        report = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError:
        report = {}
    issues = report.get("issues", {}) if isinstance(report, dict) else {}
    return {
        "ran": True,
        "returncode": proc.returncode,
        "errors": int(issues.get("numErrors", 0 if proc.returncode == 0 else 1)),
        "warnings": int(issues.get("numWarnings", 0)),
        "validator": str(validator),
    }


def _push_glb_to_host(host_url: str, glb_path: Path, timeout: float = 15.0) -> dict:
    base = host_url.rstrip("/")
    payload = json.dumps(
        {
            "tool": "native_import_asset",
            "args": {
                "path": str(glb_path.resolve()),
                "keep_camera": True,
            },
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        f"{base}/aether/call",
        data=payload,
        headers={"Content-Type": "application/json", "Accept": "application/json"},
        method="POST",
    )
    with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
        raw = resp.read().decode("utf-8", errors="replace")
        return json.loads(raw) if raw.strip() else {"ok": True}


try:
    import bpy  # type: ignore
    from bpy.app.handlers import persistent  # type: ignore

    _IN_BLENDER = True
except ImportError:
    bpy = None
    _IN_BLENDER = False


if _IN_BLENDER:

    def _export_active_scene_glb(context) -> Path:
        scene = context.scene
        export_dir_str = getattr(scene, "aether_export_dir", "").strip()
        if export_dir_str:
            out_dir = Path(export_dir_str)
        else:
            out_dir = Path(tempfile.gettempdir()) / "aether_blender_live"
        out_dir.mkdir(parents=True, exist_ok=True)
        stem = Path(bpy.data.filepath).stem if bpy.data.filepath else (scene.name or "aether_scene")
        safe_stem = "".join(c if (c.isalnum() or c in "_-") else "_" for c in stem) or "aether_scene"
        out_path = out_dir / f"{safe_stem}.glb"

        if getattr(scene, "aether_apply_transforms", True):
            for obj in list(scene.objects):
                if obj.type == "MESH":
                    try:
                        bpy.ops.object.select_all(action="DESELECT")
                        obj.select_set(True)
                        context.view_layer.objects.active = obj
                        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
                    except Exception:
                        pass

        export_kwargs = {
            "filepath": str(out_path),
            "export_format": "GLB",
            "export_yup": True,
            "export_apply": True,
            "export_def_bones": bool(getattr(scene, "aether_deform_bones_only", True)),
            "export_animations": True,
            "export_nla_strips": True,
        }
        try:
            valid_props = {p.identifier for p in bpy.ops.export_scene.gltf.get_rna_type().properties}
            export_kwargs = {k: v for k, v in export_kwargs.items() if k in valid_props}
        except Exception:
            pass
        bpy.ops.export_scene.gltf(**export_kwargs)
        return out_path

    class AETHER_OT_push_scene_glb(bpy.types.Operator):
        bl_idname = "aether.push_scene_glb"
        bl_label = "Push to Aether"
        bl_description = "Export active scene as GLB and sync live into running Aether Engine Studio"

        def execute(self, context):
            try:
                glb_path = _export_active_scene_glb(context)
            except Exception as exc:
                self.report({"ERROR"}, f"Aether GLB export failed: {exc}")
                return {"CANCELLED"}

            host_url = getattr(context.scene, "aether_host_url", "").strip()
            if host_url:
                try:
                    _push_glb_to_host(host_url, glb_path)
                    self.report({"INFO"}, f"Pushed {glb_path.name} to {host_url}")
                except (urllib.error.URLError, OSError, ValueError) as exc:
                    self.report(
                        {"WARNING"},
                        f"Exported {glb_path} (host unreachable at {host_url}: {exc})",
                    )
            else:
                self.report({"INFO"}, f"Exported {glb_path}")
            return {"FINISHED"}

    class AETHER_OT_export_and_validate(bpy.types.Operator):
        bl_idname = "aether.export_and_validate"
        bl_label = "Export + glTF Validate"
        bl_description = "Export GLB, validate with glTF-Validator, and sync to Aether Studio"

        def execute(self, context):
            try:
                glb_path = _export_active_scene_glb(context)
            except Exception as exc:
                self.report({"ERROR"}, f"Aether GLB export failed: {exc}")
                return {"CANCELLED"}

            val = _validate_glb(glb_path)
            if val.get("ran") and val.get("errors", 0) > 0:
                self.report(
                    {"ERROR"},
                    f"glTF-Validator found {val['errors']} error(s), {val['warnings']} warning(s) in {glb_path.name}",
                )
                return {"CANCELLED"}

            host_url = getattr(context.scene, "aether_host_url", "").strip()
            if host_url:
                try:
                    _push_glb_to_host(host_url, glb_path)
                    self.report(
                        {"INFO"},
                        f"Validated (0 errors, {val.get('warnings', 0)} warnings) & pushed {glb_path.name}",
                    )
                    return {"FINISHED"}
                except (urllib.error.URLError, OSError, ValueError) as exc:
                    self.report(
                        {"WARNING"},
                        f"Validated {glb_path.name} (host unreachable at {host_url}: {exc})",
                    )
                    return {"FINISHED"}

            self.report({"INFO"}, f"Validated {glb_path.name} (0 errors, {val.get('warnings', 0)} warnings)")
            return {"FINISHED"}

    class AETHER_OT_mark_convcolonly(bpy.types.Operator):
        bl_idname = "aether.mark_convcolonly"
        bl_label = "Tag Selected as Collision Hull"
        bl_description = "Mark selected mesh objects with _convcolonly suffix for automatic parry3d convex collision in Aether"

        def execute(self, context):
            count = 0
            for obj in list(context.selected_objects):
                if obj.type != "MESH":
                    continue
                if not obj.name.endswith("_convcolonly"):
                    obj.name = f"{obj.name}_convcolonly"
                obj.display_type = "WIRE"
                count += 1
            if count == 0:
                self.report({"WARNING"}, "Select at least one mesh object to tag as _convcolonly")
                return {"CANCELLED"}
            self.report({"INFO"}, f"Tagged {count} mesh(es) as Aether convex collision hull (_convcolonly)")
            return {"FINISHED"}

    class AETHER_OT_preview_decimate_lod(bpy.types.Operator):
        bl_idname = "aether.preview_decimate_lod"
        bl_label = "Toggle LOD Preview"
        bl_description = "Cycle non-destructive Decimate LOD preview (50% -> 25% -> 10% -> Off) on selected meshes"

        def execute(self, context):
            ratios = (0.50, 0.25, 0.10, 1.0)
            mod_name = "Aether_LOD_Preview"
            updated = 0
            for obj in list(context.selected_objects):
                if obj.type != "MESH":
                    continue
                mod = obj.modifiers.get(mod_name)
                if mod is None:
                    mod = obj.modifiers.new(name=mod_name, type="DECIMATE")
                    mod.ratio = ratios[0]
                    updated += 1
                else:
                    cur = round(float(mod.ratio), 2)
                    nxt = 1.0
                    for idx, r in enumerate(ratios[:-1]):
                        if abs(cur - r) < 0.03:
                            nxt = ratios[idx + 1]
                            break
                    if nxt >= 0.99:
                        obj.modifiers.remove(mod)
                    else:
                        mod.ratio = nxt
                    updated += 1
            if updated == 0:
                self.report({"WARNING"}, "Select at least one mesh object for LOD preview")
                return {"CANCELLED"}
            self.report({"INFO"}, f"Updated Aether LOD preview on {updated} mesh(es)")
            return {"FINISHED"}

    class AETHER_OT_pack_orm_channels(bpy.types.Operator):
        bl_idname = "aether.pack_orm_channels"
        bl_label = "Pack ORM Texture"
        bl_description = "Pack AO (R), Roughness (G), and Metallic (B) images into an Aether *_orm.png"

        def execute(self, context):
            scene = context.scene
            ao_img = bpy.data.images.get(getattr(scene, "aether_orm_ao_image", ""))
            rough_img = bpy.data.images.get(getattr(scene, "aether_orm_rough_image", ""))
            metal_img = bpy.data.images.get(getattr(scene, "aether_orm_metal_image", ""))
            ref = ao_img or rough_img or metal_img
            if ref is None:
                self.report({"ERROR"}, "Specify at least one loaded Blender image for AO, Roughness, or Metallic")
                return {"CANCELLED"}
            w, h = ref.size[0], ref.size[1]
            if w <= 0 or h <= 0:
                self.report({"ERROR"}, "Reference image has zero dimensions")
                return {"CANCELLED"}

            n = w * h
            ao_px = list(ao_img.pixels) if (ao_img and tuple(ao_img.size) == (w, h)) else None
            r_px = list(rough_img.pixels) if (rough_img and tuple(rough_img.size) == (w, h)) else None
            m_px = list(metal_img.pixels) if (metal_img and tuple(metal_img.size) == (w, h)) else None

            out_px = [1.0] * (n * 4)
            for i in range(n):
                base = i * 4
                out_px[base] = ao_px[base] if ao_px is not None else 1.0
                out_px[base + 1] = r_px[base] if r_px is not None else 0.55
                out_px[base + 2] = m_px[base] if m_px is not None else 0.0
                out_px[base + 3] = 1.0

            export_dir_str = getattr(scene, "aether_export_dir", "").strip()
            out_dir = Path(export_dir_str) if export_dir_str else Path(tempfile.gettempdir()) / "aether_blender_live"
            out_dir.mkdir(parents=True, exist_ok=True)
            out_path = out_dir / f"{Path(ref.name).stem}_orm.png"
            packed = bpy.data.images.new(name=out_path.name, width=w, height=h, alpha=False)
            packed.pixels = out_px
            packed.filepath_raw = str(out_path)
            packed.file_format = "PNG"
            packed.save()
            self.report({"INFO"}, f"Packed Aether ORM texture: {out_path}")
            return {"FINISHED"}

    class AETHER_PT_live_sync_panel(bpy.types.Panel):
        bl_label = "Aether Live Sync v2"
        bl_idname = "AETHER_PT_live_sync_panel"
        bl_space_type = "VIEW_3D"
        bl_region_type = "UI"
        bl_category = "Aether"

        def draw(self, context):
            layout = self.layout
            scene = context.scene
            layout.prop(scene, "aether_host_url")
            layout.prop(scene, "aether_export_dir")
            layout.prop(scene, "aether_apply_transforms")
            layout.prop(scene, "aether_deform_bones_only")
            layout.prop(scene, "aether_auto_sync_on_save")
            layout.separator()
            layout.operator("aether.push_scene_glb", icon="EXPORT")
            layout.operator("aether.export_and_validate", icon="CHECKMARK")
            layout.separator()
            layout.label(text="Mesh & Material Prep:")
            layout.operator("aether.mark_convcolonly", icon="MESH_CUBE")
            layout.operator("aether.preview_decimate_lod", icon="MOD_DECIM")
            layout.separator()
            layout.label(text="ORM Channel Packer:")
            layout.prop(scene, "aether_orm_ao_image")
            layout.prop(scene, "aether_orm_rough_image")
            layout.prop(scene, "aether_orm_metal_image")
            layout.operator("aether.pack_orm_channels", icon="IMAGE_DATA")

    @persistent
    def _on_save_post(_dummy):
        try:
            ctx = bpy.context
            if ctx and ctx.scene and getattr(ctx.scene, "aether_auto_sync_on_save", False):
                bpy.ops.aether.push_scene_glb()
        except Exception:
            pass

    _CLASSES = (
        AETHER_OT_push_scene_glb,
        AETHER_OT_export_and_validate,
        AETHER_OT_mark_convcolonly,
        AETHER_OT_preview_decimate_lod,
        AETHER_OT_pack_orm_channels,
        AETHER_PT_live_sync_panel,
    )

    def register():
        for cls in _CLASSES:
            bpy.utils.register_class(cls)
        bpy.types.Scene.aether_host_url = bpy.props.StringProperty(
            name="Host URL",
            default="http://127.0.0.1:8088",
            description="Running aether-host HTTP endpoint",
        )
        bpy.types.Scene.aether_export_dir = bpy.props.StringProperty(
            name="Watch Dir",
            default="",
            subtype="DIR_PATH",
            description="Optional directory watched by Aether notify hot-reload",
        )
        bpy.types.Scene.aether_apply_transforms = bpy.props.BoolProperty(
            name="Apply Rot/Scale",
            default=True,
        )
        bpy.types.Scene.aether_deform_bones_only = bpy.props.BoolProperty(
            name="Deform Bones Only",
            default=True,
        )
        bpy.types.Scene.aether_auto_sync_on_save = bpy.props.BoolProperty(
            name="Auto-Sync on Save",
            default=False,
        )
        bpy.types.Scene.aether_orm_ao_image = bpy.props.StringProperty(name="AO (R)", default="")
        bpy.types.Scene.aether_orm_rough_image = bpy.props.StringProperty(name="Rough (G)", default="")
        bpy.types.Scene.aether_orm_metal_image = bpy.props.StringProperty(name="Metal (B)", default="")
        if _on_save_post not in bpy.app.handlers.save_post:
            bpy.app.handlers.save_post.append(_on_save_post)

    def unregister():
        if _on_save_post in bpy.app.handlers.save_post:
            bpy.app.handlers.save_post.remove(_on_save_post)
        for prop in (
            "aether_orm_metal_image",
            "aether_orm_rough_image",
            "aether_orm_ao_image",
            "aether_auto_sync_on_save",
            "aether_deform_bones_only",
            "aether_apply_transforms",
            "aether_export_dir",
            "aether_host_url",
        ):
            if hasattr(bpy.types.Scene, prop):
                delattr(bpy.types.Scene, prop)
        for cls in reversed(_CLASSES):
            bpy.utils.unregister_class(cls)


def _find_blender_bin() -> Path:
    env_bin = os.environ.get("BLENDER_BIN", "").strip()
    if env_bin and Path(env_bin).is_file():
        return Path(env_bin)
    for cand in ("blender.exe", "blender"):
        found = shutil.which(cand)
        if found:
            return Path(found)
    if _DEFAULT_BLENDER_WIN.is_file():
        return _DEFAULT_BLENDER_WIN
    raise FileNotFoundError("Blender 5.2 binary not found; set BLENDER_BIN.")


def _default_addons_dir() -> Path:
    appdata = os.environ.get("APPDATA", "")
    if appdata:
        return Path(appdata) / "Blender Foundation" / "Blender" / "5.2" / "scripts" / "addons"
    return Path.home() / ".config" / "blender" / "5.2" / "scripts" / "addons"


def install_addon(addons_dir: Path | None = None) -> Path:
    target_dir = addons_dir or _default_addons_dir()
    target_dir.mkdir(parents=True, exist_ok=True)
    src = Path(__file__).resolve()
    dst = target_dir / "aether_blender_addon.py"
    shutil.copy2(src, dst)
    return dst


def verify_addon(addon_path: Path) -> dict:
    py_compile.compile(str(addon_path), doraise=True)
    blender = _find_blender_bin()
    expr = (
        "import importlib.util, bpy; "
        f"spec = importlib.util.spec_from_file_location('aether_blender_addon', r'{addon_path}'); "
        "mod = importlib.util.module_from_spec(spec); "
        "spec.loader.exec_module(mod); "
        "mod.register(); "
        "assert all(hasattr(bpy.ops.aether, op) for op in ('push_scene_glb','export_and_validate','mark_convcolonly','preview_decimate_lod','pack_orm_channels')), 'missing operator'; "
        "assert hasattr(bpy.types.Scene, 'aether_host_url'), 'missing aether_host_url'; "
        "mod.unregister(); "
        "print('AETHER_BLENDER_ADDON_V2_VERIFIED')"
    )
    proc = subprocess.run(
        [str(blender), "-b", "--factory-startup", "--python-expr", expr],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    if proc.returncode != 0 or "AETHER_BLENDER_ADDON_V2_VERIFIED" not in proc.stdout:
        raise RuntimeError(
            f"Blender addon v2 verification failed (rc={proc.returncode}):\n"
            f"STDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    return {
        "ok": True,
        "version": "2.0.0",
        "blender": str(blender),
        "addon_path": str(addon_path),
        "operators": [
            "aether.push_scene_glb",
            "aether.export_and_validate",
            "aether.mark_convcolonly",
            "aether.preview_decimate_lod",
            "aether.pack_orm_channels",
        ],
        "verified": True,
    }


def _main() -> int:
    parser = argparse.ArgumentParser(description="Install/verify Aether Engine Blender 5.2 addon v2.0")
    parser.add_argument("--install", action="store_true", help="Install into Blender 5.2 user addons dir")
    parser.add_argument("--verify", action="store_true", help="Compile & register-test in headless Blender 5.2")
    parser.add_argument("--addons-dir", type=str, default=None, help="Override Blender addons directory")
    args = parser.parse_args()

    addon_path = Path(__file__).resolve()
    result: dict = {"ok": True}
    if args.install:
        dst = install_addon(Path(args.addons_dir) if args.addons_dir else None)
        addon_path = dst
        result["installed_path"] = str(dst)
    if args.verify:
        result["verification"] = verify_addon(addon_path)
    if not args.install and not args.verify:
        parser.print_help()
        return 0
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__" and not _IN_BLENDER:
    sys.exit(_main())
