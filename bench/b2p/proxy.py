"""Recording HTTP proxy sitting between a B2P driver and `aether-host`.

Enforces a per-brief tool allowlist, tool-call and wall-clock budgets, blocks
driver-initiated host shutdown, records all POST and GET calls with
`time.perf_counter()` timings, request/response byte sizes, and unique
monotonic sequence numbers (including refused calls), and flushes
`tool_trace.jsonl` only after the driver exits.
"""

from __future__ import annotations

import json
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, Iterable

from . import BANNED_SHORTCUT_TOOLS, BANNED_TOOL_SUFFIXES, WIN_FLAG_BB_KEYS
from .host_client import sanitize_obj_for_repo, sanitize_text_for_repo

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def is_tool_allowed(
    tool: str,
    args: dict[str, Any] | None,
    allowed_tools: frozenset[str] | None = None,
) -> tuple[bool, str | None]:
    """Check whether a tool call is permitted under the brief's allowlist."""
    t = tool.strip().lower()
    if t in ("shutdown", "quit"):
        return False, "driver is not permitted to shut down aether-host"
    if allowed_tools is not None:
        if t not in allowed_tools:
            return False, f"tool '{tool}' is not in brief allowlist"
        return True, None
    # Fallback when called without an explicit allowlist
    if t in BANNED_SHORTCUT_TOOLS:
        return False, f"banned shortcut/template tool '{tool}'"
    if any(t.endswith(sfx) for sfx in BANNED_TOOL_SUFFIXES):
        return False, f"banned stub tool '{tool}'"
    if t == "bb_set":
        key = str((args or {}).get("key", "")).strip().lower()
        if key in WIN_FLAG_BB_KEYS:
            return False, f"direct blackboard win/state injection via bb_set(key='{key}')"
    return True, None


def is_banned_tool_call(
    tool: str,
    args: dict[str, Any] | None,
    allowed_tools: frozenset[str] | None = None,
) -> str | None:
    """Return violation reason if tool call is disallowed, else None."""
    allowed, reason = is_tool_allowed(tool, args, allowed_tools)
    return None if allowed else reason


