/**
 * Asset gate. Writes evidence/ci/asset.json.
 *
 *   node scripts/ci/asset-gate.mjs [--bin-dir target/debug] [--cook] [--server-bin-dir target/debug]
 *
 * 1. Positive: `aether-asset validate samples/gate_sample --json` must exit 0 with no error diagnostics.
 * 2. Negative self-test: the same command on the deliberately broken tests/fixtures/validate_project must
 *    exit 1 and report exactly the codes in that fixture's expected_report.json. If it does not, the
 *    gate itself is broken and the job fails.
 * 3. --cook: cook the sample with `aether-cook`, verify the pak, and (when aether-server exists in
 *    --server-bin-dir) run `aether-cook package --target server --smoke`, the headless boot smoke of
 *    the packaged game.
 *
 * Build first: cargo build --locked -p aether-assetkit -p aether-host -p aether-server
 *              --bin aether-asset --bin aether-cook --bin aether-server
 */
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { root, exe, parseFlags, run, lastJson, writeSummary, tail } from './lib.mjs'

const { flags } = parseFlags(process.argv.slice(2), ['--bin-dir', '--server-bin-dir'])
const started = Date.now()
const binDir = resolve(root, flags['bin-dir'] ?? 'target/debug')
const serverBinDir = resolve(root, flags['server-bin-dir'] ?? flags['bin-dir'] ?? 'target/debug')
const asset = join(binDir, `aether-asset${exe}`)
const failing = []
const notes = []

if (!existsSync(asset)) {
  failing.push({ item: asset, code: 'binary-missing', detail: 'build aether-asset first (see header of scripts/ci/asset-gate.mjs)' })
  writeSummary('asset', false, failing, notes, started)
  process.exit(1)
}

// 1. positive: committed sample project must be clean.
const sample = 'samples/gate_sample'
const pos = run(asset, ['validate', sample, '--json'])
const posDoc = lastJson(pos.stdout)
if (pos.status !== 0 || !posDoc) {
  failing.push({ item: sample, code: `exit-${pos.status}`, detail: 'aether-asset validate did not exit 0 on the sample project' })
}
for (const d of posDoc?.report?.diagnostics ?? []) {
  if (d.severity === 'error') failing.push({ item: d.asset ?? sample, code: d.code, detail: d.message })
}
if (pos.status === 0) {
  const warns = (posDoc?.report?.diagnostics ?? []).filter((d) => d.severity !== 'error')
  notes.push(`sample validate: exit 0, ${warns.length} non-error diagnostic(s)`)
}

// 2. negative self-test: the gate must trip on the broken fixture, with the expected codes.
const broken = 'tests/fixtures/validate_project'
const expectedDoc = JSON.parse(readFileSync(join(root, broken, 'expected_report.json'), 'utf8'))
const expectedCodes = [...new Set(expectedDoc.diagnostics.map((d) => d.code))].sort()
const neg = run(asset, ['validate', broken, '--json'])
const negDoc = lastJson(neg.stdout)
const gotCodes = [...new Set((negDoc?.report?.diagnostics ?? []).map((d) => d.code))].sort()
if (neg.status !== 1) {
  failing.push({ item: 'self-test', code: 'negative-exit', detail: `broken fixture exited ${neg.status}, expected 1: the gate cannot detect a bad asset` })
}
const missing = expectedCodes.filter((c) => !gotCodes.includes(c))
const extra = gotCodes.filter((c) => !expectedCodes.includes(c))
if (missing.length || extra.length) {
  failing.push({ item: 'self-test', code: 'negative-codes', detail: `missing [${missing.join(', ')}] unexpected [${extra.join(', ')}]` })
}
notes.push(`negative self-test: exit ${neg.status}, ${gotCodes.length} codes (${expectedCodes.length} expected)`)

// 3. cook + package smoke on the sample.
if (flags.cook) {
  const cook = join(binDir, `aether-cook${exe}`)
  if (!existsSync(cook)) {
    failing.push({ item: cook, code: 'binary-missing', detail: 'build aether-cook first' })
  } else {
    const tmp = mkdtempSync(join(tmpdir(), 'aether-asset-gate-'))
    try {
      const out = join(tmp, 'cook')
      const c = run(cook, ['--input', sample, '--output', out, '--cache-dir', join(tmp, 'ddc')])
      const cj = lastJson(c.stdout)
      if (c.status !== 0) failing.push({ item: sample, code: 'cook-failed', detail: tail(c.stderr + c.stdout, 12) })
      else notes.push(`cook: ${cj?.cache?.assets ?? '?'} assets, ${cj?.timings_ms?.total ?? '?'} ms`)
      if (c.status === 0) {
        const v = run(cook, ['verify', join(out, 'cooked.apak')])
        if (v.status !== 0) failing.push({ item: 'cooked.apak', code: 'verify-failed', detail: tail(v.stderr + v.stdout, 12) })
        const server = join(serverBinDir, `aether-server${exe}`)
        if (existsSync(server)) {
          const p = run(cook, ['package', '--target', 'server', '--input', sample, '--output', join(tmp, 'pkg'), '--name', 'GateSample', '--bin-dir', serverBinDir, '--smoke'])
          if (p.status !== 0) failing.push({ item: sample, code: 'package-smoke-failed', detail: tail(p.stderr + p.stdout, 15) })
          else notes.push('package --target server --smoke: ok')
        } else {
          failing.push({ item: server, code: 'binary-missing', detail: 'aether-server is needed for the package smoke' })
        }
      }
    } finally {
      rmSync(tmp, { recursive: true, force: true })
    }
  }
}

const ok = failing.length === 0
writeSummary('asset', ok, failing, notes, started)
process.exit(ok ? 0 : 1)
