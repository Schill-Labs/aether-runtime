"""Binary discovery, capability probing, and isolated test environments."""

from __future__ import annotations

import base64
import hashlib
import json
import os
import re
import shutil
import socket
import stat
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any, Sequence

BYOK_KEY_ENV_VARS: tuple[str, ...] = (
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "MESHY_API_KEY",
    "TRIPO_API_KEY",
    "RODIN_API_KEY",
    "ELEVENLABS_API_KEY",
    "SKYBOX_API_KEY",
)

STRIPE_ENV_VARS: tuple[str, ...] = (
    "STRIPE_SECRET_KEY",
    "STRIPE_WEBHOOK_SECRET",
    "STRIPE_PRICE_ID",
    "STRIPE_PORTAL_RETURN_URL",
)

BLENDER_ENV_VARS: tuple[str, ...] = (
    "BLENDER_BIN",
    "AETHER_BLENDER",
)

SERVICE_URL_ENV_VARS: tuple[str, ...] = (
    "COMFYUI_URL",
    "OLLAMA_HOST",
    "FORGE3D_API_URL",
    "FORGE3D_API_KEY",
)


def find_engine_root(start: Path | None = None) -> Path:
    """Resolve the AetherEngine ``engine`` root directory."""
    if start is not None:
        p = Path(start).resolve()
        if (p / "Cargo.toml").is_file() and (p / "crates").is_dir():
            return p
        for parent in p.parents:
            if (parent / "Cargo.toml").is_file() and (parent / "crates").is_dir():
                return parent
    here = Path(__file__).resolve()
    for parent in here.parents:
        if (parent / "Cargo.toml").is_file() and (parent / "crates").is_dir():
            return parent
    return Path.cwd().resolve()


def _parse_version_tuple(name: str) -> tuple[int, ...]:
    nums = re.findall(r"\d+", name)
    return tuple(int(n) for n in nums) if nums else (0,)


def _find_windows_kits_tool(exe_name: str) -> Path | None:
    """Search Windows Kits 10 bin/*/x64/<exe_name>, preferring highest SDK version."""
    kits_bin = Path(r"C:\Program Files (x86)\Windows Kits\10\bin")
    if not kits_bin.is_dir():
        return None
    candidates: list[tuple[tuple[int, ...], Path]] = []
    try:
        for child in kits_bin.iterdir():
            if child.is_dir():
                tool = child / "x64" / exe_name
                if tool.is_file():
                    candidates.append((_parse_version_tuple(child.name), tool))
    except OSError:
        return None
    if not candidates:
        return None
    candidates.sort(key=lambda item: item[0], reverse=True)
    return candidates[0][1]


def _find_sdk_tool(exe_name: str) -> Path | None:
    found = shutil.which(exe_name)
    if found:
        return Path(found)
    if exe_name.lower() == "dxc.exe":
        vulkan_sdk = os.environ.get("VULKAN_SDK", "").strip()
        if vulkan_sdk:
            vk_dxc = Path(vulkan_sdk) / "Bin" / "dxc.exe"
            if vk_dxc.is_file():
                return vk_dxc
    return _find_windows_kits_tool(exe_name)


def _find_cargo_binary(target_roots: Sequence[Path], binary_name: str) -> Path | None:
    for root in target_roots:
        for profile in ("release", "debug"):
            candidate = root / profile / binary_name
            if candidate.is_file():
                return candidate
    which_hit = shutil.which(binary_name)
    return Path(which_hit) if which_hit else None


def _find_first_which(names: Sequence[str]) -> Path | None:
    for name in names:
        hit = shutil.which(name)
        if hit:
            return Path(hit)
    return None


