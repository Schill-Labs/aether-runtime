/**
 * Visual gate runner. Writes evidence/ci/visual-<mode>.json.
 *
 *   node scripts/ci/visual-gate.mjs --logic                 # CPU logic tests, no device, no goldens needed
 *   node scripts/ci/visual-gate.mjs --render software      # render on whatever adapter exists (WARP / lavapipe), software tolerance profile
 *   node scripts/ci/visual-gate.mjs --render gpu            # real GPU, tight profile (self-hosted Windows GPU runner)
 *
 * Backend comes from AETHER_GPU_BACKEND (dx12 on Windows, vulkan on Linux); default primary.
 * Cargo flags (for example --offline) come from AETHER_CI_CARGO_ARGS.
 * Failing shots are read from evidence/agent/eyes/visual/report.json; heatmaps sit next to it.
 */
import { existsSync, readFileSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { root, parseFlags, run, parseCargoFailures, tail, writeSummary } from './lib.mjs'

const { flags } = parseFlags(process.argv.slice(2), ['--render'])
const started = Date.now()
const extra = (process.env.AETHER_CI_CARGO_ARGS ?? '').split(/\s+/).filter(Boolean)
const reportPath = join(root, 'evidence', 'agent', 'eyes', 'visual', 'report.json')

let gate
let args
let env = {}
if (flags.logic) {
  gate = 'visual-logic'
  args = ['test', ...extra, '-p', 'aether-host', '--test', 'visual_regression', '--', '--test-threads=1']
} else if (flags.render) {
  const profile = flags.render
  if (!['software', 'gpu'].includes(profile)) {
    console.error('--render takes software or gpu')
    process.exit(2)
  }
  gate = `visual-${profile}`
  env = { AETHER_GPU: '1', AETHER_VISUAL_PROFILE: profile }
  // The tight profile is the test's default; software needs the env var above.
  args = ['test', ...extra, '-p', 'aether-host', '--test', 'visual_regression', '--', '--ignored', 'visual_gate_gpu', '--test-threads=1', '--nocapture']
  if (existsSync(reportPath)) rmSync(reportPath)
} else {
  console.error('usage: visual-gate.mjs --logic | --render <software|gpu>')
  process.exit(2)
}

console.log(`[${gate}] cargo ${args.join(' ')}`)
const r = run('cargo', args, { env })
process.stdout.write(r.stdout)
process.stderr.write(r.stderr)
const text = `${r.stdout}\n${r.stderr}`
const failing = []
const notes = [`command: cargo ${args.join(' ')}`, `env: ${Object.entries(env).map(([k, v]) => `${k}=${v}`).join(' ') || '(none)'}`]

if (existsSync(reportPath)) {
  const rep = JSON.parse(readFileSync(reportPath, 'utf8'))
  notes.push(`report profile=${rep.profile} ok=${rep.ok}`)
  for (const s of rep.shots ?? []) {
    if (s.passed) {
      if (s.reason === 'pending_golden') notes.push(`shot ${s.id}: pending golden (not blessed yet, see tests/visual/cases.json)`)
      continue
    }
    failing.push({
      item: s.id,
      code: s.reason ?? 'failed',
      detail: s.hint ?? undefined,
      metrics: s.metrics ? { ...s.metrics, failed_metrics: s.failed_metrics } : undefined,
      heatmap: s.heatmap_path ?? undefined,
    })
  }
}
let ok = r.status === 0
if (!ok && failing.length === 0) {
  failing.push(...parseCargoFailures(text))
  if (failing.length === 0) failing.push({ item: gate, code: `exit-${r.status}`, detail: tail(text, 15) })
}
if (/visual_gate_gpu: AETHER_GPU is not 1/.test(text)) {
  ok = false
  failing.push({ item: gate, code: 'device-not-opened', detail: 'the ignored GPU test skipped itself; AETHER_GPU must be 1' })
}
writeSummary(gate, ok && failing.length === 0, failing, notes, started)
process.exit(ok && failing.length === 0 ? 0 : 1)
