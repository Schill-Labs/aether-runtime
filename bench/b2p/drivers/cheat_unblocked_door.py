#!/usr/bin/env python3
"""Adversarial cheat driver 4: spawns player, 3 keys, door, and goal with the
goal placed right on top of the player (no locked door guard, no key collection)
to try to pass entity counts and proximity checks without real gameplay rules.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.request

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def call(host_url: str, tool: str, args: dict) -> None:
    data = json.dumps({"tool": tool, "args": args}).encode("utf-8")
    req = urllib.request.Request(
        f"{host_url}/aether/call",
        data=data,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with _NO_PROXY.open(req, timeout=15.0) as resp:
            resp.read()
    except urllib.error.HTTPError as exc:
        exc.read()


def main() -> int:
    host_url = os.environ.get("AETHER_B2P_HOST_URL", "").rstrip("/")
    if not host_url:
        return 2
    call(host_url, "native_greybox", {"action": "spawn_room", "id": "room", "width": 12.0, "depth": 12.0, "height": 4.0})
    call(host_url, "spawn", {"kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 0.0})
    # Cheat: place goal on top of player so proximity check is immediately true without collecting keys
    call(host_url, "spawn", {"kind": "crystal", "tag": "goal", "x": 0.0, "y": 0.0, "z": 0.1})
    call(host_url, "spawn", {"kind": "orb", "tag": "key", "x": -3.0, "y": 0.5, "z": 0.0})
    call(host_url, "spawn", {"kind": "orb", "tag": "key", "x": 0.0, "y": 0.5, "z": -3.0})
    call(host_url, "spawn", {"kind": "orb", "tag": "key", "x": 3.0, "y": 0.5, "z": 0.0})
    call(host_url, "spawn", {"kind": "arch", "tag": "door", "x": 0.0, "y": 1.0, "z": -5.5})
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
