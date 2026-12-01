/**
 * AAA vertical-slice eval stub — runs Rust ToolRuntime harness.
 * Full seal path needs invent tip (genre_pack…ship_artifact); otherwise SKIP + game_build margins.
 *
 *   npm run eval:aaa-slice
 *   cargo test -p aether-agent --test eval_aaa_slice -- --nocapture
 */
import { execFileSync } from 'node:child_process'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const out = execFileSync(
  'cargo',
  ['test', '-p', 'aether-agent', '--test', 'eval_aaa_slice', '--', '--nocapture'],
  { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
)

process.stdout.write(out)
if (!/test result: ok/.test(out)) {
  console.error('eval:aaa-slice failed')
  process.exit(1)
}
if (/SKIP eval_aaa_slice/.test(out)) {
  console.log(
    'note: AAA invent tools not on tip yet — harness skipped full path; agent_game_build margins held.',
  )
} else {
  console.log('aaa_slice_seal_ok: full 6-step path passed')
}
