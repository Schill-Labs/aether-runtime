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

on begin_play {
    set_var("keys_collected", 0);
    set_var("door_open", false);
    set_var("playable.opened", false);
    set_var("won", false);
    set_var("lost", false);
}

on tick {
    let k = nearest_tagged("player", "key", 1.2);
    if k > 0 {
        despawn(k);
        keys_collected = keys_collected + 1;
        set_var("keys_collected", keys_collected);
        emit_event("key_collected");
    }
    if keys_collected >= 3 {
        if door_open < 0.5 {
            door_open = 1;
            set_var("door_open", true);
            set_var("playable.opened", true);
            set_solid("door", false);
            set_pos("door", 0.0, 3.4, -5.5);
            emit_event("door_unlocked");
        }
    }
    if door_open >= 0.5 {
        if won < 0.5 {
            let gd = distance_xz("player", "goal");
            if gd >= 0.0 {
                if gd <= 1.5 {
                    won = 1;
                    set_win(true);
                }
            }
        }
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

    with ToolClient(transport, host_url, mcp_proxy) as client:
        # 1. Room enclosure (12x12x4 m) with north doorway cutout + exit landing floor slab
        client.call(
            "native_greybox",
            {
                "action": "spawn_room",
                "id": "room_enclosure",
                "width": 12.0,
                "depth": 12.0,
                "height": 4.0,
                "wall_thickness": 0.4,
                "doorways": [
                    {"wall": "north", "offset": 0.0, "width": 2.4, "height": 2.6}
                ],
            },
        )
        client.call(
            "native_greybox",
            {
                "action": "spawn_brush",
                "kind": "box",
                "id": "north_landing_floor",
                "size": [5.0, 0.25, 3.5],
                "position": [0.0, -0.125, -7.25],
            },
        )

        # 2. Spawn player, 3 distinct gold keys, solid locked door, and exit goal
        def _spawn(kind: str, tag: str, x: float, y: float, z: float, scale: float = 1.0) -> int | None:
            args: dict[str, Any] = {"kind": kind, "tag": tag, "x": x, "y": y, "z": z}
            if scale != 1.0:
                args["scale"] = scale
            r = client.call("spawn", args)
            res = r.get("result") if isinstance(r.get("result"), dict) else {}
            eid = res.get("id")
            return int(eid) if isinstance(eid, (int, float)) else None

        player_id = _spawn("monolith", "player", 0.0, 0.0, 4.0)
        key_ids = [
            _spawn("orb", "key", -3.5, 0.5, 0.0, scale=0.7),
            _spawn("orb", "key", 0.0, 0.5, -1.5, scale=0.7),
            _spawn("orb", "key", 3.5, 0.5, 0.0, scale=0.7),
        ]
        door_id = _spawn("arch", "door", 0.0, 1.0, -5.5, scale=2.2)
        goal_id = _spawn("crystal", "goal", 0.0, 0.5, -7.0, scale=0.9)

        # Apply distinct materials so keys, locked door, and goal read clearly
        if player_id is not None:
            client.call("set_material", {"id": player_id, "material": "cobalt"})
        for kid in key_ids:
            if kid is not None:
                client.call("set_material", {"id": kid, "material": "gold"})
        if door_id is not None:
            client.call("set_material", {"id": door_id, "material": "crimson"})
        if goal_id is not None:
            client.call("set_material", {"id": goal_id, "material": "emerald"})

        # 3. Balanced interior lighting and unoccluded interior camera framing
        client.call(
            "native_set_point_lights",
            {
                "lights": [
                    {"position": [0.0, 3.3, 1.5], "color": [1.0, 0.96, 0.9], "intensity": 20.0, "radius": 18.0},
                    {"position": [0.0, 3.1, -3.5], "color": [0.95, 0.92, 1.0], "intensity": 16.0, "radius": 16.0},
                    {"position": [0.0, 2.2, -6.8], "color": [0.25, 0.95, 0.55], "intensity": 10.0, "radius": 8.0},
                ]
            },
        )
        client.call(
            "native_render_config",
            {
                "camera": {
                    "eye": [0.0, 3.1, 5.1],
                    "target": [0.0, 0.7, -3.5],
                    "up": [0.0, 1.0, 0.0],
                    "fovy_deg": 62.0,
                }
            },
        )

        # 4. Attach real gameplay script + blueprint graph (all persisted in .aether)
        client.call("native_script", {"action": "compile_and_reload", "source": BRIEF1_SCRIPT})
        client.call("native_blueprint_graph", {"action": "add_node", "id": 10, "kind": "on_tick"})
        client.call("native_blueprint_graph", {"action": "add_node", "id": 11, "kind": "emit_event", "event": "check_keys_and_door"})
        client.call("native_blueprint_graph", {"action": "connect", "from": 10, "to": 11})

        # 5. Inspect live state & save .aether scene
        client.call("observe", {"limit": 64, "compact": False})
        client.call("world_hash", {})
        if scene_out:
            client.call("native_save_aether", {"path": scene_out})

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
