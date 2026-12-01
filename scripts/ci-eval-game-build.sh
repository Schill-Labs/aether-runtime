#!/usr/bin/env bash
# CI-friendly agent game-build eval (MIT OR Apache-2.0 — not Unity Test Framework).
# Exit 0 only when hard-gate + nav/physics enrichment recordings pass.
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
if (enrich.scorecard_agent_game_build_beats_all !== false) {
  throw new Error('honesty: enrichment must not claim scorecard agent_game_build win')
}
if (report.pass !== true) throw new Error('eval-report pass!=true')
if (report.scorecard_honesty?.agent_game_build_default !== 0.55) {
  throw new Error('honesty: expected agent_game_build default 0.55')
}
console.log('[ci-eval-game-build] ok', {
  hard_gate: hard.id,
  enrichment: enrich.id,
  schema_tools: report.schema_tool_count,
})
EOF
