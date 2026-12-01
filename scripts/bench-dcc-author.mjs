/**
 * CI wrapper: measured editor_apply DCC-replacement authoring RTT.
 * Runs `cargo bench -p aether-agent --bench dcc_author` and re-emits JSON.
 */
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const r = spawnSync(
  'cargo',
  ['bench', '-p', 'aether-agent', '--bench', 'dcc_author'],
  { encoding: 'utf8', cwd: root },
)

function sliceJson(text) {
  const start = text.indexOf('{')
  const end = text.lastIndexOf('}')
  if (start < 0 || end < start) return null
  try {
    return JSON.parse(text.slice(start, end + 1))
  } catch {
    return null
  }
}
// Prefer stdout. Cargo warnings on stderr contain `{` and poison a combined slice.
const parsed = sliceJson(r.stdout || '') ?? sliceJson(`${r.stdout || ''}\n${r.stderr || ''}`)
if (!parsed) {
  console.error(`${r.stdout || ''}${r.stderr || ''}` || 'no JSON from dcc_author bench')
  process.exit(1)
}

console.log(JSON.stringify(parsed, null, 2))
if (r.status !== 0 || !parsed.pass) process.exit(1)
