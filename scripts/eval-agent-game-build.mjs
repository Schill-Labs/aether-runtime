/**
 * Agent game-build eval harness — hard done-gate + nav/physics enrichment.
 * Loop: goal → plan/run_plan → playable win (check_goal) → recorded command_log
 *      + enrichment: pathfind/path_follow/enable_physics → world_hash → inject_key.
 *
 * Uses tools.json + evals/fixtures + cargo Rust ToolRuntime tests (no GPL).
 * Scorecard `agent_game_build` stays unwon unless measured (do not flip here).
 */
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, writeFileSync, mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { cases, loadFixture } from '../evals/agent-game-build.eval.mjs'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

function toolNamesFromSchema() {
  const tools = JSON.parse(readFileSync(join(root, 'public/agent/tools.json'), 'utf8'))
  return new Set(tools.map((t) => t.function.name))
}

function checkFixtureTools(fixture, schemaTools) {
  const missing = (fixture.required_tools || []).filter((t) => !schemaTools.has(t))
  return { ok: missing.length === 0, missing }
}

function competitiveClaims(fixture) {
  return {
    beats: fixture.competitive?.beats ?? [],
    axes: fixture.competitive?.axes ?? [],
    invented: fixture.competitive?.invented ?? [],
    note:
      'Aether: zero-install + invented playable loop (check_goal) + native nav/physics. Unity/Unreal/Bevy: editor/MCP/compile tax.',
  }
}

function runRustEval() {
  return execFileSync(
    'cargo',
    ['test', '-p', 'aether-agent', '--test', 'eval_game_build', '--', '--nocapture'],
    { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  )
}

function readJson(path) {
  return JSON.parse(readFileSync(path, 'utf8'))
}

const schemaTools = toolNamesFromSchema()
assert.equal(schemaTools.has('check_goal'), true, 'check_goal must be in tools.json')
for (const t of ['pathfind', 'path_follow', 'enable_physics', 'rebuild_nav']) {
  assert.equal(schemaTools.has(t), true, `${t} must be in tools.json for enrichment`)
}

const fixtureFiles = readdirSync(join(root, 'evals/fixtures')).filter((f) => f.endsWith('.json'))
assert.equal(fixtureFiles.length >= 4, true)

const results = []
for (const c of cases) {
  const fixture = loadFixture(c.fixture)
  const tools = checkFixtureTools(fixture, schemaTools)
  results.push({
    id: fixture.id,
    hard_gate: !!fixture.hard_gate,
    enrichment: !!fixture.enrichment,
    tools_present: tools.ok,
    tools_missing_from_schema: tools.missing,
    competitive: competitiveClaims(fixture),
    phases: fixture.phases,
  })
  assert.equal(tools.ok, true, `${fixture.id}: missing schema tools ${tools.missing}`)
}

let rustOut = ''
let rustPass = false
try {
  rustOut = runRustEval()
  rustPass = /test result: ok/.test(rustOut)
} catch (err) {
  rustOut = String(err.stdout || '') + String(err.stderr || err.message)
  rustPass = false
}

const hardRecordingPath = join(root, 'evals/recordings/orb-rush-full-game.json')
const hardRecordingOk =
  existsSync(hardRecordingPath) && readJson(hardRecordingPath).won === true

const enrichRecordingPath = join(root, 'evals/recordings/nav-physics-playable.json')
const enrichRecording = existsSync(enrichRecordingPath) ? readJson(enrichRecordingPath) : null
const enrichRecordingOk =
  !!enrichRecording &&
  enrichRecording.pass === true &&
  enrichRecording.scorecard_agent_game_build_beats_all === false

const hardGates = results.filter((r) => r.hard_gate)
const enrichments = results.filter((r) => r.enrichment)
assert.equal(hardGates.length >= 1, true, 'at least one hard_gate fixture required')
assert.equal(enrichments.length >= 1, true, 'at least one enrichment fixture required')

// Honesty: catalog defaults must not claim agent_game_build complete.
const catalogSrc = readFileSync(join(root, 'crates/aether-agent/src/catalog.rs'), 'utf8')
assert.match(catalogSrc, /agent_game_build:\s*0\.55/)
assert.match(catalogSrc, /"agent_game_build_complete"/)
const scorecardSrc = readFileSync(join(root, 'src/engine/perf/Scorecard.ts'), 'utf8')
assert.match(scorecardSrc, /agentGameBuild:\s*0\.55/)

const report = {
  eval: 'agent-game-build',
  protocol: 'aether.agent.v1',
  done_gate: 'market-takeover agents fully build a playable game',
  loop: 'goal → run_plan → character drive → check_goal win → command_log (+ nav/physics enrichment)',
  cases: results,
  rust_eval_pass: rustPass,
  recording_pass: hardRecordingOk,
  enrichment_recording_pass: enrichRecordingOk,
  schema_tool_count: schemaTools.size,
  invented: ['check_goal', 'tag_driven_pawn_on_sim_step', 'command_log_recording'],
  enrichment: ['pathfind', 'path_follow', 'enable_physics', 'impulse', 'world_hash', 'inject_key'],
  scorecard_honesty: {
    agent_game_build_default: 0.55,
    agent_game_build_complete_in_loses_at: true,
    note: 'Fixture/enrichment pass ≠ scorecard full win',
  },
  vs_competitors: {
    aether_wins: [
      'zero_install_browser',
      'no_mcp_sidecar',
      'llm_tool_schemas_in_engine',
      'closed_loop_world_hash_undo',
      'plan_run_plan_offline',
      'check_goal_playable_win',
      'native_path_follow_soa_impulse',
    ],
    unity: 'editor Play Mode + MCP bridge still gate autonomy',
    unreal: 'PIE/editor waits + weak AI validation',
    bevy: 'compile-time iteration tax; no first-class LLM playable loop',
  },
  pass:
    rustPass &&
    hardRecordingOk &&
    enrichRecordingOk &&
    results.every((r) => r.tools_present) &&
    hardGates.every((r) => r.tools_present),
}

const outDir = join(root, 'evals/recordings')
mkdirSync(outDir, { recursive: true })
writeFileSync(join(outDir, 'eval-report.json'), JSON.stringify(report, null, 2) + '\n')

console.log(JSON.stringify(report, null, 2))
if (rustOut && !rustPass) {
  console.error(rustOut.slice(-4000))
}
if (!report.pass) process.exit(1)
