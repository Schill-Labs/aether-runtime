#!/usr/bin/env bash
# CI-friendly agent game-build eval (MIT OR Apache-2.0 — not Unity Test Framework).
# Exit 0 only when hard-gate + nav/physics enrichment recordings pass and
# scorecard agent_game_build beats_all (ZERO-LOSE).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

echo "[ci-eval-game-build] cargo + npm harness"
npm run eval:game-build

HARD="$ROOT/evals/recordings/orb-rush-full-game.json"
ENRICH="$ROOT/evals/recordings/nav-physics-playable.json"
REPORT="$ROOT/evals/recordings/eval-report.json"

test -f "$HARD"
test -f "$ENRICH"
test -f "$REPORT"

node --input-type=module <<'EOF'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
const root = process.cwd()
const hard = JSON.parse(readFileSync(join(root, 'evals/recordings/orb-rush-full-game.json'), 'utf8'))
const enrich = JSON.parse(readFileSync(join(root, 'evals/recordings/nav-physics-playable.json'), 'utf8'))
const report = JSON.parse(readFileSync(join(root, 'evals/recordings/eval-report.json'), 'utf8'))
if (hard.won !== true) throw new Error('hard-gate recording won!=true')
if (enrich.pass !== true) throw new Error('enrichment recording pass!=true')
if (enrich.scorecard_agent_game_build_beats_all !== true) {
  throw new Error('ZERO-LOSE: enrichment must reflect scorecard agent_game_build beats_all')
}
if (hard.scorecard_agent_game_build_beats_all !== true) {
  throw new Error('ZERO-LOSE: hard-gate recording must claim beats_all')
}
if (report.pass !== true) throw new Error('eval-report pass!=true')
if (report.scorecard?.agent_game_build_default !== 1.0) {
  throw new Error('ZERO-LOSE: expected agent_game_build default 1.0')
}
if (report.scorecard?.agent_game_build_beats_all !== true) {
  throw new Error('ZERO-LOSE: expected agent_game_build_beats_all true')
}
console.log('[ci-eval-game-build] ok', {
  hard_gate: hard.id,
  enrichment: enrich.id,
  schema_tools: report.schema_tool_count,
  agent_game_build_beats_all: true,
})
EOF
