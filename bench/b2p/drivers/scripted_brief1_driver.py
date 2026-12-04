#!/usr/bin/env python3
"""Hand-written scripted driver attempting to solve Brief 01 (Three Keys Room)
using ONLY real, non-stub tools available in `aether-host` today.

Supports both HTTP (`POST /aether/call`) and MCP stdio (`bench/b2p/mcp_proxy.py`)
selected via `AETHER_B2P_TRANSPORT`.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import urllib.error
import urllib.request
from typing import Any

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class ToolClient:
    def __init__(self, transport: str, host_url: str, mcp_proxy_script: str) -> None:
        self.transport = transport
        self.host_url = host_url.rstrip("/")
        self.mcp_proxy_script = mcp_proxy_script
        self._mcp_proc: subprocess.Popen[str] | None = None
        self._rpc_id = 0

    def __enter__(self) -> "ToolClient":
        if self.transport == "mcp-stdio":
            env = os.environ.copy()
            env["AETHER_B2P_HOST_URL"] = self.host_url
            self._mcp_proc = subprocess.Popen(
                [sys.executable, self.mcp_proxy_script],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                env=env,
            )
            self._mcp_rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "scripted-b1", "version": "0.1"}})
            self._mcp_rpc("tools/list", {})
        return self

    def __exit__(self, *_: Any) -> None:
        if self._mcp_proc is not None:
            try:
                if self._mcp_proc.stdin:
                    self._mcp_proc.stdin.close()
                self._mcp_proc.wait(timeout=3.0)
            except Exception:
                self._mcp_proc.kill()
            self._mcp_proc = None

    def _mcp_rpc(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        assert self._mcp_proc is not None and self._mcp_proc.stdin and self._mcp_proc.stdout
        self._rpc_id += 1
        req = {"jsonrpc": "2.0", "id": self._rpc_id, "method": method, "params": params}
        self._mcp_proc.stdin.write(json.dumps(req) + "\n")
        self._mcp_proc.stdin.flush()
        line = self._mcp_proc.stdout.readline()
        return json.loads(line) if line.strip() else {}

    def call(self, tool: str, args: dict[str, Any]) -> dict[str, Any]:
        if self.transport == "mcp-stdio":
            resp = self._mcp_rpc("tools/call", {"name": tool, "arguments": args})
            res = resp.get("result") or {}
            is_err = bool(res.get("isError", False))
            text = ""
            content = res.get("content") or []
            if content and isinstance(content[0], dict):
                text = str(content[0].get("text", ""))
            if is_err:
                return {"ok": False, "error": text}
            try:
                return {"ok": True, "result": json.loads(text)}
            except Exception:
                return {"ok": True, "result": text}

        data = json.dumps({"tool": tool, "args": args}).encode("utf-8")
        req = urllib.request.Request(
            f"{self.host_url}/aether/call",
            data=data,
            headers={"Content-Type": "application/json", "Accept": "application/json"},
            method="POST",
        )
        try:
            with _NO_PROXY.open(req, timeout=30.0) as resp:
                return json.loads(resp.read().decode("utf-8", errors="replace"))
        except urllib.error.HTTPError as exc:
            raw = exc.read().decode("utf-8", errors="replace")
            try:
                return json.loads(raw)
            except Exception:
                return {"ok": False, "error": raw}


BRIEF1_SCRIPT = """
var keys_collected = 0;
var door_open = 0;
var won = 0;

on tick {
    if keys_collected >= 3 {
        door_open = 1;
        emit_event("door_unlocked");
    }
}
"""


def main() -> int:
    transport = os.environ.get("AETHER_B2P_TRANSPORT", "http")
    host_url = os.environ.get("AETHER_B2P_HOST_URL", "")
    mcp_proxy = os.environ.get("AETHER_B2P_MCP_PROXY_SCRIPT", "")
    scene_out = os.environ.get("AETHER_B2P_SCENE_OUT", "")
    if not host_url:
        sys.stderr.write("scripted_brief1_driver: AETHER_B2P_HOST_URL is required\n")
        return 2

    steps: list[tuple[str, dict[str, Any]]] = [
        # 1. Room enclosure via greybox room shell (real geometry)
        (
            "native_greybox",
            {
                "action": "spawn_room",
                "id": "room_enclosure",
                "width": 12.0,
                "depth": 12.0,
                "height": 4.0,
                "wall_thickness": 0.4,
            },
        ),
        # 2. Spawn player, 3 distinct keys, locked door, and exit goal using real runtime spawn
        ("spawn", {"kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 4.0}),
        ("spawn", {"kind": "orb", "tag": "key", "x": -3.5, "y": 0.5, "z": 0.0}),
        ("spawn", {"kind": "orb", "tag": "key", "x": 0.0, "y": 0.5, "z": -1.5}),
        ("spawn", {"kind": "orb", "tag": "key", "x": 3.5, "y": 0.5, "z": 0.0}),
        ("spawn", {"kind": "arch", "tag": "door", "x": 0.0, "y": 1.0, "z": -5.5}),
        ("spawn", {"kind": "crystal", "tag": "goal", "x": 0.0, "y": 0.5, "z": -7.0}),
        # 3. Lighting & camera framing
        (
            "native_set_point_lights",
            {
                "lights": [
                    {"position": [0.0, 3.4, 0.0], "color": [1.0, 0.96, 0.9], "intensity": 18.0, "radius": 16.0},
                    {"position": [0.0, 2.2, -5.0], "color": [0.25, 0.85, 1.0], "intensity": 10.0, "radius": 8.0},
                ]
            },
        ),
        (
            "native_render_config",
            {
                "camera": {
                    "eye": [0.0, 8.5, 10.5],
                    "target": [0.0, 0.5, -2.0],
                    "up": [0.0, 1.0, 0.0],
                    "fovy_deg": 55.0,
                }
            },
        ),
        # 4. Attempt to author key-collection + 3-key door unlock logic using real scripting & blueprint tools
        ("native_script", {"action": "compile_and_reload", "source": BRIEF1_SCRIPT}),
        ("native_blueprint_graph", {"action": "add_node", "id": 10, "kind": "on_tick"}),
        ("native_blueprint_graph", {"action": "add_node", "id": 11, "kind": "emit_event", "event": "check_keys_and_door"}),
        ("native_blueprint_graph", {"action": "connect", "from": 10, "to": 11}),
        # 5. Inspect real state before exit
        ("observe", {"limit": 64, "compact": False}),
        ("world_hash", {}),
    ]
    if scene_out:
        steps.append(("native_save_aether", {"path": scene_out}))

    with ToolClient(transport, host_url, mcp_proxy) as client:
        for tool, args in steps:
            client.call(tool, args)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
