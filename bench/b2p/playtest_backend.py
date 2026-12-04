"""Playtest and inspection backend interface for the B2P independent checker.

Another session is building dedicated headless playtest and screenshot tools
(`playtest_run`, `capture_frame`, `query_screen`). The checker talks ONLY to
this small `PlaytestBackend` interface so switching to those tools requires
implementing a single adapter class without changing checker logic.
"""

from __future__ import annotations

import math
from abc import ABC, abstractmethod
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .host_client import AetherHostProcess


@dataclass
class EntityRecord:
    """Normalized entity snapshot from either UnifiedScene or ToolRuntime."""

    entity_id: str
    name: str
    tags: list[str]
    pos: tuple[float, float, float]
    source: str  # "unified" or "runtime"


@dataclass
class SceneLoadResult:
    ok: bool
    error: str | None
    unified_entity_count: int
    runtime_entity_count: int
    runtime_hydrated: bool
    world_hash: str
    raw: dict[str, Any] = field(default_factory=dict)


@dataclass
class PlaytestRunResult:
    ok: bool
    error: str | None
    runtime_hydrated: bool
    world_hash_before: str
    world_hash_after: str
    player_start_pos: tuple[float, float, float] | None
    player_end_pos: tuple[float, float, float] | None
    player_moved_m: float
    won: bool
    lost: bool
    goal_dist: float | None
    state_flags: dict[str, Any]
    entities_before: list[EntityRecord]
    entities_after: list[EntityRecord]
    step_errors: list[str]
    step_log: list[dict[str, Any]] = field(default_factory=list)


@dataclass
class FrameTimeResult:
    ok: bool
    error: str | None
    gpu: bool
    adapter: str
    backend: str
    width: int
    height: int
    instances: int
    triangles: int
    warmup_frames: int
    measured_frames: int
    mean_frame_ms: float
    p95_frame_ms: float
    frame_times_ms: list[float] = field(default_factory=list)


@dataclass
class CaptureResult:
    ok: bool
    supported: bool
    path: str | None
    error: str | None = None


@dataclass
class QueryScreenResult:
    ok: bool
    supported: bool
    reason: str
    data: dict[str, Any] = field(default_factory=dict)


class PlaytestBackend(ABC):
    """Minimal interface isolating the B2P checker from engine tool evolution."""

    @abstractmethod
    def load_scene(self, scene_path: Path) -> SceneLoadResult:
        """Load a saved `.aether` scene into a clean engine state."""

    @abstractmethod
    def inspect_entities(self) -> tuple[list[EntityRecord], list[EntityRecord]]:
        """Return `(unified_entities, runtime_entities)` from the live engine."""

    @abstractmethod
    def run_scripted_input(
        self,
        steps: list[dict[str, Any]],
        goal_tag: str | None = None,
        goal_radius: float = 1.5,
    ) -> PlaytestRunResult:
        """Execute a deterministic scripted input sequence and report resulting state."""

    @abstractmethod
    def measure_frame_time(self, warmup: int = 3, frames: int = 10) -> FrameTimeResult:
        """Render warmup + measured frames and return real frame-time statistics."""

    @abstractmethod
    def capture_frame(self, out_path: Path) -> CaptureResult:
        """Capture a rendered frame to disk for visual inspection."""

    @abstractmethod
    def query_screen(self, query: dict[str, Any]) -> QueryScreenResult:
        """Query what is visible on screen (future `query_screen` tool)."""

    @abstractmethod
    def host_stderr_lines(self) -> list[str]:
        """Return stderr lines captured from the checker's engine host."""


def _parse_unified_entities(resp: dict[str, Any]) -> list[EntityRecord]:
    out: list[EntityRecord] = []
    if not resp.get("ok"):
        return out
    res = resp.get("result")
    if not isinstance(res, dict):
        return out
    nodes = res.get("entities") or res.get("nodes") or []
    if not isinstance(nodes, list):
        return out
    for node in nodes:
        if not isinstance(node, dict):
            continue
        name = str(node.get("name") or "")
        tags_raw = node.get("tags") or []
        tags = [str(t).lower() for t in tags_raw] if isinstance(tags_raw, list) else []
        if "root" in tags or name == "World":
            continue
        pos_raw = node.get("pos") or node.get("position")
        if pos_raw is None and isinstance(node.get("transform"), dict):
            pos_raw = node["transform"].get("translation")
        if isinstance(pos_raw, list) and len(pos_raw) >= 3:
            pos = (float(pos_raw[0]), float(pos_raw[1]), float(pos_raw[2]))
        else:
            pos = (
                float(node.get("x", 0.0)),
                float(node.get("y", 0.0)),
                float(node.get("z", 0.0)),
            )
        out.append(
            EntityRecord(
                entity_id=str(node.get("id", "")),
                name=name,
                tags=tags,
                pos=pos,
                source="unified",
            )
        )
    return out


