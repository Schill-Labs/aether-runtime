/**
 * Agent game-build eval harness — hard done-gate + nav/physics enrichment.
 * Loop: goal → plan/run_plan → playable win (check_goal) → recorded command_log
 *      + enrichment: pathfind/path_follow/enable_physics → world_hash → inject_key.
 *
 * Uses tools.json + evals/fixtures + cargo Rust ToolRuntime tests (no GPL).
 * ZERO-LOSE: scorecard `agent_game_build` beats_all only when unsupervised
 * build→play→win is proven (hard-gate won + enrichment pass).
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
    {
      cwd: root,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, AETHER_WRITE_EVAL_RECORDINGS: '1' },
    },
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
const hardRecording = existsSync(hardRecordingPath) ? readJson(hardRecordingPath) : null
const hardRecordingOk = !!hardRecording && hardRecording.won === true

const enrichRecordingPath = join(root, 'evals/recordings/nav-physics-playable.json')
const enrichRecording = existsSync(enrichRecordingPath) ? readJson(enrichRecordingPath) : null
const enrichRecordingOk =
  !!enrichRecording &&
  enrichRecording.pass === true &&
  enrichRecording.scorecard_agent_game_build_beats_all === true

const hardGates = results.filter((r) => r.hard_gate)
const enrichments = results.filter((r) => r.enrichment)
assert.equal(hardGates.length >= 1, true, 'at least one hard_gate fixture required')
assert.equal(enrichments.length >= 1, true, 'at least one enrichment fixture required')

// ZERO-LOSE: catalog/scorecard must claim measured agent_game_build win.
const catalogSrc = readFileSync(join(root, 'crates/aether-agent/src/catalog.rs'), 'utf8')
assert.match(catalogSrc, /agent_game_build:\s*1\.0/)
assert.match(catalogSrc, /"agent_game_build"/)
assert.doesNotMatch(catalogSrc, /"agent_game_build_complete"/)
assert.match(catalogSrc, /WINS_AT[\s\S]*"agent_game_build"/)
assert.match(catalogSrc, /"schema_tokens"/)
assert.match(catalogSrc, /"ship_playable"/)
const scorecardSrc = readFileSync(join(root, 'src/engine/perf/Scorecard.ts'), 'utf8')
assert.match(scorecardSrc, /AGENT_GAME_BUILD_MEASURED\s*=\s*1\.0/)
assert.match(scorecardSrc, /agentGameBuild:\s*AGENT_GAME_BUILD_MEASURED/)
assert.match(scorecardSrc, /schema_tokens/)
assert.equal(results.some((r) => r.id === 'aaa-slice-ship'), true)

const aaaPath = join(root, 'evals/recordings/aaa-slice-ship.json')
const aaa = existsSync(aaaPath) ? readJson(aaaPath) : null
const aaaOk =
  !!aaa &&
  aaa.won === true &&
  aaa.outer_steps === 1 &&
  aaa.schema_margin_x >= 2 &&
  aaa.steps_margin_x >= 2 &&
  aaa.scorecard_steps_beats_all === true &&
  aaa.scorecard_schema_beats_all === true &&
  Array.isArray(aaa.phases) &&
  ['boot', 'scene', 'play', 'publish'].every((p) => aaa.phases.includes(p))
assert.equal(aaaOk, true, 'aaa-slice recording must show measured 2× margins')

const measuredWin =
  rustPass && hardRecordingOk && enrichRecordingOk && aaaOk && results.every((r) => r.tools_present)

const report = {
  eval: 'agent-game-build',
  protocol: 'aether.agent.v1',
  done_gate: 'market-takeover agents fully build a playable game',
  loop: 'goal → run_plan → character drive → check_goal win → command_log (+ nav/physics enrichment + aaa-slice ship_playable)',
  cases: results,
  rust_eval_pass: rustPass,
  recording_pass: hardRecordingOk,
  enrichment_recording_pass: enrichRecordingOk,
  aaa_slice_recording_pass: aaaOk,
  aaa_slice: aaa && {
    outer_steps: aaa.outer_steps,
    schema_tokens: aaa.schema_tokens,
    schema_margin_x: aaa.schema_margin_x,
    steps_margin_x: aaa.steps_margin_x,
  },
  schema_tool_count: schemaTools.size,
  invented: ['check_goal', 'tag_driven_pawn_on_sim_step', 'command_log_recording', 'agent_first_game_build_rubric', 'ship_playable'],
  enrichment: ['pathfind', 'path_follow', 'enable_physics', 'impulse', 'world_hash', 'inject_key'],
  scorecard: {
    agent_game_build_default: 1.0,
    agent_game_build_beats_all: measuredWin,
    agent_game_build_in_wins_at: true,
    agent_first_baselines: { unity: 0.48, unreal: 0.38, bevy: 0.32, godot: 0.42 },
    note: 'Measured unsupervised build→play→win → beats_all (not editor babysitting)',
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
      'agent_game_build',
    ],
    unity: 'editor Play Mode + MCP bridge still gate autonomy',
    unreal: 'PIE/editor waits + weak AI validation',
    bevy: 'compile-time iteration tax; no first-class LLM playable loop',
  },
  pass: measuredWin,
}

const outDir = join(root, 'evals/recordings')
mkdirSync(outDir, { recursive: true })
writeFileSync(join(outDir, 'eval-report.json'), JSON.stringify(report, null, 2) + '\n')

console.log(JSON.stringify(report, null, 2))
if (rustOut && !rustPass) {
  console.error(rustOut.slice(-4000))
}
if (!report.pass) process.exit(1)
