/**
 * CI wrapper: measured PackLatch one-shot import+bind RTT.
 * Runs `cargo bench -p aether-agent --bench pack_latch` and re-emits JSON.
 */
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const r = spawnSync(
  'cargo',
  ['bench', '-p', 'aether-agent', '--bench', 'pack_latch'],
  { encoding: 'utf8', cwd: root },
)

const out = `${r.stdout || ''}${r.stderr || ''}`
const start = out.indexOf('{')
const end = out.lastIndexOf('}')
if (start < 0 || end < start) {
  console.error(out || 'no JSON from pack_latch bench')
  process.exit(1)
}

let parsed
try {
  parsed = JSON.parse(out.slice(start, end + 1))
} catch (e) {
  console.error('failed to parse pack_latch JSON', e)
  console.error(out)
  process.exit(1)
}

console.log(JSON.stringify(parsed, null, 2))
if (r.status !== 0 || !parsed.pass) process.exit(1)
