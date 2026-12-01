/**
 * Agent game-build eval harness — hard done-gate for market takeover.
 * Loop: goal → plan/run_plan → playable win (check_goal) → recorded command_log.
 *
 * Uses tools.json + evals/fixtures + cargo Rust ToolRuntime tests (no GPL).
 */
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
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
      'Aether: zero-install + invented playable loop (check_goal). Unity/Unreal/Bevy: editor/MCP/compile tax.',
  }
}

function runRustEval() {
  return execFileSync(
    'cargo',
    ['test', '-p', 'aether-agent', '--test', 'eval_game_build', '--', '--nocapture'],
    { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  )
}

const schemaTools = toolNamesFromSchema()
assert.equal(schemaTools.has('check_goal'), true, 'check_goal must be in tools.json')

const fixtureFiles = readdirSync(join(root, 'evals/fixtures')).filter((f) => f.endsWith('.json'))
assert.equal(fixtureFiles.length >= 3, true)

const results = []
for (const c of cases) {
  const fixture = loadFixture(c.fixture)
  const tools = checkFixtureTools(fixture, schemaTools)
  results.push({
    id: fixture.id,
    hard_gate: !!fixture.hard_gate,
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

const recordingPath = join(root, 'evals/recordings/orb-rush-full-game.json')
const recordingOk =
  existsSync(recordingPath) &&
  JSON.parse(readFileSync(recordingPath, 'utf8')).won === true

const hardGates = results.filter((r) => r.hard_gate)
assert.equal(hardGates.length >= 1, true, 'at least one hard_gate fixture required')

const report = {
  eval: 'agent-game-build',
  protocol: 'aether.agent.v1',
  done_gate: 'market-takeover agents fully build a playable game',
  loop: 'goal → run_plan → character drive → check_goal win → command_log record',
  cases: results,
  rust_eval_pass: rustPass,
  recording_pass: recordingOk,
  schema_tool_count: schemaTools.size,
  invented: ['check_goal', 'tag_driven_pawn_on_sim_step', 'command_log_recording'],
  vs_competitors: {
    aether_wins: [
      'zero_install_browser',
      'no_mcp_sidecar',
      'llm_tool_schemas_in_engine',
      'closed_loop_world_hash_undo',
      'plan_run_plan_offline',
      'check_goal_playable_win',
    ],
    unity: 'editor Play Mode + MCP bridge still gate autonomy',
    unreal: 'PIE/editor waits + weak AI validation',
    bevy: 'compile-time iteration tax; no first-class LLM playable loop',
  },
  pass:
    rustPass &&
    recordingOk &&
    results.every((r) => r.tools_present) &&
    hardGates.every((r) => r.tools_present),
}

console.log(JSON.stringify(report, null, 2))
if (rustOut && !rustPass) {
  console.error(rustOut.slice(-4000))
}
if (!report.pass) process.exit(1)
