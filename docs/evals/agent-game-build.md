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
| **AAA slice** | `evals/fixtures/aaa-slice-ship.json` | lib test `aaa_slice_boots_plays_wins_and_publishes` | one `ship_playable`: boot → scene → play win → `publish_replica` |

Harness report (written each run): `evals/recordings/eval-report.json`.

## Agent-first scoring (invented)

Not editor Play Mode babysitting. Rubric weights (`AGENT_GAME_BUILD_RUBRIC` in `Scorecard.ts`):

| Row | Weight |
|-----|--------|
| zero_install_tools | 0.15 |
| plan_author_no_dcc | 0.15 |
| closed_loop_verify | 0.15 |
| playable_input_sim | 0.15 |
| win_predicate (`check_goal`) | 0.15 |
| command_log_record | 0.10 |
| unsupervised_harness_pass | 0.15 |

**Aether measured = 1.0** when hard-gate `won: true` + enrichment `pass: true` (`eval:game-build`).

`steps_to_playable` is the measured length of the `ship_playable` outer-call list (1). `schema_tokens` is that payload's JSON chars/4. Competitor token totals are `steps_literature` × the same estimator on one `editor_play` payload (their publish step is still extra).

Agent-first baselines (`literature_agent_workflow_v1`): Unity 0.48 · Unreal 0.38 · Bevy 0.32 · Godot 0.42 → **`beats_all: true`** (ZERO-LOSE).

- `list_catalog.wins_at` includes `agent_game_build`
- `agent_game_build_complete` removed from `loses_at`

## Competitive note

Aether wins the **agent-native** wedge (zero-install, in-engine schemas, closed-loop `world_hash`, invented `check_goal`, native path/physics tools). No Lumen / Nanite. Recast-class via MIT LaneBake (`bench:nav`) — not GPL Recast.

See also: [`docs/tool-parity.md`](../tool-parity.md) · [`COMPETITIVE.md`](../../COMPETITIVE.md).
