/**
 * Run one or more cargo commands as a gate and write evidence/ci/<gate>.json.
 *
 *   node scripts/ci/cargo-gate.mjs --gate clippy -- cargo clippy --workspace --all-targets --locked -- -D warnings
 *   node scripts/ci/cargo-gate.mjs --gate tests-flaky --retries 3 -- cargo test -p aether-core --test net_integration <name>
 *
 * --retries N   re-run the command up to N times in total and pass if any attempt passes (quarantine for a
 *               known flaky test). Every attempt is recorded in the summary notes, so a flake is visible.
 * The command's own output is streamed to the log.
 */
import { spawnSync } from 'node:child_process'
import { root, parseFlags, parseCargoFailures, tail, writeSummary } from './lib.mjs'

const { flags, rest } = parseFlags(process.argv.slice(2), ['--gate', '--retries'])
if (!flags.gate || rest.length === 0) {
  console.error('usage: cargo-gate.mjs --gate <name> [--retries N] -- <command...>')
  process.exit(2)
}
const started = Date.now()
const attempts = Math.max(1, Number(flags.retries ?? 1))
const notes = []
let ok = false
let failing = []
for (let n = 1; n <= attempts; n++) {
  console.log(`[${flags.gate}] attempt ${n}/${attempts}: ${rest.join(' ')}`)
  // Stream to the console and keep a copy for failure extraction.
  const r = spawnSync(rest[0], rest.slice(1), { cwd: root, encoding: 'utf8', maxBuffer: 512 * 1024 * 1024, shell: false })
  process.stdout.write(r.stdout ?? '')
  process.stderr.write(r.stderr ?? '')
  const text = `${r.stdout ?? ''}\n${r.stderr ?? ''}`
  const status = r.status ?? 127
  notes.push(`attempt ${n}: exit ${status}`)
  if (status === 0) {
    ok = true
    failing = []
    if (n > 1) notes.push(`PASSED ON RETRY (attempt ${n}); this is the quarantined flaky path, investigate if it becomes frequent`)
    break
  }
  failing = parseCargoFailures(text)
  if (failing.length === 0) failing = [{ item: rest.join(' '), code: `exit-${status}`, detail: tail(text, 15) }]
}
writeSummary(flags.gate, ok, failing, [`command: ${rest.join(' ')}`, ...notes], started)
process.exit(ok ? 0 : 1)
