"""Local HTTP/1.1 BYOK contract mock servers, Forge3D stub, and Stripe webhook signer."""

from __future__ import annotations

import hashlib
import hmac
import json
import math
import re
import struct
import threading
import time
import urllib.parse
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

try:
    from ..fixtures.generators import (
        build_minimal_glb_bytes,
        build_minimal_hdr_bytes,
        build_minimal_rgba_png_bytes,
        build_minimal_wav_bytes as _gen_minimal_wav_bytes,
        create_mock_forge3d_dir,
    )
except ImportError:
    from fixtures.generators import (
        build_minimal_glb_bytes,
        build_minimal_hdr_bytes,
        build_minimal_rgba_png_bytes,
        build_minimal_wav_bytes as _gen_minimal_wav_bytes,
        create_mock_forge3d_dir,
    )

HTTP_BYOK_PROVIDERS: tuple[str, ...] = (
    "openai_codex",
    "anthropic_claude",
    "google_gemini",
    "local_ollama",
    "meshy",
    "tripo",
    "rodin",
    "elevenlabs",
    "skybox",
)

PROVIDER_PREFIXES: dict[str, str] = {
    "openai_codex": "/openai/v1",
    "anthropic_claude": "/anthropic/v1",
    "google_gemini": "/gemini/v1beta",
    "local_ollama": "/ollama/v1",
    "meshy": "/meshy/v2",
    "tripo": "/tripo/v2/openapi",
    "rodin": "/rodin/v2",
    "elevenlabs": "/elevenlabs/v1",
    "skybox": "/skybox/v1",
}

LOCAL_SERVICE_PREFIXES: dict[str, str] = {
    "comfyui_local": "/comfyui",
    "forge3d_local": "/forge3d",
}


def build_minimal_wav_bytes(sample_rate: int = 22050, channels: int = 1, frames: int = 128) -> bytes:
    """Create a valid 44-byte-header PCM16 RIFF/WAVE payload."""
    bits = 16
    block_align = channels * (bits // 8)
    byte_rate = sample_rate * block_align
    data_len = frames * block_align
    header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF",
        36 + data_len,
        b"WAVE",
        b"fmt ",
        16,
        1,
        channels,
        sample_rate,
        byte_rate,
        block_align,
        bits,
        b"data",
        data_len,
    )
    samples = bytearray()
    for i in range(frames):
        val = int(12000 * math.sin(2.0 * math.pi * 440.0 * i / sample_rate))
        for _ in range(channels):
            samples.extend(struct.pack("<h", val))
    return header + bytes(samples)


def sign_stripe_webhook(
    payload_bytes: bytes | str,
    secret: str,
    timestamp: int | None = None,
) -> str:
    """Sign a Stripe webhook payload returning ``t=<ts>,v1=<hex_hmac_sha256>``."""
    ts = int(time.time()) if timestamp is None else int(timestamp)
    raw = payload_bytes.encode("utf-8") if isinstance(payload_bytes, str) else payload_bytes
    signed = f"{ts}.".encode("utf-8") + raw
    digest = hmac.new(secret.encode("utf-8"), signed, hashlib.sha256).hexdigest()
    return f"t={ts},v1={digest}"


@dataclass(frozen=True)
class RecordedRequest:
    """Captured HTTP request received by ``MockByokServer``."""

    provider: str
    method: str
    path: str
    query: dict[str, list[str]]
    headers: dict[str, str]
    body_bytes: bytes
    body_json: Any


@dataclass
class FaultSpec:
    """Fault injection configuration for a mock provider."""

    status: int | None = None
    body: Any = None
    invalid_json: bool = False
    delay_s: float = 0.0
    content_type: str = "application/json"


class _MockHttpServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True

    def handle_error(self, request: Any, client_address: Any) -> None:
        return