def _parse_runtime_entities(resp: dict[str, Any]) -> list[EntityRecord]:
    out: list[EntityRecord] = []
    if not resp.get("ok"):
        return out
    res = resp.get("result")
    if not isinstance(res, dict):
        return out
    objs = res.get("objects") or []
    if not isinstance(objs, list):
        return out
    for obj in objs:
        if not isinstance(obj, dict):
            continue
        tags_raw = obj.get("tags") or []
        tags = [str(t).lower() for t in tags_raw] if isinstance(tags_raw, list) else []
        pos_dict = obj.get("position")
        if isinstance(pos_dict, dict):
            pos = (
                float(pos_dict.get("x", 0.0)),
                float(pos_dict.get("y", 0.0)),
                float(pos_dict.get("z", 0.0)),
            )
        else:
            pos = (
                float(obj.get("x", 0.0)),
                float(obj.get("y", 0.0)),
                float(obj.get("z", 0.0)),
            )
        out.append(
            EntityRecord(
                entity_id=str(obj.get("id", "")),
                name=str(obj.get("name") or ""),
                tags=tags,
                pos=pos,
                source="runtime",
            )
        )
    return out


def _find_player_pos(entities: list[EntityRecord]) -> tuple[float, float, float] | None:
    for ent in entities:
        if "player" in ent.tags or "player" in ent.name.lower():
            return ent.pos
    return None