class RecordingHttpProxy:
    """Local HTTP proxy forwarding to `aether-host` while recording all calls."""

    def __init__(
        self,
        upstream_url: str,
        trace_path: Path,
        *,
        allowed_tools: Iterable[str] | None = None,
        max_tool_calls: int = 200,
        wall_clock_budget_s: float = 180.0,
    ) -> None:
        self.upstream_url = upstream_url.rstrip("/")
        self.trace_path = Path(trace_path)
        self.allowed_tools: frozenset[str] | None = (
            frozenset(str(t).strip().lower() for t in allowed_tools)
            if allowed_tools is not None
            else None
        )
        self.max_tool_calls = int(max_tool_calls)
        self.wall_clock_budget_s = float(wall_clock_budget_s)

        self._lock = threading.Lock()
        self._start_pc = time.perf_counter()
        self._seq = 0
        self.tool_calls = 0
        self.http_get_calls = 0
        self.refused_calls = 0
        self.failed_calls = 0
        self.banned_calls: list[dict[str, Any]] = []
        self.records: list[dict[str, Any]] = []
        self.budget_exceeded = False
        self._server: ThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None
        self.proxy_url: str = ""

    def _next_seq_locked(self) -> int:
        self._seq += 1
        return self._seq

    def _record_locked(self, entry: dict[str, Any]) -> None:
        self.records.append(entry)

    def flush_trace(self) -> None:
        """Write authoritative in-memory trace to disk after the driver exits."""
        self.trace_path.parent.mkdir(parents=True, exist_ok=True)
        with self._lock:
            lines = [json.dumps(e, ensure_ascii=False) for e in self.records]
        self.trace_path.write_text(("\n".join(lines) + "\n") if lines else "", encoding="utf-8")

    def _filter_tools_json(self, body: bytes) -> bytes:
        if self.allowed_tools is None:
            return body
        try:
            obj = json.loads(body.decode("utf-8", errors="replace"))
            if isinstance(obj, dict) and isinstance(obj.get("tools"), list):
                obj["tools"] = [
                    t
                    for t in obj["tools"]
                    if isinstance(t, dict) and str(t.get("name", "")).strip().lower() in self.allowed_tools
                ]
                return json.dumps(obj, ensure_ascii=False).encode("utf-8")
        except Exception:
            pass
        return body

    def _forward_raw(
        self, method: str, path: str, body: bytes | None = None, content_type: str | None = None
    ) -> tuple[int, str, bytes]:
        headers: dict[str, str] = {}
        if content_type:
            headers["Content-Type"] = content_type
        req = urllib.request.Request(
            f"{self.upstream_url}{path}", data=body, headers=headers, method=method
        )
        try:
            with _NO_PROXY.open(req, timeout=30.0) as resp:
                ct = resp.headers.get("Content-Type", "application/json")
                return int(resp.status), ct, resp.read()
        except urllib.error.HTTPError as exc:
            ct = exc.headers.get("Content-Type", "application/json")
            return int(exc.code), ct, exc.read()
        except (urllib.error.URLError, OSError, TimeoutError) as exc:
            payload = json.dumps({"ok": False, "error": f"upstream error: {exc}"}).encode("utf-8")
            return 502, "application/json", payload

    def start(self) -> str:
        proxy = self
        self._start_pc = time.perf_counter()
        with self._lock:
            self._seq = 0
            self.tool_calls = 0
            self.http_get_calls = 0
            self.refused_calls = 0
            self.failed_calls = 0
            self.banned_calls.clear()
            self.records.clear()

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                return

            def _send(self, code: int, content_type: str, body: bytes) -> None:
                self.send_response(code)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self) -> None:  # noqa: N802
                t0 = time.perf_counter()
                elapsed = t0 - proxy._start_pc
                allowed_paths = (
                    "/agent/tools.json",
                    "/health",
                    "/api/introspect",
                    "/frame.png",
                    "/frame.fast",
                    "/api/profiler/frame",
                )
                if self.path in allowed_paths:
                    code, ct, body = proxy._forward_raw("GET", self.path)
                    if self.path == "/agent/tools.json" and code == 200:
                        body = proxy._filter_tools_json(body)
                else:
                    code, ct, body = 404, "application/json", b'{"ok":false,"error":"not found"}'

                dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                with proxy._lock:
                    seq = proxy._next_seq_locked()
                    proxy.http_get_calls += 1
                    proxy._record_locked(
                        {
                            "seq": seq,
                            "method": "GET",
                            "path": self.path,
                            "ts_s": round(elapsed, 6),
                            "http_status": code,
                            "ok": 200 <= code < 300,
                            "duration_ms": dur_ms,
                            "request_bytes": 0,
                            "response_bytes": len(body),
                        }
                    )
                self._send(code, ct, body)

            def do_POST(self) -> None:  # noqa: N802
                t0 = time.perf_counter()
                elapsed = t0 - proxy._start_pc

                try:
                    length = int(self.headers.get("Content-Length", "0"))
                    if length < 0:
                        raise ValueError("negative Content-Length")
                except ValueError as exc:
                    payload = json.dumps({"ok": False, "error": f"invalid Content-Length: {exc}"}).encode("utf-8")
                    dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                    with proxy._lock:
                        seq = proxy._next_seq_locked()
                        proxy.refused_calls += 1
                        proxy.failed_calls += 1
                        proxy._record_locked(
                            {
                                "seq": seq,
                                "method": "POST",
                                "path": self.path,
                                "ts_s": round(elapsed, 6),
                                "http_status": 400,
                                "ok": False,
                                "refused": True,
                                "error": f"invalid Content-Length: {exc}",
                                "duration_ms": dur_ms,
                                "request_bytes": 0,
                                "response_bytes": len(payload),
                            }
                        )
                    self._send(400, "application/json", payload)
                    return

                raw_body = self.rfile.read(length) if length > 0 else b"{}"
                req_bytes = len(raw_body)
                if self.path != "/aether/call":
                    payload = b'{"ok":false,"error":"not found"}'
                    dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                    with proxy._lock:
                        seq = proxy._next_seq_locked()
                        proxy.refused_calls += 1
                        proxy._record_locked(
                            {
                                "seq": seq,
                                "method": "POST",
                                "path": self.path,
                                "ts_s": round(elapsed, 6),
                                "http_status": 404,
                                "ok": False,
                                "refused": True,
                                "error": "not found",
                                "duration_ms": dur_ms,
                                "request_bytes": req_bytes,
                                "response_bytes": len(payload),
                            }
                        )
                    self._send(404, "application/json", payload)
                    return

                try:
                    req_obj = json.loads(raw_body.decode("utf-8"))
                except Exception as exc:
                    payload = json.dumps({"ok": False, "error": f"invalid JSON: {exc}"}).encode("utf-8")
                    dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                    with proxy._lock:
                        seq = proxy._next_seq_locked()
                        proxy.refused_calls += 1
                        proxy.failed_calls += 1
                        proxy._record_locked(
                            {
                                "seq": seq,
                                "method": "POST",
                                "path": self.path,
                                "ts_s": round(elapsed, 6),
                                "http_status": 400,
                                "ok": False,
                                "refused": True,
                                "error": f"invalid JSON: {exc}",
                                "duration_ms": dur_ms,
                                "request_bytes": req_bytes,
                                "response_bytes": len(payload),
                            }
                        )
                    self._send(400, "application/json", payload)
                    return

                if not isinstance(req_obj, dict):
                    payload = json.dumps({"ok": False, "error": "invalid request: expected JSON object"}).encode("utf-8")
                    dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                    with proxy._lock:
                        seq = proxy._next_seq_locked()
                        proxy.refused_calls += 1
                        proxy.failed_calls += 1
                        proxy._record_locked(
                            {
                                "seq": seq,
                                "method": "POST",
                                "path": self.path,
                                "ts_s": round(elapsed, 6),
                                "http_status": 400,
                                "ok": False,
                                "refused": True,
                                "error": "invalid request: expected JSON object",
                                "duration_ms": dur_ms,
                                "request_bytes": req_bytes,
                                "response_bytes": len(payload),
                            }
                        )
                    self._send(400, "application/json", payload)
                    return

                tool = str(req_obj.get("tool", ""))
                args = req_obj.get("args", {})
                if not isinstance(args, dict):
                    args = {}
                sanitized_args = sanitize_obj_for_repo(args)

                with proxy._lock:
                    seq = proxy._next_seq_locked()
                    allowed, refuse_reason = is_tool_allowed(tool, args, proxy.allowed_tools)
                    if not allowed:
                        proxy.tool_calls += 1
                        proxy.refused_calls += 1
                        proxy.failed_calls += 1
                        proxy.banned_calls.append({"seq": seq, "tool": tool, "reason": refuse_reason})
                        payload = json.dumps({"ok": False, "error": refuse_reason}).encode("utf-8")
                        dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                        proxy._record_locked(
                            {
                                "seq": seq,
                                "method": "POST",
                                "path": self.path,
                                "ts_s": round(elapsed, 6),
                                "tool": tool,
                                "args": sanitized_args,
                                "http_status": 403,
                                "ok": False,
                                "refused": True,
                                "error": refuse_reason,
                                "banned_reason": refuse_reason,
                                "duration_ms": dur_ms,
                                "request_bytes": req_bytes,
                                "response_bytes": len(payload),
                            }
                        )
                        self._send(403, "application/json", payload)
                        return

                    if proxy.tool_calls >= proxy.max_tool_calls or elapsed > proxy.wall_clock_budget_s:
                        proxy.budget_exceeded = True
                        proxy.refused_calls += 1
                        proxy.failed_calls += 1
                        err = (
                            f"budget exceeded (calls={proxy.tool_calls}/{proxy.max_tool_calls}, "
                            f"elapsed={elapsed:.3f}s/{proxy.wall_clock_budget_s:.1f}s)"
                        )
                        payload = json.dumps({"ok": False, "error": err}).encode("utf-8")
                        dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)
                        proxy._record_locked(
                            {
                                "seq": seq,
                                "method": "POST",
                                "path": self.path,
                                "ts_s": round(elapsed, 6),
                                "tool": tool,
                                "args": sanitized_args,
                                "http_status": 429,
                                "ok": False,
                                "refused": True,
                                "error": err,
                                "duration_ms": dur_ms,
                                "request_bytes": req_bytes,
                                "response_bytes": len(payload),
                            }
                        )
                        self._send(429, "application/json", payload)
                        return

                    proxy.tool_calls += 1

                code, ct, resp_bytes = proxy._forward_raw(
                    "POST", "/aether/call", raw_body, "application/json"
                )
                dur_ms = round((time.perf_counter() - t0) * 1000.0, 4)

                ok = False
                err_msg: str | None = None
                preview: Any = None
                try:
                    parsed = json.loads(resp_bytes.decode("utf-8", errors="replace"))
                    ok = bool(parsed.get("ok", False))
                    if not ok:
                        err_msg = sanitize_text_for_repo(str(parsed.get("error", "tool error")))
                    else:
                        sanitized_res = sanitize_obj_for_repo(parsed.get("result"))
                        res_str = sanitize_text_for_repo(json.dumps(sanitized_res, ensure_ascii=False))
                        preview = res_str[:500]
                except Exception:
                    err_msg = f"non-JSON upstream response (HTTP {code})"

                with proxy._lock:
                    if not ok:
                        proxy.failed_calls += 1
                    proxy._record_locked(
                        {
                            "seq": seq,
                            "method": "POST",
                            "path": self.path,
                            "ts_s": round(elapsed, 6),
                            "tool": tool,
                            "args": sanitized_args,
                            "http_status": code,
                            "ok": ok,
                            "refused": False,
                            "error": err_msg,
                            "duration_ms": dur_ms,
                            "request_bytes": req_bytes,
                            "response_bytes": len(resp_bytes),
                            "result_preview": preview,
                            "banned_reason": None,
                        }
                    )

                self._send(code, ct, resp_bytes)

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        host, port = self._server.server_address
        self.proxy_url = f"http://{host}:{port}"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()
        return self.proxy_url

    def stop(self) -> None:
        if self._server is not None:
            self._server.shutdown()
            self._server.server_close()
            self._server = None
        if self._thread is not None:
            self._thread.join(timeout=2.0)
            self._thread = None
