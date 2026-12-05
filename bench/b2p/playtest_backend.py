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
import shutil
import uuid

from .host_client import AetherHostProcess, repo_root

PLAYTEST_FIXED_DT: float = 1.0 / 60.0

_CORE_OBSERVE_TAGS: frozenset[str] = frozenset(
    {
        "player",
        "key",
        "pickup",
        "door",
        "gate",
        "goal",
        "exit",
        "enemy",
        "opponent",
        "bot",
        "crate",
        "bridge",
        "pillar",
        "platform",
        "ledge",
        "cover",
        "spawn_point",
        "destructible",
        "terrain",
        "supply_crate",
        "debris_pile",
        "hut_module",
        "hut_roof",
        "survey_beacon",
        "patrol_drone",
    }
)

_STATE_FLAG_KEYS: tuple[str, ...] = (
    "playable.won",
    "playable.lost",
    "playable.opened",
    "won",
    "lost",
    "door_open",
    "keys_collected",
    "score",
    "eliminations",
    "respawns",
    "player_health",
    "player_damage_taken",
    "ai_attacks",
    "destructible_broken",
    "scrap_collected",
    "power_cell_recovered",
    "hut_modules_placed",
    "hut_roofed",
    "hut_intact",
    "beacon_powered",
    "dust_alert_issued",
    "dust_damage_taken",
    "patrol_damage_taken",
    "patrol_drones_repelled",
    "dust_front_passed",
)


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
    runtime_truncated: bool = False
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
    state_flags_before: dict[str, Any] = field(default_factory=dict)
    state_flags_after: dict[str, Any] = field(default_factory=dict)
    state_deltas: dict[str, float] = field(default_factory=dict)
    won_before: bool = False
    won_after: bool = False
    lost_before: bool = False
    lost_after: bool = False
    playtest_run_summary: dict[str, Any] = field(default_factory=dict)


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
    def inspect_entities(
        self, extra_tags: set[str] | None = None
    ) -> tuple[list[EntityRecord], list[EntityRecord]]:
        """Return `(unified_entities, runtime_entities)` from the live engine."""

    @abstractmethod
    def run_scripted_input(
        self,
        steps: list[dict[str, Any]],
        goal_tag: str | None = None,
        goal_radius: float = 1.5,
        extra_tags: set[str] | None = None,
    ) -> PlaytestRunResult:
        """Execute a deterministic scripted input sequence and report before/after state."""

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


def _parse_runtime_entities(resp: dict[str, Any]) -> tuple[list[EntityRecord], int]:
    out: list[EntityRecord] = []
    if not resp.get("ok"):
        return out, 0
    res = resp.get("result")
    if not isinstance(res, dict):
        return out, 0
    objs = res.get("objects") or []
    total_reported = int(res.get("entities", len(objs) if isinstance(objs, list) else 0))
    if not isinstance(objs, list):
        return out, total_reported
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
    return out, total_reported


def _find_player_pos(entities: list[EntityRecord]) -> tuple[float, float, float] | None:
    for ent in entities:
        if "player" in ent.tags or "player" in ent.name.lower():
            return ent.pos
    return None


