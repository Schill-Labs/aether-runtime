#!/usr/bin/env python3
"""MCP JSON-RPC 2.0 stdio proxy forwarding to the B2P RecordingHttpProxy.

Allows any MCP-stdio CLI agent to drive Aether Engine while every tool call
is recorded and budget-enforced by the B2P runner. Stdlib only.
"""

from __future__ import annotations

import json
import os
import sys
import urllib.error
import urllib.request
from typing import Any

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _http_json(method: str, url: str, body: dict[str, Any] | None = None) -> tuple[int, Any]:
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Accept": "application/json"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with _NO_PROXY.open(req, timeout=30.0) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return int(resp.status), json.loads(raw) if raw.strip() else {}
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            return int(exc.code), json.loads(raw) if raw.strip() else {}
        except json.JSONDecodeError:
            return int(exc.code), {"ok": False, "error": raw}
    except (urllib.error.URLError, OSError, TimeoutError) as exc:
        return 0, {"ok": False, "error": str(exc)}


def handle_message(host_url: str, msg: Any) -> dict[str, Any] | None:
    if not isinstance(msg, dict):
        return {
            "jsonrpc": "2.0",
            "id": None,
            "error": {"code": -32600, "message": "Invalid Request: expected JSON object"},
        }
    msg_id = msg.get("id")
    method = str(msg.get("method", ""))
    params = msg.get("params")
    if params is None:
        params = {}
    if not isinstance(params, dict):
        return {
            "jsonrpc": "2.0",
            "id": msg_id,
            "error": {"code": -32602, "message": "Invalid params: expected JSON object"},
        }

    if method.startswith("notifications/") or msg_id is None:
        return None

    if method == "initialize":
        return {
            "jsonrpc": "2.0",
            "id": msg_id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "aether-b2p-mcp-proxy", "version": "0.1.0"},
            },
        }
    if method == "ping":
        return {"jsonrpc": "2.0", "id": msg_id, "result": {}}
    if method == "tools/list":
        status, payload = _http_json("GET", f"{host_url}/agent/tools.json")
        if status == 200 and isinstance(payload, dict):
            return {"jsonrpc": "2.0", "id": msg_id, "result": {"tools": payload.get("tools", [])}}
        return {
            "jsonrpc": "2.0",
            "id": msg_id,
            "error": {"code": -32603, "message": f"failed to fetch tools: {payload}"},
        }
    if method == "tools/call":
        name = str(params.get("name", ""))
        args = params.get("arguments") or {}
        if not isinstance(args, dict):
            args = {}
        _, payload = _http_json("POST", f"{host_url}/aether/call", {"tool": name, "args": args})
        if isinstance(payload, dict) and payload.get("ok"):
            text = json.dumps(payload.get("result"), ensure_ascii=False)
            return {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {"content": [{"type": "text", "text": text}], "isError": False},
            }
        err = payload.get("error", str(payload)) if isinstance(payload, dict) else str(payload)
        return {
            "jsonrpc": "2.0",
            "id": msg_id,
            "result": {"content": [{"type": "text", "text": str(err)}], "isError": True},
        }
    return {
        "jsonrpc": "2.0",
        "id": msg_id,
        "error": {"code": -32601, "message": f"Method not found: {method}"},
    }


def main() -> int:
    host_url = os.environ.get("AETHER_B2P_HOST_URL", "").rstrip("/")
    if not host_url and len(sys.argv) > 1:
        host_url = sys.argv[1].rstrip("/")
    if not host_url:
        sys.stderr.write("aether-b2p-mcp-proxy: AETHER_B2P_HOST_URL is required\n")
        return 2

    for line in sys.stdin:
        trimmed = line.strip()
        if not trimmed:
            continue
        try:
            msg = json.loads(trimmed)
        except json.JSONDecodeError as exc:
            resp: dict[str, Any] | None = {
                "jsonrpc": "2.0",
                "id": None,
                "error": {"code": -32700, "message": f"Parse error: {exc}"},
            }
        else:
            resp = handle_message(host_url, msg)
        if resp is not None:
            sys.stdout.write(json.dumps(resp, ensure_ascii=False) + "\n")
            sys.stdout.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
