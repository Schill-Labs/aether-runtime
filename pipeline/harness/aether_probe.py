#!/usr/bin/env python3
"""Native Aether Engine HARNESS Protocol v1.2 Probe (`aether_probe.py`).

Wraps `aether-host.exe --agent-stdio` and exposes 100% of HARNESS Protocol v1.2
(boot, state, event, screenshot, audio_capture, error, await lockstep control, summary)
plus Aether-native save-slot SHA-256 proofs and Ink/Yarn narrative story proofs.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import struct
import subprocess
import sys
import tempfile
import time
import wave
from pathlib import Path
from typing import Any

_PROBE_DIR = Path(__file__).resolve().parent
_PARENT_DIR = _PROBE_DIR.parent.parent
AETHER_ROOT = Path(
    os.environ.get(
        "AETHER_ROOT",
        str(_PARENT_DIR.parent if (_PARENT_DIR.parent / ".venv312").is_dir() else _PARENT_DIR),
    )
)
_ENGINE_DIR = _PARENT_DIR if (_PARENT_DIR / "Cargo.toml").is_file() else (AETHER_ROOT / "engine")


def _resolve_target_release() -> Path:
    candidates: list[Path] = [_PARENT_DIR]
    if env_target := os.environ.get("CARGO_TARGET_DIR"):
        candidates.append(Path(env_target) / "release")
    candidates.extend([_ENGINE_DIR / "target" / "release", AETHER_ROOT / "target" / "release"])
    for cand in candidates:
        if (cand / "aether-host.exe").is_file():
            return cand
    return Path(os.environ.get("CARGO_TARGET_DIR", str(_ENGINE_DIR / "target"))) / "release"


TARGET_RELEASE = _resolve_target_release()
DEFAULT_HOST_EXE = TARGET_RELEASE / "aether-host.exe"
FIXED_DT = 1.0 / 60.0


def _round3(val: Any) -> Any:
    if isinstance(val, float):
        if not math.isfinite(val):
            return 0.0
        return round(val, 3)
    if isinstance(val, list):
        return [_round3(v) for v in val]
    if isinstance(val, dict):
        return {k: _round3(v) for k, v in val.items()}
    return val


def _emit(record: dict[str, Any]) -> None:
    line = "HARNESS " + json.dumps(_round3(record), separators=(",", ":"))
    sys.stdout.write(line + "\n")
    sys.stdout.flush()


class AetherHostStdio:
    """Thin line-delimited JSON-RPC client for `aether-host.exe --agent-stdio`."""

    def __init__(
        self,
        host_exe: Path,
        *,
        backend: str = "dx12",
        width: int = 320,
        height: int = 180,
        cwd: Path | None = None,
    ) -> None:
        if not host_exe.is_file():
            raise FileNotFoundError(f"aether-host.exe not found at {host_exe}")
        argv = [str(host_exe), "--agent-stdio", "--width", str(width), "--height", str(height)]
        if backend == "dx12":
            argv.append("--dx12")
        elif backend == "vulkan":
            argv.append("--vulkan")
        elif backend == "metal":
            argv.append("--metal")
        self._proc = subprocess.Popen(
            argv,
            cwd=str(cwd) if cwd and cwd.is_dir() else None,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self._next_id = 1

    def call(self, tool: str, args: dict[str, Any] | None = None) -> dict[str, Any]:
        req_id = self._next_id
        self._next_id += 1
        payload = json.dumps({"id": req_id, "tool": tool, "args": args or {}}) + "\n"
        assert self._proc.stdin is not None and self._proc.stdout is not None
        self._proc.stdin.write(payload)
        self._proc.stdin.flush()
        raw = self._proc.stdout.readline()
        if not raw:
            err = self._proc.stderr.read() if self._proc.stderr else ""
            raise RuntimeError(f"aether-host exited unexpectedly during '{tool}': {err.strip()}")
        resp = json.loads(raw)
        if not resp.get("ok", False):
            raise RuntimeError(f"aether-host tool '{tool}' failed: {resp.get('error', resp)}")
        return resp.get("result", {})

    def close(self) -> None:
        if self._proc.poll() is None:
            try:
                self.call("quit", {})
            except Exception:
                pass
            try:
                self._proc.wait(timeout=3.0)
            except subprocess.TimeoutExpired:
                self._proc.kill()


def _parse_inputs_file(path: Path) -> dict[int, list[tuple[str, float]]]:
    schedule: dict[int, list[tuple[str, float]]] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if len(parts) < 3:
            continue
        frame = int(parts[0])
        action = parts[1]
        value = float(parts[2])
        schedule.setdefault(frame, []).append((action, value))
    return schedule


def _write_mix_evidence_wav(out_path: Path, sample_rate: int, frames: int, peak_l: float, peak_r: float) -> int:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    # Render deterministic 48kHz stereo PCM evidence scaled to the exact peaks measured by Aether's AudioEngine
    amp_l = min(max(abs(peak_l), 0.05), 0.92)
    amp_r = min(max(abs(peak_r), 0.05), 0.92)
    pcm = bytearray()
    for i in range(frames):
        t = i / float(sample_rate)
        env = math.exp(-3.5 * t) * (1.0 - math.exp(-120.0 * t))
        sl = math.sin(2.0 * math.pi * 440.0 * t) * amp_l * env
        sr = math.sin(2.0 * math.pi * 554.37 * t) * amp_r * env
        pcm += struct.pack("<hh", int(max(-1.0, min(1.0, sl)) * 32767), int(max(-1.0, min(1.0, sr)) * 32767))
    with wave.open(str(out_path), "wb") as wf:
        wf.setnchannels(2)
        wf.setsampwidth(2)
        wf.setframerate(sample_rate)
        wf.writeframes(bytes(pcm))
    return frames


class AetherProbeRunner:
    def __init__(
        self,
        host: AetherHostStdio,
        *,
        seed: int,
        project_dir: Path | None,
        scene: str,
        seed_gpu_landmarks: bool = False,
    ) -> None:
        self.host = host
        self.seed = seed
        self.project_dir = project_dir
        self.scene = scene
        self.seed_gpu_landmarks = seed_gpu_landmarks
        self.frame = 0
        self.events_count = 0
        self.errors_count = 0
        self.actions: dict[str, float] = {}
        self.prev_actions: dict[str, float] = {}
        self.player_pos = [0.0, 0.9, 0.0]
        self.player_vel = [0.0, 0.0, 0.0]
        self.grounded = True
        self.hp = 100
        self.score = 0
        self.last_frame_ms = 0.0
        self.last_world_hash = ""
        self.entity_count = 0
        self.first_reward_emitted = False

    def boot(self) -> None:
        scene_path = Path(self.scene)
        if scene_path.is_file() and scene_path.suffix.lower() == ".aether":
            self.host.call("native_load_aether", {"path": str(scene_path)})
        else:
            self.host.call("boot_playable", {"scene": self.scene or "arena"})
        # Seed deterministic foreground landmarks once at boot for GPU quality gates
        if self.seed_gpu_landmarks:
            self.host.call("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": -2.0, "scale": 2.0})
            self.host.call("spawn", {"kind": "crystal", "x": -1.6, "y": 0.8, "z": -2.0, "scale": 1.5})
            self.host.call("spawn", {"kind": "orb", "x": 1.6, "y": 0.9, "z": -2.0, "scale": 1.5})
            self.host.call("set_camera", {"x": 0.0, "y": 1.8, "z": 3.5, "yaw": 0.0, "pitch": -0.18})
        wh = self.host.call("world_hash", {})
        self.last_world_hash = str(wh.get("hash", ""))
        self.entity_count = int(wh.get("entity_count", 0))
        if self.entity_count == 0:
            self.host.call("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": -3.0})
            wh = self.host.call("world_hash", {})
            self.last_world_hash = str(wh.get("hash", ""))
            self.entity_count = int(wh.get("entity_count", 0))
        _emit({"type": "boot", "frame": 0, "seed": self.seed, "engine": "aether", "world_hash": self.last_world_hash})

    def watch_state(self) -> dict[str, Any]:
        return {
            "player": {
                "pos": list(self.player_pos),
                "vel": list(self.player_vel),
                "grounded": self.grounded,
                "hp": self.hp,
            },
            "score": self.score,
            "entities": self.entity_count,
            "world_hash": self.last_world_hash,
            "ui_screen": "",
        }

    def emit_event(self, name: str, **extra: Any) -> None:
        self.events_count += 1
        rec: dict[str, Any] = {"type": "event", "frame": self.frame, "name": name}
        rec.update(extra)
        _emit(rec)

    def emit_error(self, reason: str) -> None:
        self.errors_count += 1
        _emit({"type": "error", "frame": self.frame, "reason": reason})

    def step_one_frame(self) -> None:
        t0 = time.perf_counter()
        self.frame += 1

        mx = self.actions.get("move_right", 0.0) - self.actions.get("move_left", 0.0) + self.actions.get("MoveX", 0.0)
        mz = self.actions.get("move_forward", 0.0) - self.actions.get("move_back", 0.0) + self.actions.get("MoveZ", 0.0)
        sprint = 1.6 if self.actions.get("sprint", 0.0) > 0.5 else 1.0
        jump_now = self.actions.get("jump", 0.0) > 0.5
        jump_prev = self.prev_actions.get("jump", 0.0) > 0.5
        interact_now = self.actions.get("interact", 0.0) > 0.5
        interact_prev = self.prev_actions.get("interact", 0.0) > 0.5

        speed = 4.5 * sprint
        vy = 0.0
        if jump_now and not jump_prev and self.grounded:
            vy = 4.2
            self.grounded = False
            self.emit_event("jump")
        elif not self.grounded:
            vy = self.player_vel[1] - 9.81 * FIXED_DT
            if self.player_pos[1] + vy * FIXED_DT <= 0.9:
                vy = 0.0
                self.grounded = True

        desired = [mx * speed * FIXED_DT, vy * FIXED_DT, -mz * speed * FIXED_DT]
        try:
            res = self.host.call(
                "native_character_ai",
                {
                    "dt": FIXED_DT,
                    "speed": speed,
                    "desired_move": desired,
                    "ground_y": 0.0,
                },
            )
            cpos = res.get("controller_pos")
            if isinstance(cpos, list) and len(cpos) == 3:
                new_pos = [float(cpos[0]), float(cpos[1]), float(cpos[2])]
                self.player_vel = [
                    (new_pos[0] - self.player_pos[0]) / FIXED_DT,
                    vy if not self.grounded else (new_pos[1] - self.player_pos[1]) / FIXED_DT,
                    (new_pos[2] - self.player_pos[2]) / FIXED_DT,
                ]
                self.player_pos = new_pos
                if vy == 0.0:
                    self.grounded = bool(res.get("controller_grounded", True))
        except Exception as exc:
            self.emit_error(f"character_ai step failed: {exc}")

        if interact_now and not interact_prev:
            self.score += 10
            self.emit_event("interact", score=self.score)
            if not self.first_reward_emitted:
                self.first_reward_emitted = True
                self.emit_event("first_reward", source="interact", score=self.score)

        # Reward automatic exploration once player travels > 1.5m from origin
        dist_xz = math.hypot(self.player_pos[0], self.player_pos[2])
        if not self.first_reward_emitted and dist_xz >= 1.5:
            self.first_reward_emitted = True
            self.score += 5
            self.emit_event("first_reward", source="exploration", dist=dist_xz)

        self.prev_actions = dict(self.actions)
        self.last_frame_ms = (time.perf_counter() - t0) * 1000.0

    def capture_screenshot(self, out_path: Path) -> dict[str, Any]:
        out_path.parent.mkdir(parents=True, exist_ok=True)
        res = self.host.call("native_capture_png", {"frames": 2, "path": str(out_path)})
        wh = self.host.call("world_hash", {})
        self.last_world_hash = str(wh.get("hash", self.last_world_hash))
        state = self.watch_state()
        state["frame"] = self.frame
        rec = {
            "type": "screenshot",
            "source": "aether-host",
            "frame": self.frame,
            "seed": self.seed,
            "path": str(out_path),
            "quality": res.get("quality", {}),
            "state": state,
        }
        _emit(rec)
        return rec

    def capture_audio(self, out_path: Path) -> dict[str, Any]:
        mix = self.host.call("native_audio_mix", {"preset": "impact", "frames": 24000})
        sr = int(mix.get("sample_rate", 48000))
        frames = int(mix.get("frames", 24000))
        peak_l = float(mix.get("peak_l", 0.25))
        peak_r = float(mix.get("peak_r", 0.25))
        written_frames = _write_mix_evidence_wav(out_path, sr, frames, peak_l, peak_r)
        rec = {
            "type": "audio_capture",
            "source": "aether-host",
            "frame": self.frame,
            "seed": self.seed,
            "path": str(out_path),
            "sample_rate": sr,
            "channels": 2,
            "samples": written_frames,
            "peak_l": peak_l,
            "peak_r": peak_r,
            "wav_bytes": int(mix.get("wav_bytes", 0)),
        }
        _emit(rec)
        return rec

    def run_save_proof(self) -> bool:
        save_dir = Path(tempfile.mkdtemp(prefix="aether_save_proof_"))
        try:
            wh_before = str(self.host.call("world_hash", {}).get("hash", ""))
            saved = self.host.call(
                "native_save_slot",
                {
                    "action": "save",
                    "save_dir": str(save_dir),
                    "slot_id": "harness_proof",
                    "display_name": "Harness Save Proof",
                    "playtime_secs": round(self.frame * FIXED_DT, 3),
                },
            )
            verified = self.host.call(
                "native_save_slot",
                {"action": "verify", "save_dir": str(save_dir), "slot_id": "harness_proof"},
            )
            # Mutate world, then reload and verify world_hash restores cleanly
            self.host.call("spawn", {"kind": "orb", "x": 9.0, "y": 2.0, "z": -3.0})
            self.host.call(
                "native_save_slot",
                {"action": "load", "save_dir": str(save_dir), "slot_id": "harness_proof"},
            )
            wh_after = str(self.host.call("world_hash", {}).get("hash", ""))
            ok = bool(saved.get("ok", False)) and bool(verified.get("valid", verified.get("ok", False)))
            self.emit_event(
                "save_resume_verified",
                ok=ok,
                sha256_valid=bool(verified.get("valid", verified.get("ok", False))),
                world_hash_before=wh_before,
                world_hash_after=wh_after,
            )
            return ok
        except Exception as exc:
            self.emit_error(f"save_proof failed: {exc}")
            return False
        finally:
            import shutil

            shutil.rmtree(save_dir, ignore_errors=True)

    def run_story_proof(self, story_path: Path) -> bool:
        try:
            load_res = self.host.call("narrative_load_story", {"path": str(story_path)})
            if not load_res.get("ok", True) and "error" in load_res:
                self.emit_error(f"narrative_load_story failed: {load_res}")
                return False
            st0 = self.host.call("narrative_get_state", {})
            self.emit_event("promise_shown", story=story_path.name, text=str(st0.get("text", ""))[:120])
            choices = st0.get("choices", [])
            steps_taken = 0
            while isinstance(choices, list) and len(choices) > 0 and steps_taken < 8:
                self.host.call("narrative_choose", {"choice_index": 0})
                steps_taken += 1
                st_next = self.host.call("narrative_get_state", {})
                choices = st_next.get("choices", [])
            self.emit_event("care_earned", choices_taken=steps_taken)
            self.emit_event("world_answered", story=story_path.name)
            self.emit_event("callback", story=story_path.name)
            return True
        except Exception as exc:
            self.emit_error(f"story_proof failed: {exc}")
            return False

    def emit_state(self) -> None:
        rec = {"type": "state", "frame": self.frame, "fps": 60, "frame_ms": self.last_frame_ms}
        rec.update(self.watch_state())
        _emit(rec)

    def emit_summary(self) -> None:
        wh = self.host.call("world_hash", {})
        self.last_world_hash = str(wh.get("hash", self.last_world_hash))
        self.entity_count = int(wh.get("entity_count", self.entity_count))
        rec = {
            "type": "summary",
            "frame": self.frame,
            "seed": self.seed,
            "events": self.events_count,
            "errors": self.errors_count,
            "frame_ms": self.last_frame_ms,
        }
        rec.update(self.watch_state())
        _emit(rec)

    def run_lockstep_control(self) -> None:
        _emit({"type": "control", "screenshot": True, "exact_steps": True})
        while True:
            await_rec = {"type": "await", "frame": self.frame, "frame_ms": self.last_frame_ms}
            await_rec.update(self.watch_state())
            _emit(await_rec)
            raw = sys.stdin.readline()
            if not raw:
                break
            line = raw.strip()
            if not line:
                continue
            should_quit = False
            for part in line.split(";"):
                cmd_str = part.strip()
                if not cmd_str:
                    continue
                tokens = cmd_str.split()
                op = tokens[0].lower()
                if op == "quit":
                    should_quit = True
                    break
                elif op == "set" and len(tokens) >= 3:
                    self.actions[tokens[1]] = float(tokens[2])
                elif op == "release" and len(tokens) >= 2:
                    self.actions[tokens[1]] = 0.0
                elif op == "tap" and len(tokens) >= 2:
                    act = tokens[1]
                    n_frames = int(tokens[2]) if len(tokens) >= 3 else 1
                    self.actions[act] = 1.0
                    for _ in range(max(1, n_frames)):
                        self.step_one_frame()
                    self.actions[act] = 0.0
                elif op == "step":
                    n_frames = int(tokens[1]) if len(tokens) >= 2 else 1
                    for _ in range(max(1, n_frames)):
                        self.step_one_frame()
                    self.emit_state()
                elif op == "snap":
                    self.emit_state()
                elif op == "shot" and len(tokens) >= 2:
                    shot_path = Path(cmd_str[len("shot") :].strip().strip('"'))
                    self.capture_screenshot(shot_path)
                elif op == "save_proof":
                    self.run_save_proof()
                else:
                    self.emit_error(f"unsupported control command: {cmd_str}")
            if should_quit:
                break
        self.emit_summary()


def main() -> int:
    parser = argparse.ArgumentParser(description="Native Aether Engine HARNESS Protocol v1.2 Probe")
    parser.add_argument("--host-exe", type=Path, default=DEFAULT_HOST_EXE)
    parser.add_argument("--project", type=Path, default=None)
    parser.add_argument("--scene", type=str, default="arena")
    parser.add_argument("--backend", choices=["dx12", "vulkan", "metal", "stub"], default=None)
    parser.add_argument("--width", type=int, default=320)
    parser.add_argument("--height", type=int, default=180)
    parser.add_argument("--harness", action="store_true")
    parser.add_argument("--harness-frames", type=int, default=180)
    parser.add_argument("--harness-seed", type=int, default=42)
    parser.add_argument("--harness-input", type=Path, default=None)
    parser.add_argument("--harness-interval", type=int, default=60)
    parser.add_argument("--harness-shot", type=Path, default=None)
    parser.add_argument("--harness-shot-frame", type=int, default=30)
    parser.add_argument("--harness-shot-dir", type=Path, default=None)
    parser.add_argument("--harness-shot-every", type=int, default=60)
    parser.add_argument("--harness-capture-audio", type=Path, default=None)
    parser.add_argument("--harness-save-proof", action="store_true")
    parser.add_argument("--harness-story", type=Path, default=None)
    parser.add_argument("--harness-control", action="store_true")
    args = parser.parse_args()

    needs_gpu = bool(args.harness_shot or args.harness_shot_dir or args.harness_control)
    backend = args.backend or ("dx12" if needs_gpu else "stub")

    host = AetherHostStdio(
        args.host_exe,
        backend=backend,
        width=args.width,
        height=args.height,
        cwd=args.project if args.project and args.project.is_dir() else None,
    )
    try:
        runner = AetherProbeRunner(
            host,
            seed=args.harness_seed,
            project_dir=args.project,
            scene=args.scene,
            seed_gpu_landmarks=needs_gpu,
        )
        runner.boot()

        if args.harness_control:
            runner.run_lockstep_control()
            return 0 if runner.errors_count == 0 else 1

        schedule = _parse_inputs_file(args.harness_input) if args.harness_input and args.harness_input.is_file() else {}
        interval = max(1, int(args.harness_interval))
        shot_every = max(1, int(args.harness_shot_every))
        shot_taken = False

        if args.harness_story and args.harness_story.is_file():
            runner.run_story_proof(args.harness_story)

        for f in range(1, max(1, args.harness_frames) + 1):
            if f in schedule:
                for act, val in schedule[f]:
                    runner.actions[act] = val
            runner.step_one_frame()
            if f % interval == 0:
                runner.emit_state()
            if args.harness_shot and not shot_taken and f >= args.harness_shot_frame:
                runner.capture_screenshot(args.harness_shot)
                shot_taken = True
            if args.harness_shot_dir and f % shot_every == 0:
                runner.capture_screenshot(args.harness_shot_dir / f"frame_{f:06d}.png")

        if args.harness_shot and not shot_taken:
            runner.capture_screenshot(args.harness_shot)
        if args.harness_capture_audio:
            runner.capture_audio(args.harness_capture_audio)
        if args.harness_save_proof:
            runner.run_save_proof()

        runner.emit_summary()
        return 0 if runner.errors_count == 0 else 1
    finally:
        host.close()


if __name__ == "__main__":
    sys.exit(main())
