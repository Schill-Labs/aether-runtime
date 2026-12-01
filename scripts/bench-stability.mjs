/**
 * CI wrapper: native Tool-Loop Lockstep Soak (crash-free + world_hash agree).
 * Runs `cargo bench-stability` and re-emits JSON. Exit 1 on fail.
 */
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const r = spawnSync('cargo', ['bench-stability'], {
  encoding: 'utf8',
  cwd: root,
})

const out = `${r.stdout || ''}${r.stderr || ''}`
const start = out.indexOf('{')
const end = out.lastIndexOf('}')
if (start < 0 || end < start) {
  console.error(out || 'no JSON from stability_soak bench')
  process.exit(1)
}

let parsed
try {
  parsed = JSON.parse(out.slice(start, end + 1))
} catch (e) {
  console.error('failed to parse stability_soak JSON', e)
  console.error(out)
  process.exit(1)
}

console.log(JSON.stringify(parsed, null, 2))
if (r.status !== 0 || !parsed.pass) process.exit(1)

const idx = parsed.ci_soak?.stability_index ?? 0
const unreal = parsed.baselines?.agent_stability_soak?.unreal ?? 0.35
if (!(idx > unreal)) {
  console.error(`ZERO-LOSE fail: stability_index ${idx} must beat Unreal ${unreal}`)
  process.exit(1)
}
