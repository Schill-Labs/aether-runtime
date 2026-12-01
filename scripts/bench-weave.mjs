/**
 * Intent Weave FPS / add-latency for scorecard.
 * Prefers `cargo bench -p aether-render --bench intent_weave -- --json`.
 */
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const env = { ...process.env }
if (!env.VK_ICD_FILENAMES) {
  for (const p of [
    '/usr/share/vulkan/icd.d/lvp_icd.json',
    '/usr/share/vulkan/icd.d/lvp_icd.x86_64.json',
  ]) {
    if (existsSync(p)) {
      env.VK_ICD_FILENAMES = p
      break
    }
  }
}

const r = spawnSync(
  'cargo',
  ['bench', '-p', 'aether-render', '--bench', 'intent_weave', '--', '--json'],
  { encoding: 'utf8', cwd: root, env, maxBuffer: 4 * 1024 * 1024 },
)

if (r.status !== 0) {
  console.error(r.stderr || r.stdout)
  process.exit(r.status ?? 1)
}

const out = r.stdout || ''
const start = out.indexOf('{')
const end = out.lastIndexOf('}')
if (start < 0 || end < start) {
  console.error('no JSON from intent_weave bench')
  process.exit(1)
}
const data = JSON.parse(out.slice(start, end + 1))
const result = {
  ...data,
  intent_weave_add_latency_ms_for_scorecard: data.add_latency_ms,
  intent_weave_present_fps_for_scorecard: data.present_fps,
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