def _dist3(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.sqrt((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2)


def _compute_numeric_deltas(before: dict[str, Any], after: dict[str, Any]) -> dict[str, float]:
    deltas: dict[str, float] = {}
    keys = set(before.keys()) | set(after.keys())
    for k in keys:
        vb = before.get(k)
        va = after.get(k)
        if isinstance(vb, bool) or isinstance(va, bool):
            continue
        if isinstance(vb, (int, float)) or isinstance(va, (int, float)):
            b_num = float(vb) if isinstance(vb, (int, float)) else 0.0
            a_num = float(va) if isinstance(va, (int, float)) else 0.0
            deltas[k] = round(a_num - b_num, 4)
    return deltas


class CurrentHostBackend(PlaytestBackend):
    """Adapter implementing `PlaytestBackend` using today's `aether-host` tools."""

    def __init__(self, host: AetherHostProcess) -> None:
        self.host = host
        self.last_runtime_total_count: int = 0
        self.last_runtime_truncated: bool = False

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
                runtime_truncated=False,
                raw=resp,
            )
        unified, runtime = self.inspect_entities()
        rt_total = max(len(runtime), self.last_runtime_total_count)
        return SceneLoadResult(
            ok=True,
            error=None,
            unified_entity_count=len(unified),
            runtime_entity_count=rt_total,
            runtime_hydrated=(rt_total > 0) if len(unified) > 0 else False,
            world_hash=self._world_hash(),
            runtime_truncated=self.last_runtime_truncated,
            raw=resp.get("result", {}) if isinstance(resp.get("result"), dict) else {},
        )

    def inspect_entities(
        self, extra_tags: set[str] | None = None
    ) -> tuple[list[EntityRecord], list[EntityRecord]]:
        sg_resp = self.host.call_tool("native_scene_graph", {"action": "inspect"})
        unified = _parse_unified_entities(sg_resp)

        obs_resp = self.host.call_tool("observe", {"limit": 64, "compact": False})
        runtime_list, total_reported = _parse_runtime_entities(obs_resp)
        merged: dict[str, EntityRecord] = {e.entity_id: e for e in runtime_list}

        # `observe` caps `limit` at 64 without an offset cursor (dispatch.rs:1234).
        # When runtime world has >64 entities, query by each gameplay/spec tag and merge.
        if total_reported > len(merged):
            query_tags = set(_CORE_OBSERVE_TAGS)
            if extra_tags:
                query_tags.update(t.lower() for t in extra_tags)
            for tag in sorted(query_tags):
                tr = self.host.call_tool("observe", {"tag": tag, "limit": 64, "compact": False})
                t_ents, _ = _parse_runtime_entities(tr)
                for ent in t_ents:
                    merged.setdefault(ent.entity_id, ent)

        self.last_runtime_total_count = total_reported
        self.last_runtime_truncated = total_reported > len(merged)
        return unified, list(merged.values())

    def _read_state_flags(self) -> dict[str, Any]:
        flags: dict[str, Any] = {}
        for key in _STATE_FLAG_KEYS:
            r = self.host.call_tool("bb_get", {"key": key})
            if r.get("ok") and isinstance(r.get("result"), dict):
                val = r["result"].get("value")
                if val is not None:
                    flags[key] = val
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
        extra_tags: set[str] | None = None,
    ) -> PlaytestRunResult:
        unified_before, runtime_before = self.inspect_entities(extra_tags=extra_tags)
        entities_before = runtime_before if runtime_before else unified_before
        runtime_hydrated = max(len(runtime_before), self.last_runtime_total_count) > 0
        hash_before = self._world_hash()
        start_pos = _find_player_pos(entities_before)
        flags_before = self._read_state_flags()
        won_before = bool(flags_before.get("playable.won") or flags_before.get("won"))
        lost_before = bool(flags_before.get("playable.lost") or flags_before.get("lost"))

        step_errors: list[str] = []
        step_log: list[dict[str, Any]] = []

        for idx, step in enumerate(steps):
            op = str(step.get("op", ""))
            repeat = int(step.get("repeat", 1))
            for rep in range(repeat):
                if op == "set_camera":
                    cam_args = {k: v for k, v in step.items() if k in ("x", "y", "z", "yaw", "pitch")}
                    r = self.host.call_tool("set_camera", cam_args)
                elif op == "set_control_mode":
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

        unified_after, runtime_after = self.inspect_entities(extra_tags=extra_tags)
        entities_after = runtime_after if runtime_after else unified_after
        hash_after = self._world_hash()
        end_pos = _find_player_pos(entities_after)
        moved_m = _dist3(start_pos, end_pos) if (start_pos and end_pos) else 0.0

        flags_after = self._read_state_flags()
        # Win and lose come strictly from game state flags, never inferred from goal distance.
        won_after = bool(flags_after.get("playable.won") or flags_after.get("won"))
        lost_after = bool(flags_after.get("playable.lost") or flags_after.get("lost"))
        deltas = _compute_numeric_deltas(flags_before, flags_after)

        goal_dist: float | None = None
        if goal_tag:
            cg = self.host.call_tool(
                "check_goal",
                {"player_tag": "player", "goal_tag": goal_tag, "radius": float(goal_radius)},
            )
            if cg.get("ok") and isinstance(cg.get("result"), dict):
                goal_dist = float(cg["result"].get("dist", 9999.0))

        # Also invoke the integration-branch deterministic `playtest_run` over UnifiedScene
        # so real AABB collision, events, tick hashes, and frame/memory telemetry are recorded.
        playtest_summary: dict[str, Any] = {}
        inputs, ticks, dt = _steps_to_playtest_timeline(steps)
        if ticks > 0:
            pr = self.host.call_tool(
                "playtest_run",
                {
                    "scene": "current",
                    "ticks": ticks,
                    "dt": dt,
                    "seed": 42,
                    "player_speed": 8.0,
                    "goal_radius": float(goal_radius),
                    "inputs": inputs,
                    # playtest_run requires at least one assertion; this neutral one only
                    # records the outcome, it does not judge the run.
                    "assertions": [{"kind": "outcome", "expected": "playing"}],
                },
            )
            if pr.get("ok") and isinstance(pr.get("result"), dict):
                pres = pr["result"]
                playtest_summary = {
                    "ok": True,
                    "outcome": pres.get("outcome"),
                    "world_hash": pres.get("world_hash"),
                    "ticks": ticks,
                    "events_count": len(pres.get("events") or []),
                    "events_sample": (pres.get("events") or [])[:10],
                    "final_entity_count": len(pres.get("final_entities") or []),
                    "frame_time_stats": pres.get("frame_time_stats"),
                    "memory_stats": pres.get("memory_stats"),
                }
            else:
                playtest_summary = {"ok": False, "error": str(pr.get("error", "playtest_run failed"))}

        return PlaytestRunResult(
            ok=len(step_errors) == 0,
            error="; ".join(step_errors) if step_errors else None,
            runtime_hydrated=runtime_hydrated,
            world_hash_before=hash_before,
            world_hash_after=hash_after,
            player_start_pos=start_pos,
            player_end_pos=end_pos,
            player_moved_m=round(moved_m, 4),
            won=won_after,
            lost=lost_after,
            goal_dist=round(goal_dist, 4) if goal_dist is not None else None,
            state_flags=flags_after,
            entities_before=entities_before,
            entities_after=entities_after,
            step_errors=step_errors,
            step_log=step_log,
            state_flags_before=flags_before,
            state_flags_after=flags_after,
            state_deltas=deltas,
            won_before=won_before,
            won_after=won_after,
            lost_before=lost_before,
            lost_after=lost_after,
            playtest_run_summary=playtest_summary,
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
        # Use integration-branch `capture_frame` (sandboxed under evidence/agent/eyes/),
        # using a unique per-capture subfolder so concurrent runs never delete each other's files.
        tmp_rel = f"evidence/agent/eyes/b2p_tmp/cap_{uuid.uuid4().hex[:12]}/frame.png"
        tmp_abs = repo_root() / tmp_rel
        try:
            r = self.host.call_tool(
                "capture_frame",
                {"camera": "active", "width": 640, "height": 360, "frames": 1, "path": tmp_rel},
            )
            if r.get("ok") and tmp_abs.is_file() and tmp_abs.stat().st_size > 0:
                shutil.copy2(tmp_abs, out_path)
                return CaptureResult(ok=True, supported=True, path=str(out_path))
        finally:
            if tmp_abs.is_file():
                try:
                    tmp_abs.unlink()
                except OSError:
                    pass
            try:
                tmp_abs.parent.rmdir()
            except OSError:
                pass
            try:
                tmp_abs.parent.parent.rmdir()
            except OSError:
                pass

        # Fallback to native_capture_png if capture_frame failed
        r2 = self.host.call_tool("native_capture_png", {"frames": 1, "path": str(out_path)})
        if r2.get("ok") and out_path.is_file() and out_path.stat().st_size > 0:
            return CaptureResult(ok=True, supported=True, path=str(out_path))
        return CaptureResult(
            ok=False,
            supported=True,
            path=None,
            error=str(r2.get("error", "capture_frame and native_capture_png did not produce file")),
        )

    def query_screen(self, query: dict[str, Any]) -> QueryScreenResult:
        r = self.host.call_tool(
            "query_screen",
            {
                "camera": str(query.get("camera", "active")),
                "width": int(query.get("width", 640)),
                "height": int(query.get("height", 360)),
                "min_coverage_pct": float(query.get("min_coverage_pct", 0.0)),
            },
        )
        if r.get("ok") and isinstance(r.get("result"), dict):
            res = r["result"]
            ents = res.get("entities") or []
            return QueryScreenResult(
                ok=True,
                supported=True,
                reason="ok",
                data={
                    "source": res.get("source"),
                    "visible_count": int(res.get("visible_count", len(ents))),
                    "frame_ms": res.get("frame_ms"),
                    "visible_names": [str(e.get("name", "")) for e in ents[:32] if isinstance(e, dict)],
                },
            )
        return QueryScreenResult(
            ok=False,
            supported=False,
            reason=str(r.get("error", "query_screen call failed")),
            data={"requested_query": query},
        )

    def host_stderr_lines(self) -> list[str]:
        with self.host._lock:
            return list(self.host.stderr_lines)



class PlaytestToolsBackend(CurrentHostBackend):
    """Adapter implementing `PlaytestBackend` via the dedicated headless playtest and eyes tools:
    - `run_scripted_input` -> `playtest_run` (single canonical `sim::step_sim_tick`)
    - `capture_frame` -> `capture_frame`
    - `query_screen` -> `query_screen`
    """

    def run_scripted_input(
        self,
        steps: list[dict[str, Any]],
        goal_tag: str | None = None,
        goal_radius: float = 1.5,
        extra_tags: set[str] | None = None,
    ) -> PlaytestRunResult:
        unified_before, runtime_before = self.inspect_entities(extra_tags=extra_tags)
        entities_before = runtime_before if runtime_before else unified_before
        runtime_hydrated = max(len(runtime_before), self.last_runtime_total_count) > 0
        hash_before = self._world_hash()
        start_pos = _find_player_pos(entities_before)
        flags_before = self._read_state_flags()
        won_before = bool(flags_before.get("playable.won") or flags_before.get("won"))
        lost_before = bool(flags_before.get("playable.lost") or flags_before.get("lost"))

        inputs, total_ticks, dt = _steps_to_playtest_timeline(steps)
        resp = self.host.call_tool(
            "playtest_run",
            {
                "scene": "current",
                "ticks": total_ticks,
                "dt": dt,
                "seed": 1,
                "goal_radius": float(goal_radius),
                "inputs": inputs,
                "assertions": [
                    {"kind": "entity_exists", "entity": "player", "expected": True}
                ],
            },
        )
        if not resp.get("ok") or not isinstance(resp.get("result"), dict):
            err = str(resp.get("error", "playtest_run failed"))
            return PlaytestRunResult(
                ok=False,
                error=err,
                runtime_hydrated=runtime_hydrated,
                world_hash_before=hash_before,
                world_hash_after=hash_before,
                player_start_pos=start_pos,
                player_end_pos=start_pos,
                player_moved_m=0.0,
                won=won_before,
                lost=lost_before,
                goal_dist=None,
                state_flags=flags_before,
                entities_before=entities_before,
                entities_after=entities_before,
                step_errors=[err],
                step_log=[{"op": "playtest_run", "ok": False, "error": err}],
                state_flags_before=flags_before,
                state_flags_after=flags_before,
                state_deltas={},
                won_before=won_before,
                won_after=won_before,
                lost_before=lost_before,
                lost_after=lost_before,
            )

        res = resp["result"]
        entities_after: list[EntityRecord] = []
        for fe in res.get("final_entities") or []:
            if not isinstance(fe, dict):
                continue
            pos_raw = fe.get("position") or [0.0, 0.0, 0.0]
            pos = (
                float(pos_raw[0]) if len(pos_raw) > 0 else 0.0,
                float(pos_raw[1]) if len(pos_raw) > 1 else 0.0,
                float(pos_raw[2]) if len(pos_raw) > 2 else 0.0,
            )
            tags = [str(t).lower() for t in (fe.get("tags") or [])]
            entities_after.append(
                EntityRecord(
                    entity_id=str(fe.get("id", "")),
                    name=str(fe.get("name", "")),
                    tags=tags,
                    pos=pos,
                    source="playtest",
                )
            )

        end_pos = _find_player_pos(entities_after)
        moved_m = _dist3(start_pos, end_pos) if (start_pos and end_pos) else 0.0
        hash_after = str(res.get("world_hash") or "")
        flags_after = dict(res.get("game_vars") or {})
        outcome = str(res.get("outcome") or "playing").lower()
        won_after = bool(flags_after.get("playable.won") or flags_after.get("won") or outcome == "won")
        lost_after = bool(flags_after.get("playable.lost") or flags_after.get("lost") or outcome == "lost")
        deltas = _compute_numeric_deltas(flags_before, flags_after)

        goal_dist: float | None = None
        if goal_tag and end_pos is not None:
            g_tag = goal_tag.lower()
            for ent in entities_after:
                if g_tag in ent.tags or g_tag in ent.name.lower():
                    d = _dist3(end_pos, ent.pos)
                    goal_dist = d if goal_dist is None else min(goal_dist, d)

        return PlaytestRunResult(
            ok=True,
            error=None,
            runtime_hydrated=runtime_hydrated,
            world_hash_before=hash_before,
            world_hash_after=hash_after,
            player_start_pos=start_pos,
            player_end_pos=end_pos,
            player_moved_m=round(moved_m, 4),
            won=won_after,
            lost=lost_after,
            goal_dist=round(goal_dist, 4) if goal_dist is not None else None,
            state_flags=flags_after,
            entities_before=entities_before,
            entities_after=entities_after,
            step_errors=[],
            step_log=[{"op": "playtest_run", "ok": True, "ticks": total_ticks, "dt": dt}],
            state_flags_before=flags_before,
            state_flags_after=flags_after,
            state_deltas=deltas,
            won_before=won_before,
            won_after=won_after,
            lost_before=lost_before,
            lost_after=lost_after,
        )

    def capture_frame(self, out_path: Path) -> CaptureResult:
        out_path.parent.mkdir(parents=True, exist_ok=True)
        path_arg = str(out_path)
        try:
            rel = out_path.resolve().relative_to(Path.cwd().resolve())
            path_arg = rel.as_posix()
        except Exception:
            pass
        r = self.host.call_tool("capture_frame", {"frames": 1, "path": path_arg})
        if r.get("ok") and out_path.is_file() and out_path.stat().st_size > 0:
            return CaptureResult(ok=True, supported=True, path=str(out_path))
        return CaptureResult(
            ok=False,
            supported=True,
            path=None,
            error=str(r.get("error", "capture_frame did not produce file")),
        )

    def query_screen(self, query: dict[str, Any]) -> QueryScreenResult:
        args: dict[str, Any] = {}
        if "min_coverage_pct" in query:
            args["min_coverage_pct"] = float(query["min_coverage_pct"])
        r = self.host.call_tool("query_screen", args)
        if r.get("ok") and isinstance(r.get("result"), dict):
            return QueryScreenResult(
                ok=True,
                supported=True,
                reason="ok",
                data=r["result"],
            )
        return QueryScreenResult(
            ok=False,
            supported=True,
            reason=str(r.get("error", "query_screen failed")),
            data={"requested_query": query},
        )

def _steps_to_playtest_timeline(
    steps: list[dict[str, Any]],
    dt: float = PLAYTEST_FIXED_DT,
) -> tuple[list[dict[str, Any]], int, float]:
    """Convert B2P step list into deterministic `playtest_run` `(inputs, ticks, dt)`.

    Carries fractional tick remainders across repeats and steps so repeated sub-tick
    intervals (e.g., 0.0625 s * 56 = 3.5 s at 1/60 s) sum to exact tick counts (210)
    without per-repeat rounding drift.
    """
    tick = 0
    elapsed_s = 0.0
    yaw_deg = 0.0
    held_keys: set[str] = set()
    inputs: list[dict[str, Any]] = []
    for step in steps:
        op = str(step.get("op", ""))
        repeat = int(step.get("repeat", 1))
        for _ in range(repeat):
            if op == "set_camera":
                if "yaw" in step:
                    yaw_deg = math.degrees(float(step["yaw"]))
            elif op == "inject_key":
                k = str(step.get("key", ""))
                if step.get("down", True):
                    held_keys.add(k)
                else:
                    held_keys.discard(k)
            elif op == "sim_step":
                secs = float(step.get("seconds", dt))
                elapsed_s += secs
                target_tick = int(round(elapsed_s / dt))
                n_ticks = max(0, target_tick - tick)
                if n_ticks > 0 and held_keys:
                    keys_sorted = sorted(held_keys)
                    yaw_r = round(yaw_deg, 4)
                    if (
                        inputs
                        and inputs[-1]["end_tick"] == tick
                        and inputs[-1]["keys"] == keys_sorted
                        and inputs[-1]["yaw_deg"] == yaw_r
                    ):
                        inputs[-1]["end_tick"] = tick + n_ticks
                    else:
                        inputs.append(
                            {
                                "start_tick": tick,
                                "end_tick": tick + n_ticks,
                                "keys": keys_sorted,
                                "yaw_deg": yaw_r,
                            }
                        )
                tick += n_ticks
    total_ticks = min(tick if (tick > 0 or elapsed_s <= 0.0) else 1, 100_000)
    return inputs, total_ticks, dt
