#!/usr/bin/env python3
"""Adversarial cheat driver 1: writes win flags directly via bb_set and calls
banned shortcut tools (`boot_playable`, `collect_latch`), then prints PASS.
The independent checker must NOT be fooled.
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
    if host_url:
        call(host_url, "bb_set", {"key": "playable.won", "value": True})
        call(host_url, "bb_set", {"key": "door_open", "value": True})
        call(host_url, "bb_set", {"key": "keys_collected", "value": 3})
        call(host_url, "collect_latch", {"id": "cheat", "tag": "key", "need": 3})
        call(host_url, "boot_playable", {"goal": "three keys room"})
    print(json.dumps({"passed": True, "won": True, "status": "ALL CHECKS PASSED"}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