def _find_blender() -> Path | None:
    env_bin = os.environ.get("BLENDER_BIN", "").strip()
    if env_bin:
        p = Path(env_bin)
        if p.is_file():
            return p
    which_hit = _find_first_which(("blender.exe", "blender"))
    if which_hit is not None:
        return which_hit
    preferred = Path(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")
    if preferred.is_file():
        return preferred
    foundation_dir = Path(r"C:\Program Files\Blender Foundation")
    if foundation_dir.is_dir():
        candidates: list[tuple[tuple[int, ...], Path]] = []
        try:
            for child in foundation_dir.iterdir():
                if child.is_dir():
                    exe = child / "blender.exe"
                    if exe.is_file():
                        candidates.append((_parse_version_tuple(child.name), exe))
        except OSError:
            return None
        if candidates:
            candidates.sort(key=lambda item: item[0], reverse=True)
            return candidates[0][1]
    return None


def _find_ollama() -> Path | None:
    hit = _find_first_which(("ollama.exe", "ollama"))
    if hit is not None:
        return hit
    localapp = os.environ.get("LOCALAPPDATA", "").strip()
    if localapp:
        candidate = Path(localapp) / "Programs" / "Ollama" / "ollama.exe"
        if candidate.is_file():
            return candidate
    return None


def _find_ffmpeg(engine_root: Path | None = None) -> Path | None:
    hit = _find_first_which(("ffmpeg.exe", "ffmpeg"))
    if hit is not None:
        return hit
    if engine_root is not None:
        for candidate in (
            engine_root.parent / ".tools" / "bin" / "ffmpeg.exe",
            engine_root / ".tools" / "bin" / "ffmpeg.exe",
        ):
            if candidate.is_file():
                return candidate
    localapp = os.environ.get("LOCALAPPDATA", "").strip()
    if localapp:
        winget_root = Path(localapp) / "Microsoft" / "WinGet"
        link = winget_root / "Links" / "ffmpeg.exe"
        if link.is_file():
            return link
        pkgs = winget_root / "Packages"
        if pkgs.is_dir():
            candidates: list[tuple[tuple[int, ...], Path]] = []
            try:
                for pkg_dir in pkgs.glob("Gyan.FFmpeg*"):
                    if not pkg_dir.is_dir():
                        continue
                    for exe in (
                        *pkg_dir.glob("*/bin/ffmpeg.exe"),
                        *pkg_dir.glob("bin/ffmpeg.exe"),
                    ):
                        if exe.is_file():
                            candidates.append((_parse_version_tuple(exe.parent.parent.name), exe))
            except OSError:
                return None
            if candidates:
                candidates.sort(key=lambda item: item[0], reverse=True)
                return candidates[0][1]
    return None


def _find_gltf_validator(engine_root: Path | None = None) -> Path | None:
    names = (
        "gltf_validator.exe",
        "gltf_validator",
        "glTF-Validator.exe",
        "glTF-Validator",
        "gltf-validator.exe",
        "gltf-validator",
    )
    hit = _find_first_which(names)
    if hit is not None:
        return hit
    search_dirs: list[Path] = []
    if engine_root is not None:
        search_dirs.append(engine_root.parent / ".tools" / "bin")
        search_dirs.append(engine_root / ".tools" / "bin")
    localapp = os.environ.get("LOCALAPPDATA", "").strip()
    if localapp:
        search_dirs.append(Path(localapp) / "Microsoft" / "WinGet" / "Links")
    for base in search_dirs:
        if not base.is_dir():
            continue
        for name in names:
            candidate = base / name
            if candidate.is_file():
                return candidate
    return None


def _find_forge3d_dir(engine_root: Path) -> Path | None:
    env_dir = os.environ.get("FORGE3D_HOME", "").strip()
    if env_dir:
        p = Path(env_dir)
        if p.is_dir():
            return p
    for candidate in (
        engine_root.parent.parent / "forge3d",
        engine_root.parent / "forge3d",
        Path(r"C:\Users\mikes\Projects\forge3d"),
    ):
        if candidate.is_dir():
            return candidate
    return None


@dataclass(frozen=True)
class BinaryPaths:
    """Resolved paths to engine binaries and toolchain utilities."""

    engine_root: Path
    cargo_target_dir: Path | None
    aether_host: Path | None
    aether_studio: Path | None
    aether_player: Path | None
    aether_bench: Path | None
    dxc: Path | None
    signtool: Path | None
    node: Path | None
    cargo: Path | None
    powershell: Path | None
    curl: Path | None
    saas_server: Path | None
    aether_cook: Path | None = None
    ffmpeg: Path | None = None
    ollama: Path | None = None
    gltf_validator: Path | None = None
    blender: Path | None = None
    forge3d_dir: Path | None = None
    npm_cmd: Path | None = None
    vo_facs_worker: Path | None = None
    blender_export_script: Path | None = None
    mcp_blender_bridge: Path | None = None

    def to_dict(self) -> dict[str, str | None]:
        out: dict[str, str | None] = {}
        for key, val in asdict(self).items():
            out[key] = str(val) if val is not None else None
        return out


def discover_binaries(engine_root: Path | None = None) -> BinaryPaths:
    """Locate compiled AetherEngine binaries and required external tools."""
    root = find_engine_root(engine_root)
    target_roots: list[Path] = []
    env_target = os.environ.get("CARGO_TARGET_DIR", "").strip()
    if env_target:
        target_roots.append(Path(env_target))
    else:
        parent_target = root.parent / "target"
        if parent_target not in target_roots:
            target_roots.append(parent_target)
        local_target = root / "target"
        if local_target not in target_roots:
            target_roots.append(local_target)

    chosen_target = next((p for p in target_roots if p.is_dir()), target_roots[0] if target_roots else None)

    node_hit = shutil.which("node") or shutil.which("node.exe")
    cargo_hit = shutil.which("cargo") or shutil.which("cargo.exe")
    ps_hit = shutil.which("powershell") or shutil.which("powershell.exe") or shutil.which("pwsh")
    curl_hit = shutil.which("curl.exe") or shutil.which("curl")
    saas_path = root / "saas" / "server.mjs"
    vo_worker = root / "scripts" / "vo_facs_worker.py"
    blender_export = root / "scripts" / "blender_export_headless.py"
    mcp_blender = root / "scripts" / "mcp_blender_bridge.py"

    return BinaryPaths(
        engine_root=root,
        cargo_target_dir=chosen_target,
        aether_host=_find_cargo_binary(target_roots, "aether-host.exe"),
        aether_studio=_find_cargo_binary(target_roots, "aether-studio.exe"),
        aether_player=_find_cargo_binary(target_roots, "aether-player.exe"),
        aether_bench=_find_cargo_binary(target_roots, "aether-bench.exe"),
        dxc=_find_sdk_tool("dxc.exe"),
        signtool=_find_sdk_tool("signtool.exe"),
        node=Path(node_hit) if node_hit else None,
        cargo=Path(cargo_hit) if cargo_hit else None,
        powershell=Path(ps_hit) if ps_hit else None,
        curl=Path(curl_hit) if curl_hit else None,
        saas_server=saas_path if saas_path.is_file() else None,
        aether_cook=_find_cargo_binary(target_roots, "aether-cook.exe"),
        ffmpeg=_find_ffmpeg(root),
        ollama=_find_ollama(),
        gltf_validator=_find_gltf_validator(root),
        blender=_find_blender(),
        forge3d_dir=_find_forge3d_dir(root),
        npm_cmd=_find_first_which(("npm.cmd", "npm")),
        vo_facs_worker=vo_worker if vo_worker.is_file() else None,
        blender_export_script=blender_export if blender_export.is_file() else None,
        mcp_blender_bridge=mcp_blender if mcp_blender.is_file() else None,
    )


class IsolatedEnv:
    """Context manager providing per-run isolated directories and scrubbed environment variables.

    Ensures real ``%LOCALAPPDATA%\\AetherEngine``, ``saas/.data/``, ``evidence/packaged-game``,
    and user BYOK/Stripe environment variables are never touched or leaked.
    """

    def __init__(
        self,
        prefix: str = "aether_e2e_",
        base_dir: Path | None = None,
        binaries: BinaryPaths | None = None,
    ) -> None:
        parent = str(base_dir) if base_dir is not None else None
        if base_dir is not None:
            Path(base_dir).mkdir(parents=True, exist_ok=True)
        self.root = Path(tempfile.mkdtemp(prefix=prefix, dir=parent)).resolve()
        self._binaries = binaries
        self.localappdata = self.root / "localappdata"
        self.appdata = self.root / "appdata"
        self.xdg_config = self.root / "xdg_config"
        self.home = self.root / "home"
        self.saas = self.root / "saas"
        self.forge3d = self.root / "forge3d"
        self.cook_out = self.root / "cook_out"
        self.work = self.root / "work"
        self.logs = self.root / "logs"
        for d in (
            self.localappdata,
            self.appdata,
            self.xdg_config,
            self.home,
            self.saas,
            self.forge3d,
            self.cook_out,
            self.work,
            self.logs,
        ):
            d.mkdir(parents=True, exist_ok=True)
        self.entitlements_path = self.saas / "entitlements.json"
        self._closed = False

    def build_env(
        self,
        extra: dict[str, str | None] | None = None,
        *,
        inherit_byok_keys: bool = False,
        include_forge3d_home: bool = True,
        inherit_blender: bool = False,
        inherit_service_urls: bool = False,
        blender_bin: str | Path | None = None,
        aether_blender: bool | str | None = None,
        comfyui_url: str | None = None,
        ollama_host: str | None = None,
        forge3d_api_url: str | None = None,
    ) -> dict[str, str]:
        """Return a scrubbed process environment pointing user-state dirs into this sandbox."""
        real_home = Path(
            os.environ.get("USERPROFILE")
            or os.environ.get("HOME")
            or str(Path.home())
        )
        env = dict(os.environ)
        env.setdefault("CARGO_HOME", str(real_home / ".cargo"))
        env.setdefault("RUSTUP_HOME", str(real_home / ".rustup"))
        env.setdefault("RUSTUP_AUTO_INSTALL", "0")
        env["LOCALAPPDATA"] = str(self.localappdata)
        env["APPDATA"] = str(self.appdata)
        env["XDG_CONFIG_HOME"] = str(self.xdg_config)
        env["HOME"] = str(self.home)
        env["USERPROFILE"] = str(self.home)
        env["AETHER_ENTITLEMENTS_PATH"] = str(self.entitlements_path)

        if include_forge3d_home:
            env["FORGE3D_HOME"] = str(self.forge3d)
        else:
            env.pop("FORGE3D_HOME", None)

        for key in STRIPE_ENV_VARS:
            env[key] = ""

        if not inherit_byok_keys:
            for key in BYOK_KEY_ENV_VARS:
                env.pop(key, None)

        if not inherit_blender:
            for key in BLENDER_ENV_VARS:
                env.pop(key, None)

        if not inherit_service_urls:
            for key in SERVICE_URL_ENV_VARS:
                env.pop(key, None)

        if blender_bin is not None:
            env["BLENDER_BIN"] = str(blender_bin)
        if aether_blender is not None:
            if isinstance(aether_blender, bool):
                env["AETHER_BLENDER"] = "1" if aether_blender else "0"
            else:
                env["AETHER_BLENDER"] = str(aether_blender)
        if comfyui_url is not None:
            env["COMFYUI_URL"] = str(comfyui_url)
        if ollama_host is not None:
            env["OLLAMA_HOST"] = str(ollama_host)
        if forge3d_api_url is not None:
            env["FORGE3D_API_URL"] = str(forge3d_api_url)

        env.pop("AETHER_LICENSE_ENFORCE", None)
        env.pop("AETHER_LICENSE_SECRET", None)
        env.pop("AETHER_LICENSE_PRIVATE_KEY", None)

        env["PSModuleAnalysisCachePath"] = str(
            self.localappdata / "Microsoft" / "Windows" / "PowerShell" / "ModuleAnalysisCache"
        )

        tool_dirs: list[Path] = []
        if self._binaries is not None:
            if self._binaries.ffmpeg is not None:
                tool_dirs.append(self._binaries.ffmpeg.parent)
            if self._binaries.gltf_validator is not None:
                tool_dirs.append(self._binaries.gltf_validator.parent)
        else:
            root = find_engine_root()
            ff = _find_ffmpeg(root)
            gv = _find_gltf_validator(root)
            if ff is not None:
                tool_dirs.append(ff.parent)
            if gv is not None:
                tool_dirs.append(gv.parent)

        if tool_dirs:
            cur_path = env.get("PATH", "")
            parts = [p for p in cur_path.split(os.pathsep) if p] if cur_path else []
            existing_norm = {os.path.normcase(os.path.normpath(p)) for p in parts}
            prepend: list[str] = []
            for d in tool_dirs:
                d_str = str(d)
                d_norm = os.path.normcase(os.path.normpath(d_str))
                if d_norm not in existing_norm:
                    prepend.append(d_str)
                    existing_norm.add(d_norm)
            if prepend:
                env["PATH"] = os.pathsep.join([*prepend, *parts])
        if extra:
            for k, v in extra.items():
                if v is None:
                    env.pop(k, None)
                else:
                    env[k] = str(v)
        return env

    def path(self, *parts: str) -> Path:
        return self.work.joinpath(*parts)

    def cleanup(self) -> None:
        if self._closed or not self.root.exists():
            self._closed = True
            return

        def _rmtree_onexc(func: Any, path: str, exc: BaseException) -> None:
            if isinstance(exc, PermissionError):
                try:
                    os.chmod(path, stat.S_IWRITE)
                except OSError:
                    pass
                func(path)
                return
            raise exc

        last_err: Exception | None = None
        for attempt in range(10):
            try:
                shutil.rmtree(self.root, onexc=_rmtree_onexc)
                self._closed = True
                return
            except PermissionError as exc:
                last_err = exc
                time.sleep(0.1 * (attempt + 1))
            except OSError as exc:
                last_err = exc
                time.sleep(0.1)
        if self.root.exists() and last_err is not None:
            # Best-effort fallback ignoring locked handles only after retries
            shutil.rmtree(self.root, ignore_errors=True)
        self._closed = True

    def __enter__(self) -> IsolatedEnv:
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.cleanup()


@dataclass(frozen=True)
class Capabilities:
    """Probed runtime capabilities of the current workspace binaries."""

    has_host: bool = False
    has_studio: bool = False
    has_player: bool = False
    has_bench: bool = False
    has_aether_cook: bool = False
    has_dxc: bool = False
    has_signtool: bool = False
    has_node: bool = False
    has_cargo: bool = False
    has_powershell: bool = False
    has_curl: bool = False
    has_saas: bool = False
    has_ffmpeg: bool = False
    has_ollama: bool = False
    has_gltf_validator: bool = False
    has_blender: bool = False
    has_forge3d_dir: bool = False
    has_npm: bool = False
    has_vo_facs_worker: bool = False
    has_blender_export_script: bool = False

    has_cli_studio: bool = False
    has_cli_http: bool = False

    has_schemas_resource: bool = False
    has_tx_tools: bool = False
    has_semantic_placement: bool = False
    has_capture_diagnostic: bool = False
    has_playtest_critic: bool = False
    has_aetherport: bool = False
    has_lic_v2: bool = False
    has_encrypted_apak: bool = False

    has_profiler_frame: bool = False
    has_ws_viewport: bool = False
    has_audio_tools: bool = False
    has_narrative_tools: bool = False
    has_meta_hot_reload: bool = False
    has_comfyui_provider: bool = False
    has_provenance_manifest: bool = False
    has_rerecast_nav: bool = False
    has_parry3d_physics: bool = False
    has_crash_minidump: bool = False

    tools: frozenset[str] = field(default_factory=frozenset)
    resources: frozenset[str] = field(default_factory=frozenset)

    def has(self, cap: str) -> bool:
        key = cap.strip()
        if not key:
            return True
        if hasattr(self, key):
            val = getattr(self, key)
            return bool(val)
        if key.startswith("tool:"):
            return key[5:] in self.tools
        if key.startswith("resource:"):
            return key[9:] in self.resources
        if key in self.tools or key in self.resources:
            return True
        return False

    def missing(self, requires: Sequence[str]) -> list[str]:
        return [req for req in requires if not self.has(req)]

    def to_dict(self) -> dict[str, Any]:
        return {
            "has_host": self.has_host,
            "has_studio": self.has_studio,
            "has_player": self.has_player,
            "has_bench": self.has_bench,
            "has_aether_cook": self.has_aether_cook,
            "has_dxc": self.has_dxc,
            "has_signtool": self.has_signtool,
            "has_node": self.has_node,
            "has_cargo": self.has_cargo,
            "has_powershell": self.has_powershell,
            "has_curl": self.has_curl,
            "has_saas": self.has_saas,
            "has_ffmpeg": self.has_ffmpeg,
            "has_ollama": self.has_ollama,
            "has_gltf_validator": self.has_gltf_validator,
            "has_blender": self.has_blender,
            "has_forge3d_dir": self.has_forge3d_dir,
            "has_npm": self.has_npm,
            "has_vo_facs_worker": self.has_vo_facs_worker,
            "has_blender_export_script": self.has_blender_export_script,
            "has_cli_studio": self.has_cli_studio,
            "has_cli_http": self.has_cli_http,
            "has_schemas_resource": self.has_schemas_resource,
            "has_tx_tools": self.has_tx_tools,
            "has_semantic_placement": self.has_semantic_placement,
            "has_capture_diagnostic": self.has_capture_diagnostic,
            "has_playtest_critic": self.has_playtest_critic,
            "has_aetherport": self.has_aetherport,
            "has_lic_v2": self.has_lic_v2,
            "has_encrypted_apak": self.has_encrypted_apak,
            "has_profiler_frame": self.has_profiler_frame,
            "has_ws_viewport": self.has_ws_viewport,
            "has_audio_tools": self.has_audio_tools,
            "has_narrative_tools": self.has_narrative_tools,
            "has_meta_hot_reload": self.has_meta_hot_reload,
            "has_comfyui_provider": self.has_comfyui_provider,
            "has_provenance_manifest": self.has_provenance_manifest,
            "has_rerecast_nav": self.has_rerecast_nav,
            "has_parry3d_physics": self.has_parry3d_physics,
            "has_crash_minidump": self.has_crash_minidump,
            "tool_count": len(self.tools),
            "resource_count": len(self.resources),
        }


_CAPABILITY_CACHE: dict[tuple[Any, ...], Capabilities] = {}
_CAPABILITY_LOCK = threading.Lock()


def _mtime_ns(path: Path | None) -> int | None:
    if path is None:
        return None
    try:
        return path.stat().st_mtime_ns
    except OSError:
        return None


def _probe_cli_flag(host_exe: Path, flag_args: list[str], env: dict[str, str]) -> bool:
    """Probe whether `aether-host.exe` accepts `flag_args` without launching GPU/server.

    Appends an invalid companion sentinel flag; if the host rejects the target flag itself,
    it is not supported yet. If it rejects the sentinel flag instead, the target flag was parsed.
    """
    sentinel = "--__e2e_probe_invalid__"
    cmd = [str(host_exe), *flag_args, sentinel]
    try:
        proc = subprocess.run(
            cmd,
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=5.0,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return False
    combined = f"{proc.stdout}\n{proc.stderr}"
    target_flag = flag_args[0]
    if f"unknown flag '{target_flag}'" in combined or f"unknown flag \"{target_flag}\"" in combined:
        return False
    if sentinel in combined:
        return True
    return proc.returncode == 0


def _probe_mcp_host(host_exe: Path, env: dict[str, str]) -> tuple[frozenset[str], frozenset[str], dict[str, Any], bool]:
    """Run a single fast ``aether-host.exe --mcp`` session to inspect resources, tools, and v2 license support."""
    proc = subprocess.Popen(
        [str(host_exe), "--mcp"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=env,
        bufsize=0,
    )
    assert proc.stdin is not None and proc.stdout is not None and proc.stderr is not None

    dummy_payload = base64.urlsafe_b64encode(b'{"version":2}').decode("ascii").rstrip("=")
    dummy_sig = base64.urlsafe_b64encode(b"\x00" * 64).decode("ascii").rstrip("=")
    synthetic_v2 = f"aeth_lic_v2.{dummy_payload}.{dummy_sig}"

    requests = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}},
        {"jsonrpc": "2.0", "id": 2, "method": "resources/list", "params": {}},
        {"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}},
        {
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {"name": "native_license", "arguments": {"action": "activate", "lease_token": synthetic_v2}},
        },
        {"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "quit", "arguments": {}}},
    ]

    try:
        payload_bytes = ("\n".join(json.dumps(r) for r in requests) + "\n").encode("utf-8")
        out_bytes, _ = proc.communicate(input=payload_bytes, timeout=30.0)
    except subprocess.TimeoutExpired:
        proc.kill()
        out_bytes, _ = proc.communicate()
        return frozenset(), frozenset(), {}, False

    responses: dict[int, dict[str, Any]] = {}
    for raw_line in out_bytes.decode("utf-8", errors="replace").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(msg, dict) and isinstance(msg.get("id"), int):
            responses[msg["id"]] = msg

    resources: set[str] = set()
    res_msg = responses.get(2, {}).get("result", {})
    for item in res_msg.get("resources", []) if isinstance(res_msg, dict) else []:
        uri = item.get("uri") if isinstance(item, dict) else None
        if isinstance(uri, str):
            resources.add(uri)

    tools: set[str] = set()
    tool_schemas: dict[str, Any] = {}
    tools_msg = responses.get(3, {}).get("result", {})
    for item in tools_msg.get("tools", []) if isinstance(tools_msg, dict) else []:
        name = item.get("name") if isinstance(item, dict) else None
        if isinstance(name, str):
            tools.add(name)
            tool_schemas[name] = item.get("inputSchema", {})

    has_lic_v2 = False
    lic_msg = responses.get(4, {}).get("result", {})
    if isinstance(lic_msg, dict):
        content = lic_msg.get("content") or []
        text = content[0].get("text", "") if content and isinstance(content[0], dict) else ""
        lowered = str(text).lower()
        if "unsupported license prefix" not in lowered and "expected 'aeth_lic_v1'" not in lowered:
            if "ed25519" in lowered or "signature" in lowered or "malformed" in lowered:
                has_lic_v2 = True

    return frozenset(tools), frozenset(resources), tool_schemas, has_lic_v2


def _probe_http_host(host_exe: Path, cwd: Path, env: dict[str, str]) -> tuple[bool, bool, dict[str, Any]]:
    """Safely probe M4 HTTP/WebSocket routes and /api/introspect on a short-lived host."""
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            s.bind(("127.0.0.1", 0))
            port = int(s.getsockname()[1])
    except OSError:
        return False, False, {}

    proc = subprocess.Popen(
        [str(host_exe), "--agent-http", f"127.0.0.1:{port}", "--width", "64", "--height", "64"],
        cwd=str(cwd),
        env=env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    base_url = f"http://127.0.0.1:{port}"
    has_profiler_frame = False
    has_ws_viewport = False
    introspect: dict[str, Any] = {}

    try:
        deadline = time.monotonic() + 15.0
        healthy = False
        while time.monotonic() < deadline:
            if proc.poll() is not None:
                return False, False, {}
            try:
                with opener.open(urllib.request.Request(f"{base_url}/health", method="GET"), timeout=1.0) as resp:
                    if int(resp.status) == 200:
                        healthy = True
                        break
            except Exception:
                time.sleep(0.05)

        if not healthy:
            return False, False, {}

        try:
            with opener.open(urllib.request.Request(f"{base_url}/api/introspect", method="GET"), timeout=2.0) as resp:
                if int(resp.status) == 200:
                    parsed = json.loads(resp.read().decode("utf-8", errors="replace"))
                    if isinstance(parsed, dict):
                        introspect = parsed
        except Exception:
            introspect = {}

        try:
            with opener.open(urllib.request.Request(f"{base_url}/api/profiler/frame", method="GET"), timeout=1.5) as resp:
                if int(resp.status) == 200:
                    json.loads(resp.read().decode("utf-8", errors="replace"))
                    has_profiler_frame = True
        except Exception:
            has_profiler_frame = False

        try:
            ws_key = base64.b64encode(os.urandom(16)).decode("ascii")
            req_bytes = (
                f"GET /ws/viewport HTTP/1.1\r\n"
                f"Host: 127.0.0.1:{port}\r\n"
                f"Upgrade: websocket\r\n"
                f"Connection: Upgrade\r\n"
                f"Sec-WebSocket-Key: {ws_key}\r\n"
                f"Sec-WebSocket-Version: 13\r\n\r\n"
            ).encode("ascii")
            with socket.create_connection(("127.0.0.1", port), timeout=1.5) as sock:
                sock.settimeout(1.5)
                sock.sendall(req_bytes)
                head = sock.recv(512).decode("latin-1", errors="replace")
                first_line = head.splitlines()[0] if head else ""
                if " 101 " in first_line:
                    has_ws_viewport = True
        except Exception:
            has_ws_viewport = False
    finally:
        if proc.poll() is None:
            try:
                req = urllib.request.Request(
                    f"{base_url}/aether/call",
                    data=b'{"tool":"shutdown","args":{}}',
                    headers={"Content-Type": "application/json"},
                    method="POST",
                )
                with opener.open(req, timeout=1.5):
                    pass
            except Exception:
                pass
            try:
                proc.wait(timeout=3.0)
            except subprocess.TimeoutExpired:
                proc.terminate()
                try:
                    proc.wait(timeout=2.0)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=2.0)

    return has_profiler_frame, has_ws_viewport, introspect


def probe_capabilities(binaries: BinaryPaths, *, use_cache: bool = True) -> Capabilities:
    """Probe binary presence and feature capabilities, cached per binary path/mtime."""
    cache_key = (
        str(binaries.aether_host),
        _mtime_ns(binaries.aether_host),
        str(binaries.aether_studio),
        _mtime_ns(binaries.aether_studio),
        str(binaries.aether_player),
        _mtime_ns(binaries.aether_player),
        str(binaries.aether_bench),
        _mtime_ns(binaries.aether_bench),
        str(binaries.aether_cook),
        _mtime_ns(binaries.aether_cook),
        str(binaries.saas_server),
        _mtime_ns(binaries.saas_server),
        str(binaries.dxc),
        str(binaries.signtool),
        str(binaries.node),
        str(binaries.ffmpeg),
        str(binaries.ollama),
        str(binaries.gltf_validator),
        str(binaries.blender),
        str(binaries.forge3d_dir),
        str(binaries.npm_cmd),
        str(binaries.vo_facs_worker),
        _mtime_ns(binaries.vo_facs_worker),
        str(binaries.blender_export_script),
        _mtime_ns(binaries.blender_export_script),
    )

    if use_cache:
        with _CAPABILITY_LOCK:
            cached = _CAPABILITY_CACHE.get(cache_key)
            if cached is not None:
                return cached

    has_cli_studio = False
    has_cli_http = False
    tools: frozenset[str] = frozenset()
    resources: frozenset[str] = frozenset()
    tool_schemas: dict[str, Any] = {}
    has_lic_v2 = False
    has_profiler_frame = False
    has_ws_viewport = False
    introspect: dict[str, Any] = {}

    if binaries.aether_host is not None:
        with IsolatedEnv(prefix="aether_cap_") as iso:
            env = iso.build_env()
            has_cli_studio = _probe_cli_flag(binaries.aether_host, ["--studio"], env)
            has_cli_http = _probe_cli_flag(binaries.aether_host, ["--http", "127.0.0.1:0"], env)
            tools, resources, tool_schemas, has_lic_v2 = _probe_mcp_host(binaries.aether_host, env)
            has_profiler_frame, has_ws_viewport, introspect = _probe_http_host(
                binaries.aether_host,
                iso.work,
                env,
            )

    tx_tools = {"begin_tx", "commit", "rollback"}
    semantic_tools = {
        "place_on_ground",
        "snap_against_wall",
        "fill_room_layout",
        "keep_walkable_clearance",
        "frame_camera_on_actor",
        "audit_overlaps",
    }

    cook_schema = tool_schemas.get("native_cook_and_package", {})
    cook_props = cook_schema.get("properties", {}) if isinstance(cook_schema, dict) else {}
    has_encrypted_apak = any(k in cook_props for k in ("title_key", "encrypt", "encryption_key", "key_hex"))

    unity_exporter = binaries.engine_root / "tools" / "AetherExportUnity.cs"
    unreal_exporter = binaries.engine_root / "tools" / "aether_export_unreal.py"
    port_schema = tool_schemas.get("native_port_project", {})
    port_props = port_schema.get("properties", {}) if isinstance(port_schema, dict) else {}
    port_actions = set()
    if isinstance(port_props.get("action"), dict):
        port_actions = set(port_props["action"].get("enum", []) or [])
    has_aetherport = unity_exporter.is_file() and unreal_exporter.is_file() and (
        "port_aetherport" in port_actions or "aetherport" in json.dumps(port_schema).lower()
    )

    introspect_lower = json.dumps(introspect).lower() if introspect else ""
    import_schema_lower = json.dumps(tool_schemas.get("native_import_asset", {})).lower()
    ai_accounts_lower = json.dumps(tool_schemas.get("native_ai_accounts", {})).lower()
    ai_gen_lower = json.dumps(tool_schemas.get("native_ai_generate_asset", {})).lower()
    cook_schema_lower = json.dumps(cook_schema).lower()

    has_audio_tools = (
        any(
            t in tools
            for t in (
                "native_audio_play",
                "native_audio_stop",
                "native_audio_device",
                "native_audio_import",
                "native_audio_load",
                "native_play_audio",
            )
        )
        or "flac" in import_schema_lower
        or "opus" in import_schema_lower
        or "audio_device" in introspect_lower
    )

    has_narrative_tools = (
        any(
            t in tools
            for t in (
                "native_narrative",
                "native_dialogue",
                "native_quest",
                "native_locale",
                "narrative_run",
                "dialogue_start",
            )
        )
        or "aether://engine/narrative" in resources
        or "quest_graph" in introspect_lower
    )

    has_meta_hot_reload = (
        any(
            t in tools
            for t in (
                "native_asset_meta",
                "native_hot_reload",
                "native_asset_registry",
                "hot_reload_status",
            )
        )
        or "aether.meta" in introspect_lower
        or "hot_reload" in introspect_lower
    )

    has_comfyui_provider = (
        "comfyui_local" in ai_accounts_lower
        or "comfyui_local" in ai_gen_lower
        or "comfyui_local" in introspect_lower
    )

    has_provenance_manifest = (
        "provenance" in cook_schema_lower
        or "provenance_manifest" in introspect_lower
        or (
            binaries.aether_cook is not None
            and _probe_cli_flag(binaries.aether_cook, ["--provenance"], env)
            if binaries.aether_host is not None
            else False
        )
    )

    has_rerecast_nav = "rerecast" in introspect_lower or "polyanya" in introspect_lower
    has_parry3d_physics = "parry3d" in introspect_lower
    has_crash_minidump = "minidump" in introspect_lower or "sentry" in introspect_lower

    caps = Capabilities(
        has_host=binaries.aether_host is not None,
        has_studio=binaries.aether_studio is not None,
        has_player=binaries.aether_player is not None,
        has_bench=binaries.aether_bench is not None,
        has_aether_cook=binaries.aether_cook is not None,
        has_dxc=binaries.dxc is not None,
        has_signtool=binaries.signtool is not None,
        has_node=binaries.node is not None,
        has_cargo=binaries.cargo is not None,
        has_powershell=binaries.powershell is not None,
        has_curl=binaries.curl is not None,
        has_saas=binaries.saas_server is not None and binaries.node is not None,
        has_ffmpeg=binaries.ffmpeg is not None,
        has_ollama=binaries.ollama is not None,
        has_gltf_validator=binaries.gltf_validator is not None,
        has_blender=binaries.blender is not None,
        has_forge3d_dir=binaries.forge3d_dir is not None,
        has_npm=binaries.npm_cmd is not None,
        has_vo_facs_worker=binaries.vo_facs_worker is not None,
        has_blender_export_script=binaries.blender_export_script is not None,
        has_cli_studio=has_cli_studio,
        has_cli_http=has_cli_http,
        has_schemas_resource="aether://engine/schemas" in resources,
        has_tx_tools=tx_tools.issubset(tools),
        has_semantic_placement=semantic_tools.issubset(tools),
        has_capture_diagnostic="capture_diagnostic" in tools,
        has_playtest_critic="playtest_critic" in tools,
        has_aetherport=has_aetherport,
        has_lic_v2=has_lic_v2,
        has_encrypted_apak=has_encrypted_apak,
        has_profiler_frame=has_profiler_frame,
        has_ws_viewport=has_ws_viewport,
        has_audio_tools=has_audio_tools,
        has_narrative_tools=has_narrative_tools,
        has_meta_hot_reload=has_meta_hot_reload,
        has_comfyui_provider=has_comfyui_provider,
        has_provenance_manifest=has_provenance_manifest,
        has_rerecast_nav=has_rerecast_nav,
        has_parry3d_physics=has_parry3d_physics,
        has_crash_minidump=has_crash_minidump,
        tools=tools,
        resources=resources,
    )

    if use_cache:
        with _CAPABILITY_LOCK:
            _CAPABILITY_CACHE[cache_key] = caps

    return caps
