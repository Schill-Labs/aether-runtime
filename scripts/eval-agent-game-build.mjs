/**
 * Agent game-build eval harness.
 * Loop: goal → plan/run_plan|compose → scenes → world_hash/undo → playable criteria.
 *
 * Uses tools.json + evals/fixtures + cargo Rust ToolRuntime tests (no GPL).
 */
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { cases, loadFixture } from '../evals/agent-game-build.eval.mjs'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

function toolNamesFromSchema() {
  const tools = JSON.parse(readFileSync(join(root, 'public/agent/tools.json'), 'utf8'))
  return new Set(tools.map((t) => t.function.name))
}

/** Tools still required for a full playable game that native Track B lacks. */
const FULL_GAME_REQUIRED = [
  'query',
  'inspect_entity',
  'enable_physics',
  'impulse',
  'set_control_mode',
  'pathfind',
  'path_follow',
  'attach_patrol',
  'rebuild_nav',
  'navmesh_path',
  'flow_build',
  'flow_follow',
  'attach_script',
  'command_log',
  'editor_export',
]

function checkFixtureTools(fixture, schemaTools) {
  const missing = (fixture.required_tools || []).filter((t) => !schemaTools.has(t))
  return { ok: missing.length === 0, missing }
}

function competitiveClaims(fixture) {
  return {
    beats: fixture.competitive?.beats ?? [],
    axes: fixture.competitive?.axes ?? [],
    note:
      'Aether: zero-install + in-page tools + closed-loop verify. Unity/Unreal/Bevy: editor/MCP/compile tax.',
  }
}

function runRustEval() {
  const out = execFileSync(
    'cargo',
    ['test', '-p', 'aether-agent', '--test', 'eval_game_build', '--', '--nocapture'],
    { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  )
  return out
}

const schemaTools = toolNamesFromSchema()
const fixtureFiles = readdirSync(join(root, 'evals/fixtures')).filter((f) => f.endsWith('.json'))
assert.equal(fixtureFiles.length >= 2, true)

const results = []
for (const c of cases) {
  const fixture = loadFixture(c.fixture)
  const tools = checkFixtureTools(fixture, schemaTools)
  results.push({
    id: fixture.id,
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

const report = {
  eval: 'agent-game-build',
  protocol: 'aether.agent.v1',
  loop: 'goal → plan/run_plan|compose → scenes → world_hash/undo → playable criteria',
  cases: results,
  rust_eval_pass: rustPass,
  schema_tool_count: schemaTools.size,
  full_game_gaps: FULL_GAME_REQUIRED,
  vs_competitors: {
    aether_wins: [
      'zero_install_browser',
      'no_mcp_sidecar',
      'llm_tool_schemas_in_engine',
      'closed_loop_world_hash_undo',
      'plan_run_plan_offline',
    ],
    unity: 'MCP bridge + editor clicks still gate autonomy',
    unreal: 'editor waits + weak AI validation of scene edits',
    bevy: 'compile-time iteration tax; no first-class LLM tool surface',
  },
  pass: rustPass && results.every((r) => r.tools_present),
}

console.log(JSON.stringify(report, null, 2))
if (rustOut && !rustPass) {
  console.error(rustOut.slice(-4000))
}
if (!report.pass) process.exit(1)
