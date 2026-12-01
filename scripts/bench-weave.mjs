/**
 * Intent Weave FPS / add-latency for scorecard.
 * Prefers `cargo bench -p aether-render --bench intent_weave -- --json`.
 */
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const r = spawnSync(
  'cargo',
  ['bench', '-p', 'aether-render', '--bench', 'intent_weave', '--', '--json'],
  { encoding: 'utf8', cwd: root, env: process.env },
)

if (r.status !== 0) {
  console.error(r.stderr || r.stdout)
  process.exit(r.status ?? 1)
}

const lines = (r.stdout || '').trim().split('\n')
const jsonLine = lines.filter((l) => l.trim().startsWith('{')).pop()
if (!jsonLine) {
  console.error('no JSON from intent_weave bench')
  process.exit(1)
}
const data = JSON.parse(jsonLine)
const result = {
  ...data,
  intent_weave_add_latency_ms_for_scorecard: data.add_latency_ms,
  intent_weave_present_fps_for_scorecard: data.present_fps,
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