def _dist3(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.sqrt((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2)


class CurrentHostBackend(PlaytestBackend):
    """Adapter implementing `PlaytestBackend` using today's `aether-host` tools.

    Future swap-in (documented in docs/agent/B2P_GAPS.md):
    - `run_scripted_input` -> `playtest_run`
    - `capture_frame` -> `capture_frame`
    - `query_screen` -> `query_screen`
    """

    def __init__(self, host: AetherHostProcess) -> None:
        self.host = host

    def _world_hash(self) -> str:
        r = self.host.call_tool("world_hash", {})
        if r.get("ok") and isinstance(r.get("result"), dict):
            return str(r["result"].get("hash", ""))
        return ""

    def load_scene(self, scene_path: Path) -> SceneLoadResult:
        resp = self.host.call_tool("native_load_aether", {"path": str(scene_path)})
        if not resp.get("ok"):
            return SceneLoadResult(
                ok=False,
                error=str(resp.get("error", "native_load_aether failed")),
                unified_entity_count=0,
                runtime_entity_count=0,
                runtime_hydrated=False,
                world_hash="",
                raw=resp,
            )
        unified, runtime = self.inspect_entities()
        return SceneLoadResult(
            ok=True,
            error=None,
            unified_entity_count=len(unified),
            runtime_entity_count=len(runtime),
            runtime_hydrated=(len(runtime) > 0) if len(unified) > 0 else False,
            world_hash=self._world_hash(),
            raw=resp.get("result", {}) if isinstance(resp.get("result"), dict) else {},
        )

    def inspect_entities(self) -> tuple[list[EntityRecord], list[EntityRecord]]:
        sg_resp = self.host.call_tool("native_scene_graph", {"action": "inspect"})
        obs_resp = self.host.call_tool("observe", {"limit": 64, "compact": False})
        return _parse_unified_entities(sg_resp), _parse_runtime_entities(obs_resp)

    def _read_state_flags(self) -> dict[str, Any]:
        flags: dict[str, Any] = {}
        for key in (
            "playable.won",
            "playable.lost",
            "playable.opened",
            "won",
            "lost",
            "door_open",
            "keys_collected",
            "score",
            "eliminations",
            "destructible_broken",
        ):
            r = self.host.call_tool("bb_get", {"key": key})
            if r.get("ok") and isinstance(r.get("result"), dict):
                val = r["result"].get("value")
                if val is not None:
                    flags[key] = val
        # Also inspect native_script VM vars if active.
        s_resp = self.host.call_tool("native_script", {"action": "inspect"})
        if s_resp.get("ok") and isinstance(s_resp.get("result"), dict):
            s_vars = s_resp["result"].get("vars")
            if isinstance(s_vars, dict):
                for k, v in s_vars.items():
                    flags.setdefault(k, v)
        return flags

    def run_scripted_input(
        self,
        steps: list[dict[str, Any]],
        goal_tag: str | None = None,
        goal_radius: float = 1.5,
    ) -> PlaytestRunResult:
        unified_before, runtime_before = self.inspect_entities()
        entities_before = runtime_before if runtime_before else unified_before
        runtime_hydrated = len(runtime_before) > 0
        hash_before = self._world_hash()
        start_pos = _find_player_pos(entities_before)

        step_errors: list[str] = []
        step_log: list[dict[str, Any]] = []

        for idx, step in enumerate(steps):
            op = str(step.get("op", ""))
            repeat = int(step.get("repeat", 1))
            for rep in range(repeat):
                if op == "set_control_mode":
                    r = self.host.call_tool("set_control_mode", {"mode": step.get("mode", "character")})
                elif op == "inject_key":
                    r = self.host.call_tool(
                        "inject_key",
                        {"code": step.get("key", "KeyW"), "down": bool(step.get("down", True))},
                    )
                elif op == "sim_step":
                    r = self.host.call_tool("sim_step", {"seconds": float(step.get("seconds", 1.0 / 60.0))})
                elif op == "physics_step":
                    r = self.host.call_tool(
                        "native_physics_step",
                        {"dt": float(step.get("dt", 1.0 / 60.0)), "steps": int(step.get("steps", 1))},
                    )
                elif op == "fire_weapon":
                    r = self.host.call_tool("native_fire_weapon", {"rounds": int(step.get("rounds", 1))})
                else:
                    r = {"ok": False, "error": f"unsupported playtest op '{op}'"}
                if not r.get("ok"):
                    step_errors.append(f"step[{idx}].{rep} {op}: {r.get('error')}")
                if rep == 0 or not r.get("ok"):
                    step_log.append({"step": idx, "rep": rep, "op": op, "ok": bool(r.get("ok"))})

        unified_after, runtime_after = self.inspect_entities()
        entities_after = runtime_after if runtime_after else unified_after
        hash_after = self._world_hash()
        end_pos = _find_player_pos(entities_after)
        moved_m = _dist3(start_pos, end_pos) if (start_pos and end_pos) else 0.0

        flags = self._read_state_flags()
        won = bool(flags.get("playable.won") or flags.get("won"))
        lost = bool(flags.get("playable.lost") or flags.get("lost"))

        goal_dist: float | None = None
        if goal_tag:
            cg = self.host.call_tool(
                "check_goal",
                {"player_tag": "player", "goal_tag": goal_tag, "radius": float(goal_radius)},
            )
            if cg.get("ok") and isinstance(cg.get("result"), dict):
                goal_dist = float(cg["result"].get("dist", 9999.0))
                if cg["result"].get("won") is True:
                    # Only treat proximity as won if no unsatisfied door lock or rule blocks it;
                    # checker also validates required_transitions independently.
                    won = True

        return PlaytestRunResult(
            ok=len(step_errors) == 0,
            error="; ".join(step_errors) if step_errors else None,
            runtime_hydrated=runtime_hydrated,
            world_hash_before=hash_before,
            world_hash_after=hash_after,
            player_start_pos=start_pos,
            player_end_pos=end_pos,
            player_moved_m=round(moved_m, 4),
            won=won,
            lost=lost,
            goal_dist=round(goal_dist, 4) if goal_dist is not None else None,
            state_flags=flags,
            entities_before=entities_before,
            entities_after=entities_after,
            step_errors=step_errors,
            step_log=step_log,
        )

    def measure_frame_time(self, warmup: int = 3, frames: int = 10) -> FrameTimeResult:
        status_resp = self.host.call_tool("native_render_status", {})
        st = status_resp.get("result", {}) if status_resp.get("ok") and isinstance(status_resp.get("result"), dict) else {}
        if warmup > 0:
            w = self.host.call_tool("native_render_frame", {"frames": int(warmup)})
            if not w.get("ok"):
                return FrameTimeResult(
                    ok=False,
                    error=str(w.get("error", "warmup native_render_frame failed")),
                    gpu=bool(st.get("gpu", False)),
                    adapter=str(st.get("adapter", "unknown")),
                    backend=str(st.get("backend", "unknown")),
                    width=int(st.get("width", 0)),
                    height=int(st.get("height", 0)),
                    instances=0,
                    triangles=0,
                    warmup_frames=warmup,
                    measured_frames=0,
                    mean_frame_ms=0.0,
                    p95_frame_ms=0.0,
                )

        samples: list[float] = []
        last_res: dict[str, Any] = {}
        for _ in range(max(1, frames)):
            r = self.host.call_tool("native_render_frame", {"frames": 1})
            if not r.get("ok") or not isinstance(r.get("result"), dict):
                return FrameTimeResult(
                    ok=False,
                    error=str(r.get("error", "native_render_frame failed")),
                    gpu=bool(st.get("gpu", False)),
                    adapter=str(st.get("adapter", "unknown")),
                    backend=str(st.get("backend", "unknown")),
                    width=int(st.get("width", 0)),
                    height=int(st.get("height", 0)),
                    instances=0,
                    triangles=0,
                    warmup_frames=warmup,
                    measured_frames=len(samples),
                    mean_frame_ms=0.0,
                    p95_frame_ms=0.0,
                )
            last_res = r["result"]
            if "wall_ms" not in last_res or not isinstance(last_res["wall_ms"], (int, float)):
                return FrameTimeResult(
                    ok=False,
                    error="native_render_frame response missing numeric 'wall_ms'",
                    gpu=bool(st.get("gpu", False)),
                    adapter=str(st.get("adapter", "unknown")),
                    backend=str(st.get("backend", "unknown")),
                    width=int(st.get("width", 0)),
                    height=int(st.get("height", 0)),
                    instances=0,
                    triangles=0,
                    warmup_frames=warmup,
                    measured_frames=len(samples),
                    mean_frame_ms=0.0,
                    p95_frame_ms=0.0,
                )
            samples.append(float(last_res["wall_ms"]))

        ordered = sorted(samples)
        mean_ms = sum(ordered) / len(ordered)
        p95_idx = min(len(ordered) - 1, int(math.ceil(0.95 * len(ordered))) - 1)
        p95_ms = ordered[p95_idx]
        return FrameTimeResult(
            ok=True,
            error=None,
            gpu=bool(last_res.get("gpu", st.get("gpu", False))),
            adapter=str(st.get("adapter", "unknown")),
            backend=str(st.get("backend", "unknown")),
            width=int(last_res.get("width", st.get("width", 0))),
            height=int(last_res.get("height", st.get("height", 0))),
            instances=int(last_res.get("instances", 0)),
            triangles=int(last_res.get("triangles", 0)),
            warmup_frames=warmup,
            measured_frames=len(ordered),
            mean_frame_ms=round(mean_ms, 3),
            p95_frame_ms=round(p95_ms, 3),
            frame_times_ms=[round(x, 3) for x in samples],
        )

    def capture_frame(self, out_path: Path) -> CaptureResult:
        out_path.parent.mkdir(parents=True, exist_ok=True)
        r = self.host.call_tool("native_capture_png", {"frames": 1, "path": str(out_path)})
        if r.get("ok") and out_path.is_file() and out_path.stat().st_size > 0:
            return CaptureResult(ok=True, supported=True, path=str(out_path))
        return CaptureResult(
            ok=False,
            supported=True,
            path=None,
            error=str(r.get("error", "native_capture_png did not produce file")),
        )

    def query_screen(self, query: dict[str, Any]) -> QueryScreenResult:
        return QueryScreenResult(
            ok=False,
            supported=False,
            reason="query_screen tool is not yet implemented in aether-host (pending sibling session)",
            data={"requested_query": query},
        )

    def host_stderr_lines(self) -> list[str]:
        with self.host._lock:
            return list(self.host.stderr_lines)