class MockByokServer:
    """Local multi-provider HTTP/1.1 mock server for all 9 HTTP BYOK providers."""

    def __init__(self, host: str = "127.0.0.1", port: int = 0) -> None:
        self.host = host
        self._requested_port = port
        self.port: int = 0
        self._lock = threading.Lock()
        self._stop_event = threading.Event()
        self._requests: list[RecordedRequest] = []
        self._faults: dict[str, FaultSpec] = {}
        self._elevenlabs_json_mode = False
        self._comfy_seq = 0
        self._comfy_prompts: dict[str, dict[str, Any]] = {}
        self._forge_seq = 0
        self._forge_jobs: dict[str, dict[str, Any]] = {}
        self._forge_api_key: str | None = None
        self._server: _MockHttpServer | None = None
        self._thread: threading.Thread | None = None

    def start(self) -> MockByokServer:
        parent = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:
                return

            def do_GET(self) -> None:
                self._dispatch("GET")

            def do_POST(self) -> None:
                self._dispatch("POST")

            def do_PUT(self) -> None:
                self._dispatch("PUT")

            def do_DELETE(self) -> None:
                self._dispatch("DELETE")

            def _dispatch(self, method: str) -> None:
                parsed = urllib.parse.urlparse(self.path)
                raw_path = parsed.path
                query = urllib.parse.parse_qs(parsed.query)
                content_len = int(self.headers.get("Content-Length") or "0")
                body_bytes = self.rfile.read(content_len) if content_len > 0 else b""
                headers_lower = {k.lower(): v for k, v in self.headers.items()}
                body_json: Any = None
                if body_bytes:
                    try:
                        body_json = json.loads(body_bytes.decode("utf-8"))
                    except (UnicodeDecodeError, json.JSONDecodeError):
                        body_json = None

                provider, subpath = parent._resolve_provider(raw_path)
                rec = RecordedRequest(
                    provider=provider,
                    method=method,
                    path=raw_path,
                    query=query,
                    headers=headers_lower,
                    body_bytes=body_bytes,
                    body_json=body_json,
                )
                with parent._lock:
                    parent._requests.append(rec)
                    fault = parent._faults.get(provider)

                if fault is not None and fault.delay_s > 0.0:
                    if parent._stop_event.wait(fault.delay_s):
                        return

                if fault is not None and (fault.invalid_json or fault.status is not None or fault.body is not None):
                    status = fault.status if fault.status is not None else 200
                    if fault.invalid_json:
                        self._send(status, b"{not-valid-json", "application/json")
                        return
                    if isinstance(fault.body, bytes):
                        self._send(status, fault.body, fault.content_type)
                        return
                    if isinstance(fault.body, str):
                        self._send(status, fault.body.encode("utf-8"), fault.content_type)
                        return
                    payload = fault.body if fault.body is not None else {"error": f"injected fault {status}"}
                    self._send_json(status, payload)
                    return

                status, content_type, resp_bytes = parent._handle_provider(
                    provider, method, subpath, query, headers_lower, body_bytes, body_json
                )
                self._send(status, resp_bytes, content_type)

            def _send_json(self, status: int, obj: Any) -> None:
                self._send(status, json.dumps(obj).encode("utf-8"), "application/json")

            def _send(self, status: int, body: bytes, content_type: str) -> None:
                try:
                    self.send_response(status)
                    self.send_header("Content-Type", content_type)
                    self.send_header("Content-Length", str(len(body)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(body)
                except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, OSError):
                    return

        self._stop_event.clear()
        self._server = _MockHttpServer((self.host, self._requested_port), Handler)
        self.port = int(self._server.server_address[1])
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()
        return self

    def close(self) -> None:
        self._stop_event.set()
        if self._server is not None:
            self._server.shutdown()
            self._server.server_close()
            self._server = None
        if self._thread is not None and self._thread.is_alive():
            self._thread.join(timeout=2.0)
            self._thread = None

    def __enter__(self) -> MockByokServer:
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    def endpoint_for(self, provider: str) -> str:
        prefix = PROVIDER_PREFIXES.get(provider) or LOCAL_SERVICE_PREFIXES.get(provider)
        if prefix is None:
            raise KeyError(f"Unknown HTTP BYOK provider '{provider}'")
        return f"http://{self.host}:{self.port}{prefix}"

    def set_forge3d_api_key(self, api_key: str | None) -> None:
        with self._lock:
            self._forge_api_key = api_key

    def set_fault(
        self,
        provider: str,
        *,
        status: int | None = None,
        body: Any = None,
        invalid_json: bool = False,
        delay_s: float = 0.0,
        content_type: str = "application/json",
    ) -> None:
        with self._lock:
            self._faults[provider] = FaultSpec(
                status=status,
                body=body,
                invalid_json=invalid_json,
                delay_s=delay_s,
                content_type=content_type,
            )

    def clear_faults(self) -> None:
        with self._lock:
            self._faults.clear()

    def set_elevenlabs_json_mode(self, enabled: bool) -> None:
        with self._lock:
            self._elevenlabs_json_mode = enabled

    def requests_for(self, provider: str | None = None) -> list[RecordedRequest]:
        with self._lock:
            if provider is None:
                return list(self._requests)
            return [r for r in self._requests if r.provider == provider]

    def clear_requests(self) -> None:
        with self._lock:
            self._requests.clear()

    @staticmethod
    def _resolve_provider(raw_path: str) -> tuple[str, str]:
        for provider, prefix in PROVIDER_PREFIXES.items():
            if raw_path == prefix or raw_path.startswith(prefix + "/"):
                sub = raw_path[len(prefix) :] or "/"
                return provider, sub
        for provider, prefix in LOCAL_SERVICE_PREFIXES.items():
            if raw_path == prefix or raw_path.startswith(prefix + "/"):
                sub = raw_path[len(prefix) :] or "/"
                return provider, sub
        return "unknown", raw_path

    @staticmethod
    def _extract_multipart_field(body_bytes: bytes, field_name: str) -> str | None:
        pat = re.compile(rf'name="{re.escape(field_name)}"\r\n\r\n([^\r\n]*)'.encode("utf-8"))
        m = pat.search(body_bytes)
        if m:
            return m.group(1).decode("utf-8", errors="replace").strip()
        return None

    @staticmethod
    def _extract_multipart_filename(body_bytes: bytes) -> str | None:
        m = re.search(rb'filename="([^"]+)"', body_bytes)
        if m:
            return Path(m.group(1).decode("utf-8", errors="replace")).name
        return None

    def _handle_comfyui(
        self,
        method: str,
        subpath: str,
        query: dict[str, list[str]],
        body_bytes: bytes,
        body_json: Any,
    ) -> tuple[int, str, bytes]:
        if method == "GET" and subpath == "/system_stats":
            return self._json(
                200,
                {
                    "system": {"os": "nt", "python_version": "3.12.10", "embedded_python": False},
                    "devices": [
                        {
                            "name": "cuda:0 Mock RTX 4090",
                            "type": "cuda",
                            "index": 0,
                            "vram_total": 25769803776,
                            "vram_free": 20000000000,
                        }
                    ],
                },
            )
        if method == "POST" and subpath == "/upload/image":
            fname = self._extract_multipart_filename(body_bytes) or "mock_input.png"
            return self._json(200, {"name": fname, "subfolder": "", "type": "input"})
        if method == "POST" and subpath == "/prompt":
            with self._lock:
                self._comfy_seq += 1
                num = self._comfy_seq
                prompt_id = f"comfy_prompt_{num:03d}"
                prompt_graph = body_json.get("prompt", {}) if isinstance(body_json, dict) else {}
                record = {
                    "prompt": [num, prompt_id, prompt_graph, {}, []],
                    "outputs": {
                        "9": {
                            "images": [
                                {"filename": f"{prompt_id}_albedo.png", "subfolder": "", "type": "output"},
                                {"filename": f"{prompt_id}_normal.png", "subfolder": "", "type": "output"},
                                {"filename": f"{prompt_id}_roughness.png", "subfolder": "", "type": "output"},
                            ]
                        }
                    },
                    "status": {"status_str": "success", "completed": True, "messages": []},
                }
                self._comfy_prompts[prompt_id] = record
            return self._json(200, {"prompt_id": prompt_id, "number": num, "node_errors": {}})
        if method == "GET" and subpath == "/queue":
            return self._json(200, {"queue_running": [], "queue_pending": []})
        if method == "GET" and subpath == "/history":
            with self._lock:
                return self._json(200, dict(self._comfy_prompts))
        if method == "GET" and subpath.startswith("/history/"):
            pid = subpath[len("/history/") :]
            with self._lock:
                rec = self._comfy_prompts.get(pid)
            if rec is None:
                return self._json(200, {})
            return self._json(200, {pid: rec})
        if method == "GET" and subpath == "/view":
            fname = (query.get("filename") or ["output.png"])[0]
            if "/" in fname or "\\" in fname or ".." in fname:
                return self._json(400, {"error": "invalid filename"})
            return 200, "image/png", build_minimal_rgba_png_bytes()
        if method == "POST" and subpath in ("/interrupt", "/free"):
            return self._json(200, {"ok": True})
        return self._json(404, {"error": "not_found", "provider": "comfyui_local", "method": method, "subpath": subpath})

    def _handle_forge3d(
        self,
        method: str,
        subpath: str,
        query: dict[str, list[str]],
        headers: dict[str, str],
        body_bytes: bytes,
        body_json: Any,
    ) -> tuple[int, str, bytes]:
        if method == "GET" and subpath == "/api/health":
            with self._lock:
                q_len = 0
            return self._json(
                200,
                {
                    "ok": True,
                    "engine": {"version": "0.1.0-mock", "gpu": "Mock RTX 4090", "vram_total_gb": 24.0},
                    "blender": "blender-5.2",
                    "queue": q_len,
                },
            )
        if method == "GET" and subpath == "/api/presets":
            return self._json(
                200,
                {
                    "default": "game",
                    "presets": [
                        {"key": "mobile", "label": "Mobile", "description": "Low poly", "triangles": 5000, "texture": 1024, "lods": 2},
                        {"key": "game", "label": "Game", "description": "Standard game asset", "triangles": 25000, "texture": 2048, "lods": 3},
                        {"key": "hero", "label": "Hero", "description": "High detail", "triangles": 100000, "texture": 4096, "lods": 4},
                        {"key": "raw", "label": "Raw", "description": "Unprocessed", "triangles": 0, "texture": 0, "lods": 0},
                    ],
                },
            )

        if subpath.startswith("/api/jobs"):
            with self._lock:
                req_key = self._forge_api_key
            if req_key and headers.get("x-api-key") != req_key:
                return self._json(401, {"detail": "Invalid or missing X-API-Key"})

        if method == "POST" and subpath == "/api/jobs":
            name = (
                (body_json.get("name") if isinstance(body_json, dict) else None)
                or self._extract_multipart_field(body_bytes, "name")
                or "asset"
            )
            preset = (
                (body_json.get("preset") if isinstance(body_json, dict) else None)
                or self._extract_multipart_field(body_bytes, "preset")
                or "game"
            )
            safe_name = re.sub(r"[^A-Za-z0-9_.-]", "_", str(name)) or "asset"
            with self._lock:
                self._forge_seq += 1
                job_id = f"{self._forge_seq:012x}"
                job = {
                    "id": job_id,
                    "status": "done",
                    "stage": "complete",
                    "name": safe_name,
                    "preset": preset,
                    "queue_position": 0,
                    "report": {"triangles": 1200, "lods": 3, "preset": preset},
                    "files": [
                        f"{safe_name}.glb",
                        f"{safe_name}_LOD0.glb",
                        f"{safe_name}_lods.fbx",
                        "report.json",
                        "input.png",
                    ],
                }
                self._forge_jobs[job_id] = job
            return self._json(201, job)

        if method == "GET" and subpath == "/api/jobs":
            limit_raw = (query.get("limit") or ["50"])[0]
            limit = max(1, min(200, int(limit_raw))) if limit_raw.isdigit() else 50
            with self._lock:
                jobs = list(self._forge_jobs.values())[:limit]
            return self._json(200, {"jobs": jobs})

        m_file = re.fullmatch(r"/api/jobs/([A-Za-z0-9_-]+)/files/([A-Za-z0-9_.-]+)", subpath)
        if method == "GET" and m_file:
            job_id, filename = m_file.group(1), m_file.group(2)
            with self._lock:
                job = self._forge_jobs.get(job_id)
            if job is None:
                return self._json(404, {"detail": "Job not found"})
            if not re.fullmatch(r"[A-Za-z0-9_.-]+\.(glb|fbx|png|json)", filename):
                return self._json(400, {"detail": "Unsupported file type"})
            if filename.endswith(".glb"):
                return 200, "model/gltf-binary", build_minimal_glb_bytes()
            if filename.endswith(".png"):
                return 200, "image/png", build_minimal_rgba_png_bytes()
            if filename.endswith(".json"):
                return self._json(200, {"ok": True, "job_id": job_id, "report": job["report"]})
            if filename.endswith(".fbx"):
                return 200, "application/octet-stream", b"Kaydara FBX binary  \x00\x1a\x00"

        m_job = re.fullmatch(r"/api/jobs/([A-Za-z0-9_-]+)", subpath)
        if m_job:
            job_id = m_job.group(1)
            if method == "GET":
                with self._lock:
                    job = self._forge_jobs.get(job_id)
                if job is None:
                    return self._json(404, {"detail": "Job not found"})
                return self._json(200, job)
            if method == "DELETE":
                with self._lock:
                    existed = self._forge_jobs.pop(job_id, None) is not None
                if not existed:
                    return self._json(409, {"detail": "Job not found"})
                return self._json(200, {"deleted": job_id})

        return self._json(404, {"error": "not_found", "provider": "forge3d_local", "method": method, "subpath": subpath})

    def _handle_provider(
        self,
        provider: str,
        method: str,
        subpath: str,
        query: dict[str, list[str]],
        headers: dict[str, str],
        body_bytes: bytes,
        body_json: Any,
    ) -> tuple[int, str, bytes]:
        if provider == "comfyui_local":
            return self._handle_comfyui(method, subpath, query, body_bytes, body_json)
        if provider == "forge3d_local":
            return self._handle_forge3d(method, subpath, query, headers, body_bytes, body_json)
        if provider == "openai_codex":
            if method == "GET" and subpath == "/models":
                return self._json(200, {"object": "list", "data": [{"id": "gpt-5.2-codex"}, {"id": "gpt-5"}]})
            if method == "POST" and subpath == "/chat/completions":
                plan = {
                    "reply": "Mock OpenAI agent plan ready",
                    "tool_calls": [{"tool": "observe", "args": {"compact": True}}],
                }
                return self._json(
                    200,
                    {
                        "id": "chatcmpl-mock-001",
                        "object": "chat.completion",
                        "choices": [{"index": 0, "message": {"role": "assistant", "content": json.dumps(plan)}}],
                    },
                )

        elif provider == "local_ollama":
            if method == "GET" and subpath == "/models":
                return self._json(200, {"object": "list", "data": [{"id": "qwen2.5-coder:14b"}]})
            if method == "POST" and subpath == "/chat/completions":
                plan = {
                    "reply": "Mock Ollama local plan ready",
                    "tool_calls": [{"tool": "observe", "args": {"compact": True}}],
                }
                return self._json(
                    200,
                    {
                        "id": "chatcmpl-ollama-001",
                        "choices": [{"index": 0, "message": {"role": "assistant", "content": json.dumps(plan)}}],
                    },
                )

        elif provider == "anthropic_claude":
            if method == "GET" and subpath == "/models":
                return self._json(200, {"data": [{"id": "claude-sonnet-4-5"}]})
            if method == "POST" and subpath == "/messages":
                plan = {
                    "reply": "Mock Anthropic Claude plan ready",
                    "tool_calls": [{"tool": "observe", "args": {"compact": True}}],
                }
                return self._json(
                    200,
                    {
                        "id": "msg-mock-001",
                        "type": "message",
                        "content": [{"type": "text", "text": json.dumps(plan)}],
                    },
                )

        elif provider == "google_gemini":
            if method == "GET" and subpath == "/models":
                return self._json(200, {"models": [{"name": "models/gemini-2.5-pro"}]})
            if method == "POST" and subpath.startswith("/models/") and subpath.endswith(":generateContent"):
                plan = {
                    "reply": "Mock Google Gemini plan ready",
                    "tool_calls": [{"tool": "observe", "args": {"compact": True}}],
                }
                return self._json(
                    200,
                    {
                        "candidates": [
                            {"content": {"parts": [{"text": json.dumps(plan)}]}}
                        ]
                    },
                )

        elif provider == "meshy":
            if method == "GET" and subpath == "/text-to-3d":
                return self._json(200, {"result": []})
            if method == "POST" and subpath in ("/text-to-3d", "/image-to-3d"):
                return self._json(200, {"result": "meshy_task_001"})
            if method == "GET" and (subpath.startswith("/text-to-3d/") or subpath.startswith("/image-to-3d/")):
                task_id = subpath.rsplit("/", 1)[-1]
                return self._json(
                    200,
                    {
                        "id": task_id,
                        "status": "SUCCEEDED",
                        "progress": 100,
                        "model_urls": {"glb": f"{self.endpoint_for('meshy')}/assets/{task_id}.glb"},
                    },
                )
            if method == "GET" and subpath.startswith("/assets/") and subpath.endswith(".glb"):
                asset_id = subpath[len("/assets/") : -4]
                if asset_id and "/" not in asset_id and ".." not in asset_id:
                    return 200, "model/gltf-binary", build_minimal_glb_bytes()

        elif provider == "tripo":
            if method == "GET" and subpath == "/user/balance":
                return self._json(200, {"code": 0, "data": {"balance": 250, "frozen": 0}})
            if method == "POST" and subpath == "/task":
                return self._json(200, {"code": 0, "data": {"task_id": "tripo_task_001"}})
            if method == "GET" and subpath.startswith("/task/"):
                task_id = subpath.rsplit("/", 1)[-1]
                return self._json(
                    200,
                    {
                        "code": 0,
                        "data": {
                            "task_id": task_id,
                            "status": "success",
                            "output": {"model": f"{self.endpoint_for('tripo')}/models/{task_id}.glb"},
                        },
                    },
                )
            if method == "GET" and subpath.startswith("/models/") and subpath.endswith(".glb"):
                model_id = subpath[len("/models/") : -4]
                if model_id and "/" not in model_id and ".." not in model_id:
                    return 200, "model/gltf-binary", build_minimal_glb_bytes()

        elif provider == "rodin":
            if method == "POST" and subpath == "/rodin":
                return self._json(200, {"uuid": "rodin_task_001", "status": "submitted"})
            if subpath == "/status":
                return self._json(200, {"status": "Done", "uuid": "rodin_task_001"})

        elif provider == "elevenlabs":
            if method == "GET" and subpath == "/user/subscription":
                return self._json(200, {"character_count": 120, "character_limit": 10000})
            if method == "POST" and subpath == "/sound-generation":
                with self._lock:
                    json_mode = self._elevenlabs_json_mode
                if json_mode:
                    return self._json(200, {"ok": True, "format": "wav", "duration_seconds": 3.0})
                wav = build_minimal_wav_bytes()
                return 200, "audio/wav", wav

        elif provider == "skybox":
            if method == "POST" and subpath == "/skybox":
                # Must return integer `id` because ai_hub.rs uses Value::to_string()
                return self._json(200, {"id": 98765, "status": "pending"})
            if method == "GET" and subpath.startswith("/imagine/requests/"):
                req_id = subpath.rsplit("/", 1)[-1]
                return self._json(
                    200,
                    {
                        "id": int(req_id) if req_id.isdigit() else 98765,
                        "status": "complete",
                        "file_url": f"{self.endpoint_for('skybox')}/hdr/{req_id}.hdr",
                    },
                )
            if method == "GET" and subpath.startswith("/hdr/") and subpath.endswith(".hdr"):
                hdr_id = subpath[len("/hdr/") : -4]
                if hdr_id and "/" not in hdr_id and ".." not in hdr_id:
                    return 200, "image/vnd.radiance", build_minimal_hdr_bytes()

        return self._json(404, {"error": "not_found", "provider": provider, "method": method, "subpath": subpath})

    @property
    def base_url(self) -> str:
        return f"http://{self.host}:{self.port}"

    @staticmethod
    def _json(status: int, obj: Any) -> tuple[int, str, bytes]:
        return status, "application/json", json.dumps(obj).encode("utf-8")


class MockComfyUiServer(MockByokServer):
    """Standalone root-mounted ComfyUI HTTP mock server (``/system_stats``, ``/upload/image``, ``/prompt``, ``/history/{id}``, ``/view``)."""

    @staticmethod
    def _resolve_provider(raw_path: str) -> tuple[str, str]:
        return "comfyui_local", raw_path

    def endpoint_for(self, provider: str = "comfyui_local") -> str:
        return self.base_url

    def set_fault(  # type: ignore[override]
        self,
        provider: str = "comfyui_local",
        *,
        status: int | None = None,
        body: Any = None,
        invalid_json: bool = False,
        delay_s: float = 0.0,
        content_type: str = "application/json",
    ) -> None:
        super().set_fault(
            provider,
            status=status,
            body=body,
            invalid_json=invalid_json,
            delay_s=delay_s,
            content_type=content_type,
        )


class MockForge3dServer(MockByokServer):
    """Standalone root-mounted Forge3D HTTP mock server (``/api/health``, ``/api/presets``, ``/api/jobs``)."""

    @staticmethod
    def _resolve_provider(raw_path: str) -> tuple[str, str]:
        return "forge3d_local", raw_path

    def endpoint_for(self, provider: str = "forge3d_local") -> str:
        return self.base_url

    def set_fault(  # type: ignore[override]
        self,
        provider: str = "forge3d_local",
        *,
        status: int | None = None,
        body: Any = None,
        invalid_json: bool = False,
        delay_s: float = 0.0,
        content_type: str = "application/json",
    ) -> None:
        super().set_fault(
            provider,
            status=status,
            body=body,
            invalid_json=invalid_json,
            delay_s=delay_s,
            content_type=content_type,
        )
