#!/usr/bin/env python3
"""Aether Engine Windows Pipeline Control Center, 16 GB VRAM Supervisor & Project Scaffolder.

Zero external dependencies (Python 3.12 stdlib); invokes `.venv312` for Pillow/NumPy/Kokoro tasks.
Lives outside `engine/` so engine-only sessions never hit git conflicts.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

PIPELINE_DIR = Path(__file__).resolve().parent
PARENT_DIR = PIPELINE_DIR.parent
AETHER_ROOT = Path(
    os.environ.get(
        "AETHER_ROOT",
        str(PARENT_DIR.parent if (PARENT_DIR.parent / ".venv312").is_dir() else PARENT_DIR),
    )
)
ENGINE_DIR = PARENT_DIR if (PARENT_DIR / "Cargo.toml").is_file() else (AETHER_ROOT / "engine")


def _resolve_target_release() -> Path:
    candidates: list[Path] = [PARENT_DIR]
    if env_target := os.environ.get("CARGO_TARGET_DIR"):
        candidates.append(Path(env_target) / "release")
    candidates.extend([ENGINE_DIR / "target" / "release", AETHER_ROOT / "target" / "release"])
    for cand in candidates:
        if (cand / "aether-studio.exe").is_file() or (cand / "aether-host.exe").is_file():
            return cand
    return Path(os.environ.get("CARGO_TARGET_DIR", str(ENGINE_DIR / "target"))) / "release"


TARGET_RELEASE = _resolve_target_release()
VENV312_PYTHON = (
    PARENT_DIR / ".venv312" / "Scripts" / "python.exe"
    if (PARENT_DIR / ".venv312" / "Scripts" / "python.exe").is_file()
    else AETHER_ROOT / ".venv312" / "Scripts" / "python.exe"
)
FORGE3D_DIR = Path(os.environ.get("FORGE3D_HOME", str(AETHER_ROOT.parent / "forge3d")))
COMFYUI_DIR = FORGE3D_DIR / "engine" / "ComfyUI_windows_portable"
COMFYUI_URL = os.environ.get("COMFYUI_URL", "http://127.0.0.1:8189").rstrip("/")
FORGE3D_API_URL = os.environ.get("FORGE3D_API_URL", "http://127.0.0.1:8000").rstrip("/")
OLLAMA_HOST = os.environ.get("OLLAMA_HOST", "http://127.0.0.1:11434").rstrip("/")
PID_DIR = Path(os.environ.get("LOCALAPPDATA", str(Path.home()))) / "AetherEngine" / "pids"

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _http_json(method: str, url: str, body: dict | None = None, timeout: float = 3.0) -> tuple[int, Any]:
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Accept": "application/json"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with _NO_PROXY.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            try:
                return int(resp.status), json.loads(raw) if raw.strip() else {}
            except json.JSONDecodeError:
                return int(resp.status), raw
    except urllib.error.HTTPError as exc:
        return int(exc.code), exc.read().decode("utf-8", errors="replace")
    except (urllib.error.URLError, OSError) as exc:
        return 0, str(exc)


def _find_first_file(candidates: list[Path], glob_roots: list[tuple[Path, str]] | None = None) -> Path | None:
    for cand in candidates:
        if cand and cand.is_file():
            return cand
    if glob_roots:
        for base, pattern in glob_roots:
            if base.is_dir():
                matches = sorted(base.glob(pattern), reverse=True)
                for m in matches:
                    if m.is_file():
                        return m
    return None


def _which_any(*names: str) -> Path | None:
    for name in names:
        hit = shutil.which(name)
        if hit:
            return Path(hit)
    return None


def discover_tools() -> dict[str, str | None]:
    localapp = Path(os.environ.get("LOCALAPPDATA", str(Path.home() / "AppData" / "Local")))
    appdata = Path(os.environ.get("APPDATA", str(Path.home() / "AppData" / "Roaming")))
    pf = Path(os.environ.get("ProgramFiles", r"C:\Program Files"))
    pf86 = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
    winget_pkgs = localapp / "Microsoft" / "WinGet" / "Packages"
    winget_links = localapp / "Microsoft" / "WinGet" / "Links"
    kits_bin = pf86 / "Windows Kits" / "10" / "bin"

    def bin_or_none(p: Path | None) -> str | None:
        return str(p) if p and p.is_file() else None

    tools: dict[str, Path | None] = {
        "aether_studio": TARGET_RELEASE / "aether-studio.exe",
        "aether_host": TARGET_RELEASE / "aether-host.exe",
        "aether_player": TARGET_RELEASE / "aether-player.exe",
        "aether_cook": TARGET_RELEASE / "aether-cook.exe",
        "aether_bench": TARGET_RELEASE / "aether-bench.exe",
        "gltf_validator": _find_first_file(
            [
                PARENT_DIR / "tools" / "gltf_validator.exe",
                AETHER_ROOT / ".tools" / "bin" / "gltf_validator.exe",
                winget_links / "gltf_validator.exe",
            ]
            + ([p] if (p := _which_any("gltf_validator.exe", "gltf_validator")) else [])
        ),
        "ffmpeg": _find_first_file(
            ([p] if (p := _which_any("ffmpeg.exe", "ffmpeg")) else [])
            + [winget_links / "ffmpeg.exe"],
            [(winget_pkgs, "Gyan.FFmpeg*/*/bin/ffmpeg.exe"), (winget_pkgs, "Gyan.FFmpeg*/bin/ffmpeg.exe")],
        ),
        "blender": _find_first_file(
            [
                Path(os.environ.get("BLENDER_BIN", "")) if os.environ.get("BLENDER_BIN") else Path("__none__"),
                pf / "Blender Foundation" / "Blender 5.2" / "blender.exe",
            ]
            + ([p] if (p := _which_any("blender.exe")) else []),
            [(pf / "Blender Foundation", "*/blender.exe")],
        ),
        "blender_addon": _find_first_file(
            [
                appdata / "Blender Foundation" / "Blender" / "5.2" / "scripts" / "addons" / "aether_blender_addon.py",
            ],
            [(appdata / "Blender Foundation" / "Blender", "*/scripts/addons/aether_blender_addon.py")],
        ),
        "ollama": _find_first_file(
            ([p] if (p := _which_any("ollama.exe")) else [])
            + [localapp / "Programs" / "Ollama" / "ollama.exe"]
        ),
        "comfyui_python": COMFYUI_DIR / "python_embeded" / "python.exe",
        "comfyui_sdxl_ckpt": COMFYUI_DIR / "ComfyUI" / "models" / "checkpoints" / "sd_xl_base_1.0.safetensors",
        "comfyui_trellis2": COMFYUI_DIR / "ComfyUI" / "models" / "diffusion_models" / "trellis_2_int8_convrot.safetensors",
        "forge3d_start": FORGE3D_DIR / "engine" / "start-engine.ps1",
        "venv312_python": VENV312_PYTHON,
        "material_maker": _find_first_file(
            ([p] if (p := _which_any("material_maker.exe")) else [])
            + [
                winget_links / "material_maker.exe",
                pf / "Material Maker" / "material_maker.exe",
                localapp / "Programs" / "Material Maker" / "material_maker.exe",
            ],
            [(winget_pkgs, "RodZill4.MaterialMaker*/**/material_maker.exe"), (winget_pkgs, "RodZill4.MaterialMaker*/*/material_maker.exe")],
        ),
        "trenchbroom": _find_first_file(
            ([p] if (p := _which_any("TrenchBroom.exe", "trenchbroom.exe")) else [])
            + [
                winget_links / "TrenchBroom.exe",
                pf / "TrenchBroom" / "TrenchBroom.exe",
                localapp / "Programs" / "TrenchBroom" / "TrenchBroom.exe",
            ],
            [(winget_pkgs, "TrenchBroom.TrenchBroom*/**/TrenchBroom.exe"), (winget_pkgs, "TrenchBroom.TrenchBroom*/*/TrenchBroom.exe")],
        ),
        "tiled": _find_first_file(
            ([p] if (p := _which_any("tiled.exe")) else [])
            + [
                pf / "Tiled" / "tiled.exe",
                pf86 / "Tiled" / "tiled.exe",
                localapp / "Programs" / "Tiled" / "tiled.exe",
            ],
            [(winget_pkgs, "Tiled.Tiled*/**/tiled.exe")],
        ),
        "ldtk": _find_first_file(
            ([p] if (p := _which_any("LDtk.exe", "ldtk.exe")) else [])
            + [
                localapp / "Programs" / "LDtk" / "LDtk.exe",
                pf / "LDtk" / "LDtk.exe",
            ],
            [(winget_pkgs, "deepnight.LDtk*/**/LDtk.exe")],
        ),
        "inky": _find_first_file(
            ([p] if (p := _which_any("Inky.exe", "inky.exe")) else [])
            + [
                winget_links / "Inky.exe",
                localapp / "Programs" / "Inky" / "Inky.exe",
                pf / "Inky" / "Inky.exe",
            ],
            [(winget_pkgs, "Inkle.Inky*/**/Inky.exe"), (winget_pkgs, "Inkle.Inky*/*/Inky.exe")],
        ),
        "inno_iscc": _find_first_file(
            ([p] if (p := _which_any("ISCC.exe", "iscc.exe")) else [])
            + [
                pf86 / "Inno Setup 6" / "ISCC.exe",
                pf / "Inno Setup 6" / "ISCC.exe",
                localapp / "Programs" / "Inno Setup 6" / "ISCC.exe",
            ]
        ),
        "makeappx": _find_first_file([], [(kits_bin, "*/x64/makeappx.exe")]),
        "signtool": _find_first_file([], [(kits_bin, "*/x64/signtool.exe")]),
    }

    return {k: bin_or_none(v) for k, v in tools.items()}


def probe_gpu() -> dict[str, Any]:
    smi = _which_any("nvidia-smi.exe", "nvidia-smi")
    if not smi:
        return {"available": False}
    proc = subprocess.run(
        [
            str(smi),
            "--query-gpu=name,memory.total,memory.used,memory.free,driver_version",
            "--format=csv,noheader,nounits",
        ],
        capture_output=True,
        text=True,
        timeout=5,
        check=False,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        return {"available": False, "error": proc.stderr.strip()}
    parts = [p.strip() for p in proc.stdout.strip().splitlines()[0].split(",")]
    if len(parts) < 5:
        return {"available": False, "raw": proc.stdout.strip()}
    return {
        "available": True,
        "name": parts[0],
        "vram_total_mib": int(float(parts[1])),
        "vram_used_mib": int(float(parts[2])),
        "vram_free_mib": int(float(parts[3])),
        "driver_version": parts[4],
    }


def probe_services() -> dict[str, Any]:
    st_ollama, data_ollama = _http_json("GET", f"{OLLAMA_HOST}/api/tags", timeout=1.5)
    st_comfy, _ = _http_json("GET", f"{COMFYUI_URL}/system_stats", timeout=1.5)
    st_forge, _ = _http_json("GET", f"{FORGE3D_API_URL}/health", timeout=1.5)
    st_host, _ = _http_json("GET", "http://127.0.0.1:8088/health", timeout=1.5)
    ollama_models = []
    if st_ollama == 200 and isinstance(data_ollama, dict):
        ollama_models = [m.get("name") for m in data_ollama.get("models", []) if isinstance(m, dict)]
    return {
        "ollama": {"url": OLLAMA_HOST, "running": st_ollama == 200, "models": ollama_models},
        "comfyui": {"url": COMFYUI_URL, "running": st_comfy == 200},
        "forge3d_api": {"url": FORGE3D_API_URL, "running": st_forge == 200},
        "aether_host": {"url": "http://127.0.0.1:8088", "running": st_host == 200},
    }


def cmd_doctor(as_json: bool) -> int:
    tools = discover_tools()
    gpu = probe_gpu()
    services = probe_services()
    disk = shutil.disk_usage("C:\\")
    free_gb = round(disk.free / (1024**3), 2)
    total_gb = round(disk.total / (1024**3), 2)

    # Save tool_manifest.json for engine/Studio consumption
    manifest_path = PIPELINE_DIR / "tool_manifest.json"
    manifest = {
        "schema_version": 1,
        "updated_utc": datetime.now(timezone.utc).isoformat(),
        "aether_root": str(AETHER_ROOT),
        "pipeline_dir": str(PIPELINE_DIR),
        "env": {
            "COMFYUI_URL": COMFYUI_URL,
            "FORGE3D_HOME": str(FORGE3D_DIR),
            "FORGE3D_API_URL": FORGE3D_API_URL,
            "OLLAMA_HOST": OLLAMA_HOST,
        },
        "gpu": gpu,
        "disk_c": {"free_gb": free_gb, "total_gb": total_gb, "meets_80gb_floor": free_gb >= 80.0},
        "tools": tools,
        "services": services,
    }
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    present = sum(1 for v in tools.values() if v is not None)
    total = len(tools)
    manifest["summary"] = {"tools_found": present, "tools_total": total, "manifest_path": str(manifest_path)}

    if as_json:
        print(json.dumps(manifest, indent=2))
    else:
        print(f"Aether Windows Pipeline Doctor ({present}/{total} tools ready)")
        print(f"  GPU:  {gpu.get('name', 'N/A')} ({gpu.get('vram_free_mib', 0)}/{gpu.get('vram_total_mib', 0)} MiB free)")
        print(f"  Disk: C: {free_gb:.2f} GB free / {total_gb:.2f} GB total")
        print("  Tools:")
        for k, v in tools.items():
            mark = "OK  " if v else "MISS"
            print(f"    [{mark}] {k:20s} {v or '-'}")
        print("  Live Services:")
        for k, info in services.items():
            state = "UP  " if info["running"] else "DOWN"
            print(f"    [{state}] {k:14s} {info['url']}")
        print(f"  Manifest written: {manifest_path}")
    return 0


def _pid_file(name: str) -> Path:
    PID_DIR.mkdir(parents=True, exist_ok=True)
    return PID_DIR / f"{name}.pid"


def _spawn_detached(name: str, argv: list[str], cwd: Path | None = None, env: dict[str, str] | None = None) -> int:
    creation = subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.DETACHED_PROCESS
    proc = subprocess.Popen(
        argv,
        cwd=str(cwd) if cwd else None,
        env=env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        creationflags=creation,
    )
    _pid_file(name).write_text(str(proc.pid), encoding="utf-8")
    return proc.pid


def cmd_vram_switch(mode: str) -> int:
    actions: list[str] = []
    # 1. Free ComfyUI GPU models if running (except when keeping comfyui_pbr exclusively)
    if mode != "comfyui_pbr":
        st, _ = _http_json("POST", f"{COMFYUI_URL}/free", {"unload_models": True, "free_memory": True}, timeout=2.5)
        if st == 200:
            actions.append("comfyui:/free -> unloaded models & freed VRAM")

    # 2. Unload active Ollama models if switching away from ollama_llm
    if mode != "ollama_llm":
        st_ps, ps_data = _http_json("GET", f"{OLLAMA_HOST}/api/ps", timeout=2.0)
        if st_ps == 200 and isinstance(ps_data, dict):
            for m in ps_data.get("models", []):
                mname = m.get("name")
                if mname:
                    _http_json("POST", f"{OLLAMA_HOST}/api/generate", {"model": mname, "keep_alive": 0}, timeout=3.0)
                    actions.append(f"ollama:unloaded {mname}")

    time.sleep(0.3)
    gpu = probe_gpu()
    result = {
        "ok": True,
        "mode": mode,
        "actions": actions,
        "gpu": gpu,
    }
    print(json.dumps(result, indent=2))
    return 0


def cmd_start(target: str) -> int:
    tools = discover_tools()
    started: dict[str, Any] = {}
    targets = ["ollama", "comfyui", "host"] if target == "all" else [target]

    for t in targets:
        if t == "ollama" and tools["ollama"]:
            pid = _spawn_detached("ollama", [tools["ollama"], "serve"])
            started["ollama"] = {"pid": pid, "url": OLLAMA_HOST}
        elif t == "comfyui" and tools["comfyui_python"]:
            pid = _spawn_detached(
                "comfyui",
                [
                    tools["comfyui_python"],
                    "-s",
                    "ComfyUI\\main.py",
                    "--windows-standalone-build",
                    "--listen",
                    "127.0.0.1",
                    "--port",
                    "8189",
                    "--disable-auto-launch",
                ],
                cwd=COMFYUI_DIR,
            )
            started["comfyui"] = {"pid": pid, "url": COMFYUI_URL}
        elif t == "host" and tools["aether_host"]:
            pid = _spawn_detached(
                "aether_host",
                [tools["aether_host"], "--agent-http", "127.0.0.1:8088", "--dx12"],
                cwd=ENGINE_DIR,
            )
            started["aether_host"] = {"pid": pid, "url": "http://127.0.0.1:8088"}
        elif t == "studio" and tools["aether_studio"]:
            pid = _spawn_detached("aether_studio", [tools["aether_studio"], "--dx12"], cwd=ENGINE_DIR)
            started["aether_studio"] = {"pid": pid}
        elif t == "forge3d" and (FORGE3D_DIR / "scripts" / "dev.ps1").is_file():
            pid = _spawn_detached(
                "forge3d",
                ["powershell.exe", "-ExecutionPolicy", "Bypass", "-File", str(FORGE3D_DIR / "scripts" / "dev.ps1")],
                cwd=FORGE3D_DIR,
            )
            started["forge3d"] = {"pid": pid, "url": FORGE3D_API_URL}
        else:
            started[t] = {"ok": False, "error": f"tool not installed or unknown target '{t}'"}

    print(json.dumps({"ok": True, "started": started}, indent=2))
    return 0


def cmd_stop(target: str) -> int:
    stopped: list[str] = []
    names = ["ollama", "comfyui", "aether_host", "aether_studio", "forge3d"] if target == "all" else [
        "aether_host" if target == "host" else ("aether_studio" if target == "studio" else target)
    ]
    for name in names:
        pf = _pid_file(name)
        if pf.is_file():
            try:
                pid = int(pf.read_text(encoding="utf-8").strip())
                subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], capture_output=True, check=False)
                stopped.append(f"{name}:{pid}")
            except Exception:
                pass
            pf.unlink(missing_ok=True)
    print(json.dumps({"ok": True, "stopped": stopped}, indent=2))
    return 0


def cmd_new_project(name: str, parent_dir: Path, template: str, with_harness: bool = True) -> int:
    safe_name = "".join(c if (c.isalnum() or c in "_- ") else "_" for c in name).strip() or "AetherGame"
    proj_dir = (parent_dir / safe_name).resolve()
    subdirs = [
        "assets/models",
        "assets/textures",
        "assets/materials",
        "assets/audio",
        "assets/narrative",
        "assets/levels",
        "assets/atlases",
        "assets/scenes",
        "config",
        "saves",
        "build",
    ]
    for rel in subdirs:
        (proj_dir / rel).mkdir(parents=True, exist_ok=True)

    proj_meta = {
        "schema_version": 1,
        "name": safe_name,
        "template": template,
        "engine_version": "0.1.0",
        "created_utc": datetime.now(timezone.utc).isoformat(),
        "default_scene": "assets/scenes/main.aether",
        "default_narrative": "assets/narrative/intro.ink.json",
        "input_profile": "config/input_profile.json",
        "saves_dir": "saves",
        "watch_dirs": ["assets/models", "assets/textures", "assets/materials", "assets/narrative"],
    }
    (proj_dir / "aether_project.json").write_text(json.dumps(proj_meta, indent=2) + "\n", encoding="utf-8")

    # Starter InputProfile compatible with aether_core::save_game::InputProfile
    input_profile = {
        "schema_version": 1,
        "deadzone": 0.15,
        "mouse_sensitivity": 1.0,
        "invert_y": False,
        "bindings": {
            "move_forward": ["KeyW", "GamepadLeftStickY+"],
            "move_back": ["KeyS", "GamepadLeftStickY-"],
            "move_left": ["KeyA", "GamepadLeftStickX-"],
            "move_right": ["KeyD", "GamepadLeftStickX+"],
            "jump": ["Space", "GamepadSouth"],
            "interact": ["KeyE", "GamepadWest"],
            "quick_save": ["F5"],
            "quick_load": ["F9"],
        },
    }
    (proj_dir / "config" / "input_profile.json").write_text(json.dumps(input_profile, indent=2) + "\n", encoding="utf-8")

    # Starter Material Maker .ptex material compatible with native_import_ptex
    starter_ptex = {
        "name": "stone_floor",
        "nodes": [
            {
                "name": "Material",
                "type": "material",
                "parameters": {
                    "albedo_color": {"r": 0.42, "g": 0.40, "b": 0.37, "a": 1.0},
                    "metallic": 0.05,
                    "roughness": 0.72,
                    "emission_energy": 0.0,
                },
            }
        ],
        "connections": [],
    }
    (proj_dir / "assets" / "materials" / "stone_floor.ptex").write_text(
        json.dumps(starter_ptex, indent=2) + "\n", encoding="utf-8"
    )

    # Starter compiled Ink JSON story compatible with aether_core::narrative::NarrativeState
    starter_ink = {
        "inkVersion": 21,
        "root": [
            [{"->": "start"}],
            "done",
            {
                "start": [
                    f"^Welcome to {safe_name}. The Aether pipeline is live.",
                    "\n",
                    [
                        "ev",
                        "str",
                        "^Begin exploration",
                        "/str",
                        "/ev",
                        {"*": ".^.c-0", "flg": 20},
                        {"c-0": ["\n", {"->": "complete"}, {"#f": 5}]},
                    ],
                    None,
                ],
                "complete": ["^Objective reached. Ready for the next milestone.", "\n", "end", None],
            },
        ],
        "listDefs": {},
    }
    (proj_dir / "assets" / "narrative" / "intro.ink.json").write_text(
        json.dumps(starter_ink, indent=2) + "\n", encoding="utf-8"
    )

    # Double-click Windows launchers
    studio_exe = TARGET_RELEASE / "aether-studio.exe"
    host_exe = TARGET_RELEASE / "aether-host.exe"
    cook_exe = TARGET_RELEASE / "aether-cook.exe"
    pipeline_cmd = PIPELINE_DIR / "aether-pipeline.cmd"

    (proj_dir / "Open in Aether Studio.cmd").write_text(
        f'@echo off\r\ncd /d "%~dp0"\r\nstart "" "{studio_exe}" --dx12\r\n',
        encoding="utf-8",
    )
    (proj_dir / "Start Agent Host.cmd").write_text(
        f'@echo off\r\ncd /d "%~dp0"\r\n"{host_exe}" --agent-http 127.0.0.1:8088 --dx12\r\n',
        encoding="utf-8",
    )
    (proj_dir / "Cook Game Package.cmd").write_text(
        f'@echo off\r\ncd /d "%~dp0"\r\n"{cook_exe}" --input "%~dp0assets" --output "%~dp0build\\game.apak" --provenance\r\npause\r\n',
        encoding="utf-8",
    )
    (proj_dir / "Launch Pipeline Watch.cmd").write_text(
        f'@echo off\r\ncd /d "%~dp0"\r\ncall "{pipeline_cmd}" watch "%~dp0"\r\n',
        encoding="utf-8",
    )

    harness_initialized = False
    harness_script = PIPELINE_DIR / "harness" / "aether_harness.py"
    if with_harness and harness_script.is_file():
        py = str(VENV312_PYTHON) if VENV312_PYTHON.is_file() else sys.executable
        genre = "fps" if template == "fps" else ("rpg" if template == "rpg" else "sandbox")
        pr = subprocess.run(
            [py, str(harness_script), "init", str(proj_dir), "--name", safe_name, "--genre", genre],
            capture_output=True,
            text=True,
            check=False,
        )
        harness_initialized = pr.returncode == 0

    print(
        json.dumps(
            {
                "ok": True,
                "project_dir": str(proj_dir),
                "template": template,
                "harness_initialized": harness_initialized,
                "files_created": [
                    "aether_project.json",
                    "config/input_profile.json",
                    "assets/materials/stone_floor.ptex",
                    "assets/narrative/intro.ink.json",
                    "Open in Aether Studio.cmd",
                    "Start Agent Host.cmd",
                    "Cook Game Package.cmd",
                    "Launch Pipeline Watch.cmd",
                ]
                + (["harness.json", "invariants.json", "AGENTS.md", "Run Harness Verify.cmd"] if harness_initialized else []),
            },
            indent=2,
        )
    )
    return 0


def cmd_launch_dcc(app: str, target_file: str | None) -> int:
    tools = discover_tools()
    key_map = {
        "blender": "blender",
        "material-maker": "material_maker",
        "material_maker": "material_maker",
        "trenchbroom": "trenchbroom",
        "tiled": "tiled",
        "ldtk": "ldtk",
        "inky": "inky",
    }
    key = key_map.get(app.lower())
    if not key or not tools.get(key):
        print(json.dumps({"ok": False, "error": f"DCC '{app}' is not installed"}, indent=2))
        return 1
    exe = tools[key]
    assert exe is not None
    argv = [exe] + ([target_file] if target_file else [])
    pid = _spawn_detached(f"dcc_{key}", argv)
    print(json.dumps({"ok": True, "dcc": key, "exe": exe, "pid": pid, "file": target_file}, indent=2))
    return 0


def cmd_pbr_from_albedo(input_image: Path, out_dir: Path, roughness: float, metallic: float) -> int:
    py = str(VENV312_PYTHON) if VENV312_PYTHON.is_file() else sys.executable
    extractor = PIPELINE_DIR / "pbr_map_extractor.py"
    proc = subprocess.run(
        [py, str(extractor), str(input_image), str(out_dir), "--roughness", str(roughness), "--metallic", str(metallic)],
        check=False,
    )
    return proc.returncode


def _process_watch_pass(project_dir: Path, host_url: str, seen: dict[str, float], tools: dict[str, str | None]) -> list[dict]:
    assets_dir = project_dir / "assets"
    events: list[dict] = []
    if not assets_dir.is_dir():
        return events
    for p in sorted(assets_dir.rglob("*")):
        if not p.is_file() or p.name.endswith(".aether.meta"):
            continue
        mtime = p.stat().st_mtime
        key = str(p.resolve())
        if seen.get(key) == mtime:
            continue
        seen[key] = mtime
        ext = p.suffix.lower()

        if ext in (".glb", ".gltf"):
            val_ok = True
            if tools.get("gltf_validator"):
                pr = subprocess.run([tools["gltf_validator"], "-o", str(p)], capture_output=True, text=True, check=False)
                val_ok = pr.returncode == 0
            st, _ = _http_json("POST", f"{host_url}/aether/call", {"tool": "native_import_asset", "args": {"path": key}}, timeout=2.0)
            events.append({"file": str(p.relative_to(project_dir)), "kind": "mesh", "gltf_valid": val_ok, "host_notified": st == 200})
        elif ext == ".ptex":
            st, _ = _http_json("POST", f"{host_url}/aether/call", {"tool": "native_import_ptex", "args": {"path": key}}, timeout=2.0)
            events.append({"file": str(p.relative_to(project_dir)), "kind": "ptex", "host_notified": st == 200})
        elif p.name.lower().endswith("_albedo_src.png"):
            rc = cmd_pbr_from_albedo(p, p.parent, 0.55, 0.05)
            events.append({"file": str(p.relative_to(project_dir)), "kind": "pbr_extract", "ok": rc == 0})
        elif p.name.lower().endswith(".ink.json"):
            try:
                json.loads(p.read_text(encoding="utf-8"))
                valid = True
            except Exception:
                valid = False
            events.append({"file": str(p.relative_to(project_dir)), "kind": "narrative", "json_valid": valid})
    return events


def cmd_watch(project_dir: Path, host_url: str, once: bool) -> int:
    tools = discover_tools()
    seen: dict[str, float] = {}
    if once:
        events = _process_watch_pass(project_dir.resolve(), host_url.rstrip("/"), seen, tools)
        print(json.dumps({"ok": True, "project_dir": str(project_dir.resolve()), "events": events}, indent=2))
        return 0
    print(f"Watching {project_dir.resolve() / 'assets'} (Ctrl+C to stop)...")
    try:
        while True:
            events = _process_watch_pass(project_dir.resolve(), host_url.rstrip("/"), seen, tools)
            for ev in events:
                print(json.dumps(ev))
            time.sleep(0.5)
    except KeyboardInterrupt:
        return 0


def main() -> int:
    parser = argparse.ArgumentParser(prog="aether-pipeline", description="Aether Engine Windows Pipeline Control Center")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_doc = sub.add_parser("doctor", help="Check Windows GPU, disk, binaries, DCCs, and local AI services")
    p_doc.add_argument("--json", action="store_true", dest="as_json")

    p_st = sub.add_parser("status", help="Show live local AI and Aether host service status")
    p_st.add_argument("--json", action="store_true", dest="as_json")

    p_start = sub.add_parser("start", help="Start local service(s): studio|host|ollama|comfyui|forge3d|all")
    p_start.add_argument("target", choices=["studio", "host", "ollama", "comfyui", "forge3d", "all"])

    p_stop = sub.add_parser("stop", help="Stop managed local service(s)")
    p_stop.add_argument("target", choices=["studio", "host", "ollama", "comfyui", "forge3d", "all"])

    p_vram = sub.add_parser("vram-switch", help="Release GPU VRAM from other local AI services for target mode")
    p_vram.add_argument("mode", choices=["studio_rt", "comfyui_pbr", "forge3d_3d", "ollama_llm"])

    p_new = sub.add_parser("new-project", help="Scaffold a complete Aether Windows game project")
    p_new.add_argument("name")
    p_new.add_argument("--dir", type=Path, default=Path.cwd())
    p_new.add_argument("--template", choices=["fps", "rpg", "sandbox"], default="sandbox")
    p_new.add_argument("--no-harness", action="store_true", help="Skip auto-initializing aether-harness")

    p_watch = sub.add_parser("watch", help="Watch a project's assets/ folder for live export/validation")
    p_watch.add_argument("project_dir", type=Path)
    p_watch.add_argument("--host", default="http://127.0.0.1:8088")
    p_watch.add_argument("--once", action="store_true")

    p_dcc = sub.add_parser("launch-dcc", help="Launch a companion Windows DCC tool")
    p_dcc.add_argument("app", choices=["blender", "material-maker", "trenchbroom", "tiled", "ldtk", "inky"])
    p_dcc.add_argument("file", nargs="?", default=None)

    p_pbr = sub.add_parser("pbr-from-albedo", help="Extract Normal + ORM + .aether.meta from an albedo image")
    p_pbr.add_argument("input_image", type=Path)
    p_pbr.add_argument("out_dir", type=Path)
    p_pbr.add_argument("--roughness", type=float, default=0.55)
    p_pbr.add_argument("--metallic", type=float, default=0.05)

    args = parser.parse_args()
    if args.cmd == "doctor":
        return cmd_doctor(args.as_json)
    if args.cmd == "status":
        print(json.dumps({"gpu": probe_gpu(), "services": probe_services()}, indent=2))
        return 0
    if args.cmd == "start":
        return cmd_start(args.target)
    if args.cmd == "stop":
        return cmd_stop(args.target)
    if args.cmd == "vram-switch":
        return cmd_vram_switch(args.mode)
    if args.cmd == "new-project":
        return cmd_new_project(args.name, args.dir, args.template, with_harness=not args.no_harness)
    if args.cmd == "watch":
        return cmd_watch(args.project_dir, args.host, args.once)
    if args.cmd == "launch-dcc":
        return cmd_launch_dcc(args.app, args.file)
    if args.cmd == "pbr-from-albedo":
        return cmd_pbr_from_albedo(args.input_image, args.out_dir, args.roughness, args.metallic)
    return 0


if __name__ == "__main__":
    sys.exit(main())
