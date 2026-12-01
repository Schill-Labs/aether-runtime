# Agent game-build eval

Evidence for market-takeover item 2: agents author + playtest a playable loop in Aether without Unity/Unreal editor babysitting.

Protocol: `aether.agent.v1` · License: MIT OR Apache-2.0 · Invented loops (not Unity Test Framework).

## How to run

```bash
# Primary (CI-friendly)
npm run eval:game-build
# or
bash scripts/ci-eval-game-build.sh

# Rust only
cargo test -p aether-agent --test eval_game_build
```

## Loops

| Kind | Fixture | Recording | Pass means |
|------|---------|-----------|------------|
| **Hard gate** | `evals/fixtures/orb-rush-full-game.json` | `evals/recordings/orb-rush-full-game.json` | `run_plan` → character drive → `check_goal` **won** + `command_log` |
| **Enrichment** | `evals/fixtures/nav-physics-playable.json` | `evals/recordings/nav-physics-playable.json` | `pathfind` / `path_follow` / `enable_physics` / `impulse` → `world_hash` moves → `inject_key` |
| Smoke | neon-arena / compose-yard | (via Rust tests) | author + undo/hash verify |

Harness report (written each run): `evals/recordings/eval-report.json`.

## Scorecard honesty

Enrichment + hard-gate fixture pass **do not** flip `scorecard.agent_game_build` to beat Unity/Unreal/Bevy/Godot.

- Default index stays **0.55** (Unity literature baseline 0.7 → still lose)
- `list_catalog.loses_at` keeps `agent_game_build_complete` until a measured unsupervised agent loop warrants otherwise
- Enrichment recording asserts `scorecard_agent_game_build_beats_all: false`

## Competitive note

Aether wins the **agent-native** wedge (zero-install, in-engine schemas, closed-loop `world_hash`, invented `check_goal`, native path/physics tools). No Lumen / Nanite / full Recast claims.

See also: [`docs/tool-parity.md`](../tool-parity.md) · [`COMPETITIVE.md`](../../COMPETITIVE.md).
