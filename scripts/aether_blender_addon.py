#!/usr/bin/env python3
"""Aether Engine Live Sync Addon for Blender 5.2 LTS (dual-mode: Blender addon + CLI installer).

Blender Addon Mode:
  Adds an "Aether" tab in the 3D Viewport N-panel with:
    - One-click "Push to Aether" (`aether.push_scene_glb`) exporting a glTF 2.0 GLB
      (Y-up, optional apply transforms, deform-bones-only, NLA strips) and pushing
      directly to a running `aether-host` via `POST /aether/call` (`native_import_asset`)
      or writing into a watched hot-reload folder.
    - Optional "Auto-Sync on Save" (`bpy.app.handlers.save_post`).

CLI Mode (run with system Python):
    python scripts/aether_blender_addon.py --install
    python scripts/aether_blender_addon.py --verify
    python scripts/aether_blender_addon.py --install --verify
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
    "version": (1, 0, 0),
    "blender": (5, 0, 0),
    "location": "View3D > Sidebar > Aether",
    "description": "One-click GLB export & live hot-reload sync into Aether Engine Studio",
    "category": "Import-Export",
}

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
_DEFAULT_BLENDER_WIN = Path(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")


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
        # Filter kwargs defensively against minor Blender 5.x signature variations.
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

    class AETHER_PT_live_sync_panel(bpy.types.Panel):
        bl_label = "Aether Live Sync"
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
        AETHER_PT_live_sync_panel,
    )

    def register():
        for cls in _CLASSES:
            bpy.utils.register_class(cls)
        bpy.types.Scene.aether_host_url = bpy.props.StringProperty(
            name="Host URL",
            default="http://127.0.0.1:8080",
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
        if _on_save_post not in bpy.app.handlers.save_post:
            bpy.app.handlers.save_post.append(_on_save_post)

    def unregister():
        if _on_save_post in bpy.app.handlers.save_post:
            bpy.app.handlers.save_post.remove(_on_save_post)
        for prop in (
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
        "assert hasattr(bpy.ops.aether, 'push_scene_glb'), 'missing push_scene_glb'; "
        "assert hasattr(bpy.types.Scene, 'aether_host_url'), 'missing aether_host_url'; "
        "mod.unregister(); "
        "print('AETHER_BLENDER_ADDON_VERIFIED')"
    )
    proc = subprocess.run(
        [str(blender), "-b", "--factory-startup", "--python-expr", expr],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    if proc.returncode != 0 or "AETHER_BLENDER_ADDON_VERIFIED" not in proc.stdout:
        raise RuntimeError(
            f"Blender addon verification failed (rc={proc.returncode}):\n"
            f"STDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    return {
        "ok": True,
        "blender": str(blender),
        "addon_path": str(addon_path),
        "verified": True,
    }


def _main() -> int:
    parser = argparse.ArgumentParser(description="Install/verify Aether Engine Blender 5.2 addon")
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
