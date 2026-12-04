#!/usr/bin/env python3
"""Stdlib-only mcp-for-blender bridge pairing Blender 5.2 with a running aether-host.

Modes:
  1. Direct GLB push:
       python scripts/mcp_blender_bridge.py --host-url http://127.0.0.1:PORT --export-glb model.glb
  2. Headless Blender export + live host import:
       python scripts/mcp_blender_bridge.py --host-url http://127.0.0.1:PORT --blend hero.blend --scene Scene --out hero.glb
  3. MCP stdio JSON-RPC 2.0 bridge:
       python scripts/mcp_blender_bridge.py --host-url http://127.0.0.1:PORT --mcp-stdio
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
_DEFAULT_BLENDER_WIN = Path(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")


def find_blender_bin(explicit: str | None = None) -> Path:
    """Locate Blender binary from explicit path, BLENDER_BIN env, PATH, or default install."""
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    env_bin = os.environ.get("BLENDER_BIN", "").strip()
    if env_bin:
        candidates.append(Path(env_bin))
    for name in ("blender.exe", "blender"):
        found = shutil.which(name)
        if found:
            candidates.append(Path(found))
    candidates.append(_DEFAULT_BLENDER_WIN)

    for cand in candidates:
        if cand.is_file():
            return cand
    raise FileNotFoundError(
        "Blender binary not found. Set BLENDER_BIN or pass --blender-bin."
    )


def find_export_script() -> Path:
    script = Path(__file__).resolve().parent / "blender_export_headless.py"
    if not script.is_file():
        raise FileNotFoundError(f"Missing export script: {script}")
    return script


def validate_glb_file(glb_path: Path) -> dict[str, Any]:
    """Perform structural GLB v2 header validation before sending to aether-host."""
    if not glb_path.is_file():
        raise FileNotFoundError(f"GLB file does not exist: {glb_path}")
    size = glb_path.stat().st_size
    if size < 20:
        raise ValueError(f"GLB file too small ({size} bytes): {glb_path}")
    with glb_path.open("rb") as fh:
        header = fh.read(20)
    magic, version, total_len = struct.unpack("<4sII", header[:12])
    if magic != b"glTF" or version != 2:
        raise ValueError(f"Invalid GLB header (magic={magic!r}, version={version}): {glb_path}")
    if total_len != size:
        raise ValueError(f"GLB length mismatch (header={total_len}, actual={size}): {glb_path}")
    return {"path": str(glb_path.resolve()), "bytes": size, "version": version}


def _http_json(
    method: str,
    url: str,
    payload: dict[str, Any] | None = None,
    timeout: float = 30.0,
) -> tuple[int, Any]:
    headers: dict[str, str] = {"Accept": "application/json"}
    data: bytes | None = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method.upper())
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return int(resp.status), json.loads(raw) if raw.strip() else {}
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace") if exc.fp is not None else ""
        try:
            parsed = json.loads(raw) if raw.strip() else {"error": raw}
        except json.JSONDecodeError:
            parsed = {"error": raw or str(exc)}
        return int(exc.code), parsed


def call_aether_tool(
    host_url: str,
    tool: str,
    args: dict[str, Any],
    timeout: float = 30.0,
) -> dict[str, Any]:
    base = host_url.rstrip("/")
    status, parsed = _http_json(
        "POST",
        f"{base}/aether/call",
        {"tool": tool, "args": args},
        timeout=timeout,
    )
    if status >= 400:
        raise RuntimeError(f"HTTP {status} from {base}/aether/call ({tool}): {parsed}")
    if not isinstance(parsed, dict) or parsed.get("ok") is False:
        err = parsed.get("error") if isinstance(parsed, dict) else parsed
        raise RuntimeError(f"aether-host tool '{tool}' failed: {err}")
    return parsed


def check_host_health(host_url: str, timeout: float = 10.0) -> dict[str, Any]:
    base = host_url.rstrip("/")
    status, parsed = _http_json("GET", f"{base}/health", timeout=timeout)
    if status >= 400 or not isinstance(parsed, dict):
        raise RuntimeError(f"GET {base}/health failed (HTTP {status}): {parsed}")
    return parsed


def push_glb_to_host(
    host_url: str,
    glb_path: Path,
    convention: str = "blender",
    timeout: float = 30.0,
) -> dict[str, Any]:
    glb_info = validate_glb_file(glb_path)
    res = call_aether_tool(
        host_url,
        "native_import_asset",
        {"path": glb_info["path"], "convention": convention},
        timeout=timeout,
    )
    return {
        "ok": True,
        "glb": glb_info,
        "host_url": host_url.rstrip("/"),
        "import_result": res.get("result", res),
    }


def run_blender_export(
    *,
    mode: str,
    input_path: Path | None,
    scene: str,
    out_glb: Path,
    blender_bin: str | None = None,
    strict_root: bool = False,
    pack_orm: bool = False,
    timeout: float = 120.0,
) -> dict[str, Any]:
    exe = find_blender_bin(blender_bin)
    script = find_export_script()
    out_glb.parent.mkdir(parents=True, exist_ok=True)
    if out_glb.exists():
        out_glb.unlink()

    cmd: list[str] = [str(exe), "-b", "--factory-startup", "-noaudio"]
    if mode == "blend" and input_path is not None:
        cmd.append(str(input_path))
    cmd.extend(["--python", str(script), "--", "--mode", mode, "--scene", scene, "--out", str(out_glb)])
    if input_path is not None and mode != "blend":
        cmd.extend(["--in", str(input_path)])
    if strict_root:
        cmd.append("--strict-root")
    if pack_orm:
        cmd.append("--pack-orm")

    proc = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
        check=False,
    )
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        raise RuntimeError(f"Blender headless export failed (rc={proc.returncode}): {detail}")
    glb_info = validate_glb_file(out_glb)
    return {
        "blender_bin": str(exe),
        "mode": mode,
        "scene": scene,
        "glb": glb_info,
    }


def inspect_blend_file(blend_path: Path, blender_bin: str | None = None, timeout: float = 30.0) -> dict[str, Any]:
    if not blend_path.is_file():
        raise FileNotFoundError(f".blend file not found: {blend_path}")
    exe = find_blender_bin(blender_bin)
    expr = (
        "import bpy, json\n"
        "scenes = []\n"
        "for sc in bpy.data.scenes:\n"
        "    objs = []\n"
        "    for o in sc.objects:\n"
        "        entry = {'name': o.name, 'type': o.type}\n"
        "        if o.type == 'ARMATURE' and o.data:\n"
        "            entry['bones'] = [b.name for b in o.data.bones]\n"
        "        if o.animation_data:\n"
        "            entry['nla_tracks'] = [t.name for t in o.animation_data.nla_tracks]\n"
        "        objs.append(entry)\n"
        "    scenes.append({'name': sc.name, 'objects': objs})\n"
        "print('AETHER_BLEND_INSPECT:' + json.dumps({'scenes': scenes, 'materials': [m.name for m in bpy.data.materials]}))\n"
    )
    proc = subprocess.run(
        [str(exe), "-b", "--factory-startup", "-noaudio", str(blend_path), "--python-expr", expr],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"Blender inspect failed (rc={proc.returncode}): {proc.stderr or proc.stdout}")
    for line in proc.stdout.splitlines():
        if line.startswith("AETHER_BLEND_INSPECT:"):
            return json.loads(line[len("AETHER_BLEND_INSPECT:") :])
    raise RuntimeError(f"Blender inspect did not emit summary:\n{proc.stdout}\n{proc.stderr}")


def _mcp_tools_spec() -> list[dict[str, Any]]:
    return [
        {
            "name": "blender_export_and_import",
            "description": "Export a .blend/.fbx/.usd asset via Blender 5.2 headless pipeline and import the GLB into aether-host.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {"type": "string", "enum": ["blend", "fbx", "usd", "map"], "default": "blend"},
                    "input_path": {"type": "string"},
                    "scene": {"type": "string", "default": "Scene"},
                    "out_glb": {"type": "string"},
                    "strict_root": {"type": "boolean", "default": False},
                    "pack_orm": {"type": "boolean", "default": False},
                    "host_url": {"type": "string"},
                },
                "required": ["input_path"],
            },
        },
        {
            "name": "blender_push_glb",
            "description": "Validate an existing GLB and import it into aether-host via native_import_asset.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "glb_path": {"type": "string"},
                    "convention": {"type": "string", "default": "blender"},
                    "host_url": {"type": "string"},
                },
                "required": ["glb_path"],
            },
        },
        {
            "name": "blender_inspect_scene",
            "description": "Inspect scenes, objects, armature bones, NLA tracks, and materials inside a .blend file.",
            "inputSchema": {
                "type": "object",
                "properties": {"blend_path": {"type": "string"}},
                "required": ["blend_path"],
            },
        },
        {
            "name": "aether_scene_inspect",
            "description": "Query native_scene_graph inspect on the paired aether-host instance.",
            "inputSchema": {
                "type": "object",
                "properties": {"host_url": {"type": "string"}},
            },
        },
        {
            "name": "aether_host_health",
            "description": "Query GET /health on the paired aether-host instance.",
            "inputSchema": {
                "type": "object",
                "properties": {"host_url": {"type": "string"}},
            },
        },
        {
            "name": "quit",
            "description": "Terminate the mcp-for-blender stdio server cleanly.",
            "inputSchema": {"type": "object", "properties": {}},
        },
    ]


def _read_mcp_message(stdin_buf: Any) -> tuple[dict[str, Any] | None, bool]:
    """Read either Content-Length framed or newline-delimited JSON-RPC 2.0 message."""
    while True:
        line = stdin_buf.readline()
        if not line:
            return None, False
        stripped = line.strip()
        if not stripped:
            continue
        if stripped.lower().startswith(b"content-length:"):
            length = int(stripped.split(b":", 1)[1].strip())
            while True:
                hdr_line = stdin_buf.readline()
                if not hdr_line or hdr_line in (b"\r\n", b"\n"):
                    break
            body = stdin_buf.read(length)
            return json.loads(body.decode("utf-8")), True
        return json.loads(stripped.decode("utf-8")), False


def _write_mcp_message(stdout_buf: Any, msg: dict[str, Any], content_length_framed: bool) -> None:
    raw = json.dumps(msg, separators=(",", ":")).encode("utf-8")
    if content_length_framed:
        frame = f"Content-Length: {len(raw)}\r\n\r\n".encode("ascii") + raw
        stdout_buf.write(frame)
    else:
        stdout_buf.write(raw + b"\n")
    stdout_buf.flush()


def run_mcp_stdio(default_host_url: str, blender_bin: str | None) -> int:
    stdin_buf = sys.stdin.buffer
    stdout_buf = sys.stdout.buffer

    while True:
        try:
            msg, framed = _read_mcp_message(stdin_buf)
        except Exception as exc:
            _write_mcp_message(
                stdout_buf,
                {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": f"Parse error: {exc}"}},
                False,
            )
            continue

        if msg is None:
            return 0

        req_id = msg.get("id")
        method = msg.get("method", "")
        params = msg.get("params") or {}

        if method == "notifications/initialized":
            continue

        def _reply(result: Any) -> None:
            if req_id is not None:
                _write_mcp_message(stdout_buf, {"jsonrpc": "2.0", "id": req_id, "result": result}, framed)

        def _reply_err(code: int, message: str) -> None:
            if req_id is not None:
                _write_mcp_message(
                    stdout_buf,
                    {"jsonrpc": "2.0", "id": req_id, "error": {"code": code, "message": message}},
                    framed,
                )

        if method == "initialize":
            _reply(
                {
                    "protocolVersion": params.get("protocolVersion", "2024-11-05"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "aether-mcp-for-blender", "version": "0.1.0"},
                }
            )
        elif method == "ping":
            _reply({})
        elif method == "tools/list":
            _reply({"tools": _mcp_tools_spec()})
        elif method == "tools/call":
            tool_name = params.get("name", "")
            tool_args = params.get("arguments") or {}
            host_url = str(tool_args.get("host_url") or default_host_url)
            try:
                if tool_name == "quit":
                    _reply({"content": [{"type": "text", "text": json.dumps({"ok": True})}], "isError": False})
                    return 0
                if tool_name == "blender_push_glb":
                    out = push_glb_to_host(
                        host_url,
                        Path(str(tool_args["glb_path"])),
                        convention=str(tool_args.get("convention", "blender")),
                    )
                elif tool_name == "blender_export_and_import":
                    in_path = Path(str(tool_args["input_path"]))
                    mode = str(tool_args.get("mode", "blend"))
                    scene = str(tool_args.get("scene", "Scene"))
                    out_glb_raw = tool_args.get("out_glb")
                    if out_glb_raw:
                        exp = run_blender_export(
                            mode=mode,
                            input_path=in_path,
                            scene=scene,
                            out_glb=Path(str(out_glb_raw)),
                            blender_bin=blender_bin,
                            strict_root=bool(tool_args.get("strict_root", False)),
                            pack_orm=bool(tool_args.get("pack_orm", False)),
                        )
                        imp = push_glb_to_host(host_url, Path(str(out_glb_raw)))
                    else:
                        with tempfile.TemporaryDirectory(prefix="aether_mcp_bl_") as td:
                            tmp_glb = Path(td) / f"{in_path.stem}.glb"
                            exp = run_blender_export(
                                mode=mode,
                                input_path=in_path,
                                scene=scene,
                                out_glb=tmp_glb,
                                blender_bin=blender_bin,
                                strict_root=bool(tool_args.get("strict_root", False)),
                                pack_orm=bool(tool_args.get("pack_orm", False)),
                            )
                            imp = push_glb_to_host(host_url, tmp_glb)
                    out = {"ok": True, "export": exp, "import": imp}
                elif tool_name == "blender_inspect_scene":
                    out = inspect_blend_file(Path(str(tool_args["blend_path"])), blender_bin=blender_bin)
                elif tool_name == "aether_scene_inspect":
                    out = call_aether_tool(host_url, "native_scene_graph", {"action": "inspect"})
                elif tool_name == "aether_host_health":
                    out = check_host_health(host_url)
                else:
                    _reply_err(-32601, f"Unknown tool: {tool_name}")
                    continue

                _reply({"content": [{"type": "text", "text": json.dumps(out)}], "isError": False})
            except Exception as exc:
                _reply({"content": [{"type": "text", "text": str(exc)}], "isError": True})
        else:
            _reply_err(-32601, f"Method not found: {method}")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    p = argparse.ArgumentParser(
        description="mcp-for-blender bridge pairing Blender 5.2 export with aether-host"
    )
    p.add_argument(
        "--host-url",
        default=os.environ.get("AETHER_HOST_URL", "http://127.0.0.1:8080"),
        help="Running aether-host HTTP base URL (e.g. http://127.0.0.1:8080)",
    )
    p.add_argument(
        "--export-glb",
        type=Path,
        default=None,
        help="Existing .glb path to validate and push to aether-host via native_import_asset",
    )
    p.add_argument(
        "--blend",
        type=Path,
        default=None,
        help="Input .blend file to export with Blender 5.2 before pushing to aether-host",
    )
    p.add_argument(
        "--in",
        dest="input_path",
        type=Path,
        default=None,
        help="Input asset path (.blend/.fbx/.usd/.usda/.usdc) to export via Blender 5.2",
    )
    p.add_argument(
        "--mode",
        choices=["blend", "fbx", "usd", "map"],
        default="blend",
        help="Blender export input mode when using --blend or --in (default: blend)",
    )
    p.add_argument("--scene", default="Scene", help="Blender scene name (default: Scene)")
    p.add_argument("--out", type=Path, default=None, help="Output .glb path when exporting from Blender")
    p.add_argument("--blender-bin", default=None, help="Override path to blender.exe")
    p.add_argument("--strict-root", action="store_true", help="Fail if armature lacks 'root' deform bone")
    p.add_argument("--pack-orm", action="store_true", help="Force ORM texture packing in Blender")
    p.add_argument("--convention", default="blender", help="Asset coordinate convention (default: blender)")
    p.add_argument(
        "--mcp-stdio",
        action="store_true",
        help="Run as a JSON-RPC 2.0 mcp-for-blender stdio server",
    )
    return p.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)

    if args.mcp_stdio:
        return run_mcp_stdio(args.host_url, args.blender_bin)

    src_input = args.blend or args.input_path
    if src_input is None and args.export_glb is None:
        print("ERROR: specify --export-glb <path.glb>, --blend <path.blend>, or --mcp-stdio", file=sys.stderr)
        return 2

    try:
        if src_input is not None:
            mode = "blend" if args.blend is not None and args.input_path is None else args.mode
            out_glb = args.out or args.export_glb
            if out_glb is not None:
                exp = run_blender_export(
                    mode=mode,
                    input_path=src_input,
                    scene=args.scene,
                    out_glb=out_glb,
                    blender_bin=args.blender_bin,
                    strict_root=args.strict_root,
                    pack_orm=args.pack_orm,
                )
                imp = push_glb_to_host(args.host_url, out_glb, convention=args.convention)
                result = {"ok": True, "export": exp, "import": imp}
            else:
                with tempfile.TemporaryDirectory(prefix="aether_bl_bridge_") as td:
                    tmp_glb = Path(td) / f"{src_input.stem}.glb"
                    exp = run_blender_export(
                        mode=mode,
                        input_path=src_input,
                        scene=args.scene,
                        out_glb=tmp_glb,
                        blender_bin=args.blender_bin,
                        strict_root=args.strict_root,
                        pack_orm=args.pack_orm,
                    )
                    imp = push_glb_to_host(args.host_url, tmp_glb, convention=args.convention)
                    result = {"ok": True, "export": exp, "import": imp}
        else:
            assert args.export_glb is not None
            result = push_glb_to_host(args.host_url, args.export_glb, convention=args.convention)
    except Exception as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
