"""Brief to Playable (Pillar B) benchmark package for Aether Engine.

Python 3.12 standard library only — zero external dependencies.
"""

from __future__ import annotations

__all__ = [
    "B2P_SCHEMA_VERSION",
    "BANNED_SHORTCUT_TOOLS",
    "WIN_FLAG_BB_KEYS",
]

B2P_SCHEMA_VERSION = 1

# Shortcut / keyword-template / stub tools banned from B2P runs.
# See AG_BRIEF.md and docs/MASTER_PLAN.md (Law 8, Phase 0 item 4).
BANNED_SHORTCUT_TOOLS: frozenset[str] = frozenset(
    {
        "boot_playable",
        "run_plan",
        "ship_playable",
        "plan_play",
        "build_win",
        "lane_win",
        "skill_latch",
        "native_agent_build_game",
        "native_load_template",
        "compose",
    }
)

# Suffixes of stub tools that return constants or one-shot shortcuts.
BANNED_TOOL_SUFFIXES: tuple[str, ...] = ("_latch", "_seal", "_card")

# Blackboard keys that a driver must never write directly to fake a win/state.
WIN_FLAG_BB_KEYS: frozenset[str] = frozenset(
    {
        "playable.won",
        "playable.lost",
        "playable.opened",
        "playable.gated",
        "playable.timeup",
        "won",
        "lost",
        "win",
        "door_open",
        "keys_collected",
        "score",
        "eliminations",
        "destructible_broken",
        "passed",
    }
)
