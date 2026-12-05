/**
 * Benchmark regression gate.
 *
 * Runs the CPU-side benches (no GPU needed), extracts a fixed metric set, and compares it
 * with the committed baseline `bench/baseline/cpu-baseline.json` using a 10% tolerance.
 * Exit code 1 on any regression.
 *
 *   node scripts/bench-gate.mjs                       # all metrics (local, same machine as baseline)
 *   node scripts/bench-gate.mjs --deterministic-only  # CI: counts and sizes only, no wall-clock timing
 *   node scripts/bench-gate.mjs --update              # rewrite the baseline from this machine
 *   node scripts/bench-gate.mjs --world <player.exe> <world_dir> <out_dir>   # GPU part, local only
 *   node scripts/bench-gate.mjs --selftest            # check the comparison logic itself (no cargo, fast)
 *   node scripts/bench-gate.mjs --deterministic-only --tighten soa_step.checks   # self-test of the whole gate:
 *                                                     # tightens one baseline value, so this run MUST exit 1
 *
 * Options: --baseline <file> (default bench/baseline/cpu-baseline.json), --no-cook (skip the cook / validate
 * metrics), --tighten <id>[=<factor>] (see above). Every run writes evidence/ci/bench.json.
 *
 * Metric kinds:
 *   deterministic - independent of machine speed (token counts, byte sizes, step checksums).
 *   timing        - wall-clock; best of RUNS runs; only comparable on the machine that wrote
 *                   the baseline, so the 10% tolerance applies only when AETHER_BENCH_MACHINE
 *                   equals the baseline's `machine`. On any other machine a cook / validate timing
 *                   metric is checked against `ceilings[id]` (10x the baseline, a catastrophe
 *                   detector, not a precision gate); the other timing metrics are skipped and said so.
 *
 * Cook and validate metrics need release binaries: `cargo build --release -p aether-host --bin aether-cook
 * -p aether-assetkit --bin aether-asset` (dir override: AETHER_BIN_DIR). The cook metrics are measured on a
 * synthetic set (`aether-cook synth --mb 40 --seed 1`), the validate metric on tests/fixtures/validate_project.
 * The timing baselines are machine-specific; re-baseline with `--update` on the reference machine.
 *
 * Extra cargo flags (for example `--offline --locked -j 2`) come from BENCH_GATE_CARGO_ARGS.
 */
import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync, existsSync, mkdirSync, rmSync, appendFileSync, statSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { tmpdir } from 'node:os'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
let baselinePath = join(root, 'bench', 'baseline', 'cpu-baseline.json')
const TOLERANCE = 0.1
const RUNS = 3
const CEILING_FACTOR = 10
// Lower-is-better ceilings never go below this many ms: process start on a hosted runner can take far longer than on the reference box.
const CEILING_MIN_MS = 500
const EXE = process.platform === 'win32' ? '.exe' : ''
const cargoArgs = (process.env.BENCH_GATE_CARGO_ARGS ?? '').split(/\s+/).filter(Boolean)

/** A metric regresses when it is worse than baseline by more than the tolerance. */
export function regressed(value, baseline, lowerIsBetter, tol = TOLERANCE) {
  if (!Number.isFinite(value) || !Number.isFinite(baseline)) return true
  return lowerIsBetter ? value > baseline * (1 + tol) : value < baseline * (1 - tol)
}

function lastJson(text) {
  const start = text.indexOf('{')
  const end = text.lastIndexOf('}')
  if (start < 0 || end < start) return null
  // Single-line JSON objects (soa_step prints a text line first), else whole-text pretty JSON.
  for (const line of text.split('\n').reverse()) {
    const t = line.trim()
    if (t.startsWith('{') && t.endsWith('}')) {
      try {
        return JSON.parse(t)
      } catch {
        /* fall through */
      }
    }
  }
  try {
    return JSON.parse(text.slice(start, end + 1))
  } catch {
    return null
  }
}

function bench(pkg, name, extra = []) {
  const r = spawnSync('cargo', ['bench', ...cargoArgs, '-p', pkg, '--bench', name, ...extra], {
    encoding: 'utf8',
    cwd: root,
    maxBuffer: 16 * 1024 * 1024,
  })
  if (r.status !== 0) {
    throw new Error(`cargo bench ${pkg}/${name} failed:\n${r.stderr?.slice(-2000)}\n${r.stdout?.slice(-1000)}`)
  }
  const j = lastJson(r.stdout || '')
  if (!j) throw new Error(`no JSON from ${pkg}/${name}`)
  return j
}

const SPECS = [
  // [id, kind, lowerIsBetter, extractor over {soa, fill, tool, dispatch}]
  ['soa_step.checks', 'deterministic', true, (m) => m.soa.checks],
  ['tool_runtime.observe_tokens', 'deterministic', true, (m) => m.tool.observe_tokens],
  ['tool_runtime.observe_digest_bytes', 'deterministic', true, (m) => m.tool.observe_digest_bytes],
  ['tool_runtime.observe_compact_bytes', 'deterministic', true, (m) => m.tool.observe_compact_bytes],
  ['soa_step.ms_per_step', 'timing', true, (m) => m.soa.soa_step_ms],
  ['instance_fill.ms_per_fill_5k', 'timing', true, (m) => m.fill.ms_per_fill],
  ['tool_runtime.ping_p50_ms', 'timing', true, (m) => m.tool.ping_rtt_ms.p50],
  ['tool_runtime.verify_loop_p50_ms', 'timing', true, (m) => m.tool.verify_loop_ms.p50],
  ['host_dispatch.observe_p50_ms', 'timing', true, (m) => m.dispatch.observe_digest.p50_ms],
  ['host_dispatch.world_hash_p50_ms', 'timing', true, (m) => m.dispatch.world_hash.p50_ms],
  // Cook and validate (release binaries, see header). `ceiling` timing metrics are also checked on other machines.
  ['cook.warm_assets_cooked', 'deterministic', true, (m) => m.cook.warm_assets_cooked],
  ['cook.recook_assets_cooked', 'deterministic', true, (m) => m.cook.recook_assets_cooked],
  ['cook.assets', 'deterministic', false, (m) => m.cook.assets],
  ['validate.diagnostics', 'deterministic', true, (m) => m.validate.diagnostics],
  ['cook.cold_mb_per_s', 'timing', false, (m) => m.cook.cold_mb_per_s, { ceiling: true }],
  ['cook.one_asset_recook_ms', 'timing', true, (m) => m.cook.one_asset_recook_ms, { ceiling: true }],
  ['validate.wall_ms', 'timing', true, (m) => m.validate.wall_ms, { ceiling: true }],
]
const isCookMetric = (id) => id.startsWith('cook.') || id.startsWith('validate.')

function binDir() {
  return process.env.AETHER_BIN_DIR ?? join(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), 'release')
}

function runTool(bin, args, cwd = root) {
  const t0 = process.hrtime.bigint()
  const r = spawnSync(bin, args, { encoding: 'utf8', cwd, maxBuffer: 64 * 1024 * 1024 })
  const ms = Number(process.hrtime.bigint() - t0) / 1e6
  return { status: r.status, stdout: r.stdout ?? '', stderr: r.stderr ?? '', ms }
}

function must(r, what) {
  if (r.status !== 0) throw new Error(`${what} failed (exit ${r.status}):\n${r.stderr.slice(-1500)}${r.stdout.slice(-500)}`)
  return r
}

/** Cook throughput, warm / one-asset recook and `aether-asset validate` wall time, best of runs. */
function measureCookAndValidate(runs) {
  const cook = join(binDir(), `aether-cook${EXE}`)
  const asset = join(binDir(), `aether-asset${EXE}`)
  for (const b of [cook, asset]) {
    if (!existsSync(b)) {
      throw new Error(
        `missing ${b}\nbuild: cargo build --release ${cargoArgs.join(' ')} -p aether-host --bin aether-cook -p aether-assetkit --bin aether-asset`,
      )
    }
  }
  const work = join(process.env.AETHER_BENCH_TMP ?? tmpdir(), `aether-bench-gate-${process.pid}`)
  rmSync(work, { recursive: true, force: true })
  mkdirSync(work, { recursive: true })
  const out = { cook: {}, validate: {} }
  try {
    const synth = join(work, 'synth')
    must(runTool(cook, ['synth', '--output', synth, '--mb', '40', '--seed', '1']), 'aether-cook synth')
    const json = (r, what) => {
      const j = lastJson(r.stdout)
      if (!j) throw new Error(`${what}: no JSON on stdout:\n${r.stdout.slice(-800)}${r.stderr.slice(-800)}`)
      return j
    }
    // Cold, no cache, best of runs (throughput as the cooker reports it).
    for (let i = 0; i < runs; i++) {
      const r = must(runTool(cook, ['--input', synth, '--output', join(work, `cold${i}`), '--no-cache']), 'cold cook')
      const j = json(r, 'cold cook')
      const mbs = Number(j.throughput.mb_per_s)
      out.cook.cold_mb_per_s = Math.max(out.cook.cold_mb_per_s ?? 0, mbs)
      out.cook.assets = j.cache?.assets ?? j.assets ?? out.cook.assets
    }
    // Populate the cache, then a warm run (nothing may be recooked), then change one source and recook.
    const cache = join(work, 'ddc')
    const outDir = join(work, 'cached')
    must(runTool(cook, ['--input', synth, '--output', outDir, '--cache-dir', cache]), 'cache fill cook')
    const warm = json(must(runTool(cook, ['--input', synth, '--output', outDir, '--cache-dir', cache]), 'warm cook'), 'warm cook')
    out.cook.warm_assets_cooked = Number(warm.warm_skip ? 0 : warm.cache.assets_cooked)
    const victim = firstObj(synth)
    for (let i = 0; i < runs; i++) {
      appendFileSync(victim, `# bench-gate edit ${i}\n`)
      const r = must(runTool(cook, ['--input', synth, '--output', outDir, '--cache-dir', cache]), 'recook')
      const j = json(r, 'recook')
      out.cook.recook_assets_cooked = Number(j.cache.assets_cooked)
      out.cook.one_asset_recook_ms = Math.min(out.cook.one_asset_recook_ms ?? Infinity, r.ms)
    }
    // validate: the broken fixture project (16 distinct diagnostics), exit 1 is the expected result.
    const proj = join(root, 'tests', 'fixtures', 'validate_project')
    for (let i = 0; i < Math.max(runs, 15); i++) {
      const r = runTool(asset, ['validate', proj, '--json'])
      if (r.status !== 1) throw new Error(`aether-asset validate on the broken fixture exited ${r.status}, expected 1:\n${r.stderr.slice(-800)}`)
      const j = json(r, 'validate')
      out.validate.diagnostics = j.report.diagnostics.length
      out.validate.wall_ms = Math.min(out.validate.wall_ms ?? Infinity, r.ms)
    }
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
  return out
}

function firstObj(dir) {
  const stack = [dir]
  while (stack.length) {
    const d = stack.pop()
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name)
      if (e.isDirectory()) stack.push(p)
      else if (e.name.endsWith('.obj') && statSync(p).size > 0) return p
    }
  }
  throw new Error(`no .obj in synthetic set ${dir}`)
}

function measure(deterministicOnly, withCook) {
  const best = {}
  const runs = deterministicOnly ? 2 : RUNS // 2 runs still prove the counts do not vary
  const fold = (m) => {
    for (const [id, kind, lower, get] of SPECS) {
      if (!withCook && isCookMetric(id)) continue
      // Timing metrics of the slow cargo benches are not measured in a deterministic-only run.
      if (deterministicOnly && kind === 'timing' && !isCookMetric(id)) continue
      const v = Number(get(m))
      if (!(id in best)) best[id] = v
      else if (kind === 'timing') best[id] = lower ? Math.min(best[id], v) : Math.max(best[id], v)
      // deterministic metrics must not vary between runs
      else if (best[id] !== v) throw new Error(`deterministic metric ${id} varied between runs: ${best[id]} vs ${v}`)
    }
  }
  for (let i = 0; i < runs; i++) {
    const m = { soa: bench('aether-core', 'soa_step'), tool: bench('aether-agent', 'tool_dispatch') }
    if (!deterministicOnly) {
      m.fill = bench('aether-core', 'instance_fill', ['--', '--json'])
      m.dispatch = bench('aether-host', 'agent_dispatch')
    }
    if (withCook) Object.assign(m, measureCookAndValidate(deterministicOnly ? 2 : RUNS))
    fold(m)
  }
  return best
}

/** Apply `--tighten id[=factor]`: make the baseline stricter so the gate must fail (gate self-test). */
function tighten(baseline, spec) {
  const [id, f] = spec.split('=')
  const entry = SPECS.find((s) => s[0] === id)
  if (!entry || !(id in (baseline.metrics ?? {}))) throw new Error(`--tighten: unknown metric ${id}`)
  const lower = entry[2]
  const factor = f ? Number(f) : lower ? 0.5 : 2
  const out = structuredClone(baseline)
  out.metrics[id] = baseline.metrics[id] * factor
  return out
}

function fmt(v) {
  if (v === undefined || v === null || Number.isNaN(v)) return '-'
  if (Number.isInteger(v)) return String(v)
  return Math.abs(v) >= 100 ? v.toFixed(1) : Math.abs(v) >= 1 ? v.toFixed(3) : v.toPrecision(3)
}

/**
 * Compare measured values with the baseline. Returns table rows (objects) and the failing ones.
 * `machine` is the AETHER_BENCH_MACHINE label of the running machine.
 */
export function compare(current, baseline, deterministicOnly, machine = process.env.AETHER_BENCH_MACHINE ?? null) {
  const sameMachine = machine !== null && machine === baseline.machine
  const rows = []
  for (const [id, kind, lower, , opts] of SPECS) {
    const base = baseline.metrics?.[id]
    const value = current[id]
    const row = { metric: id, kind, direction: lower ? 'lower' : 'higher', baseline: base, measured: value, limit: null, status: 'ok', note: '' }
    rows.push(row)
    if (value === undefined && (isCookMetric(id) || deterministicOnly || kind === 'timing')) {
      // not measured in this run
      if (kind === 'deterministic' && !isCookMetric(id)) {
        row.status = 'MISSING'
        row.note = 'deterministic metric was not measured'
      } else {
        row.status = 'skipped'
        row.note = isCookMetric(id) ? 'cook/validate metrics not measured (--no-cook)' : 'timing bench not run (deterministic-only)'
      }
      continue
    }
    if (base === undefined) {
      row.status = 'MISSING-BASELINE'
      row.note = 'add it with --update on the reference machine'
      continue
    }
    if (kind === 'timing' && !sameMachine) {
      const ceiling = opts?.ceiling ? baseline.ceilings?.[id] : undefined
      if (ceiling === undefined) {
        row.status = 'skipped'
        row.note = 'timing; machine differs from baseline or AETHER_BENCH_MACHINE unset'
        continue
      }
      row.limit = ceiling
      row.note = `ceiling check (${CEILING_FACTOR}x the reference machine), not the 10% gate`
      if (!Number.isFinite(value) || (lower ? value > ceiling : value < ceiling)) row.status = 'REGRESSION'
      continue
    }
    row.limit = lower ? base * (1 + TOLERANCE) : base * (1 - TOLERANCE)
    if (regressed(value, base, lower)) row.status = 'REGRESSION'
  }
  return { rows, failed: rows.filter((r) => r.status === 'REGRESSION' || r.status === 'MISSING' || r.status === 'MISSING-BASELINE') }
}

export function table(rows) {
  const head = ['metric', 'kind', 'baseline', 'measured', 'limit', 'delta', 'status']
  const body = rows.map((r) => {
    const delta = Number.isFinite(r.measured) && Number.isFinite(r.baseline) && r.baseline !== 0 ? `${(((r.measured - r.baseline) / r.baseline) * 100).toFixed(1)}%` : '-'
    return [r.metric, r.kind, fmt(r.baseline), fmt(r.measured), r.limit === null ? '-' : `${r.direction === 'lower' ? '<=' : '>='} ${fmt(r.limit)}`, delta, r.note ? `${r.status} (${r.note})` : r.status]
  })
  const w = head.map((h, i) => Math.max(h.length, ...body.map((b) => b[i].length)))
  const line = (cells) => cells.map((c, i) => c.padEnd(w[i])).join('  ')
  return [line(head), line(w.map((n) => '-'.repeat(n))), ...body.map(line)].join('\n')
}

function writeEvidence(rows, failed, extraNotes = []) {
  const dir = join(root, 'evidence', 'ci')
  mkdirSync(dir, { recursive: true })
  const doc = {
    schema: 'aether.ci.gate.v1',
    gate: 'bench',
    ok: failed.length === 0,
    platform: process.platform,
    started: new Date().toISOString(),
    failing: failed.map((r) => ({ item: r.metric, code: r.status, metrics: { baseline: r.baseline ?? null, measured: r.measured ?? null, limit: r.limit, kind: r.kind }, detail: r.note || undefined })),
    notes: [`tolerance ${TOLERANCE * 100}%`, ...extraNotes],
    rows,
  }
  writeFileSync(join(dir, 'bench.json'), JSON.stringify(doc, null, 2) + '\n')
}

function selftest() {
  const t = (c, m) => {
    if (!c) {
      console.error('selftest failed: ' + m)
      process.exit(1)
    }
  }
  t(!regressed(1.1, 1.0, true), '10% over is tolerated (lower is better)')
  t(regressed(1.1001, 1.0, true), '>10% over regresses')
  t(!regressed(0.9, 1.0, false), '10% under is tolerated (higher is better)')
  t(regressed(0.89, 1.0, false), '>10% under regresses')
  t(regressed(NaN, 1.0, true), 'NaN regresses')
  // Whole-comparison checks on a synthetic baseline: passes untouched, fails when tightened, ceilings work.
  const base = { machine: 'ref', metrics: {}, ceilings: {} }
  const current = {}
  for (const [id, kind, lower, , opts] of SPECS) {
    base.metrics[id] = 100
    current[id] = 100
    if (opts?.ceiling) base.ceilings[id] = lower ? 100 * CEILING_FACTOR : 100 / CEILING_FACTOR
    void kind
  }
  t(compare(current, base, false, 'ref').failed.length === 0, 'identical values must pass')
  t(compare(current, base, true, 'other').failed.length === 0, 'identical values must pass on another machine')
  const tight = tighten(base, 'soa_step.checks')
  const r = compare(current, tight, true, 'other')
  t(r.failed.length === 1 && r.failed[0].metric === 'soa_step.checks', 'a tightened baseline must fail exactly that metric')
  const slow = { ...current, 'validate.wall_ms': 100 * CEILING_FACTOR + 1 }
  t(compare(slow, base, true, 'other').failed.some((x) => x.metric === 'validate.wall_ms'), 'ceiling breach must fail on another machine')
  t(compare(slow, base, false, 'ref').failed.some((x) => x.metric === 'validate.wall_ms'), '10% breach must fail on the reference machine')
  const missing = { ...current }
  delete missing['soa_step.checks']
  t(compare(missing, base, true, 'ref').failed.some((x) => x.status === 'MISSING'), 'a missing deterministic measurement must fail')
  const noBase = structuredClone(base)
  delete noBase.metrics['cook.assets']
  t(compare(current, noBase, true, 'ref').failed.some((x) => x.status === 'MISSING-BASELINE'), 'a missing baseline entry must fail')
  console.log('bench-gate selftest ok')
}

function worldGate(argv) {
  // GPU part, local only: fixed-path world benchmark with p99/hitch assertions.
  const update = argv.includes('--update')
  const [exe, worldDir, outDir] = argv.filter((a) => a !== '--update')
  if (!exe || !worldDir || !outDir) {
    console.error('usage: --world [--update] <aether-player binary> <world_dir> <out_dir>')
    process.exit(2)
  }
  const stored = JSON.parse(readFileSync(baselinePath, 'utf8'))
  const base = stored.world
  if (!base && !update) {
    console.error('baseline has no "world" section; create it on an idle GPU with --world --update')
    process.exit(2)
  }
  const assertArgs = update
    ? []
    : ['--assert-p99-ms', String(base.assert_p99_ms), '--assert-hitches', String(base.assert_hitches)]
  const r = spawnSync(
    exe,
    ['--open-world', worldDir, '--world-benchmark', outDir, '--vulkan', '--width', '1920', '--height', '1080', ...assertArgs],
    { encoding: 'utf8', cwd: root },
  )
  process.stdout.write(r.stdout || '')
  process.stderr.write(r.stderr || '')
  const resultFile = ['result.json', 'result.contended.json'].map((f) => join(outDir, f)).find(existsSync)
  if (!resultFile) process.exit(r.status || 1)
  const res = JSON.parse(readFileSync(resultFile, 'utf8'))
  if (res.contended) {
    console.error('world benchmark was CONTENDED (another process is using the GPU); result is not valid evidence')
    process.exit(1)
  }
  const s = res.forest_1080p_flyover.frame_time_stats
  if (update) {
    // Absolute assertion limits leave headroom over the recorded run; the 10% tolerance applies to p50/p95/p99.
    stored.world = {
      machine: process.env.AETHER_BENCH_MACHINE ?? 'unlabelled',
      date: new Date().toISOString().slice(0, 10),
      frames: s.frames,
      p50_ms: s.p50_ms,
      p95_ms: s.p95_ms,
      p99_ms: s.p99_ms,
      assert_p99_ms: Math.max(16.6, Math.ceil(s.p99_ms * 2)),
      assert_hitches: Math.ceil(s.hitch_count * 1.5) + 5,
    }
    writeFileSync(baselinePath, JSON.stringify(stored, null, 2) + '\n')
    console.log('world baseline written')
    process.exit(0)
  }
  let failed = r.status !== 0
  for (const [k, lower] of [['p50_ms', true], ['p95_ms', true], ['p99_ms', true]]) {
    const bad = regressed(s[k], base[k], lower)
    if (bad) failed = true
    console.log(`  ${bad ? 'REGRESSION' : 'ok        '} world.${k}: ${s[k]} vs baseline ${base[k]}`)
  }
  process.exit(failed ? 1 : 0)
}

const argv = process.argv.slice(2)
const flagValue = (name) => {
  const i = argv.indexOf(name)
  return i >= 0 ? argv[i + 1] : undefined
}
if (flagValue('--baseline')) baselinePath = flagValue('--baseline')
if (argv.includes('--selftest')) {
  selftest()
} else if (argv[0] === '--world') {
  worldGate(argv.slice(1))
} else {
  const deterministicOnly = argv.includes('--deterministic-only')
  const withCook = !argv.includes('--no-cook')
  let current
  try {
    current = measure(deterministicOnly, withCook)
  } catch (e) {
    console.error(`bench-gate: could not measure: ${e.message}`)
    mkdirSync(join(root, 'evidence', 'ci'), { recursive: true })
    writeFileSync(
      join(root, 'evidence', 'ci', 'bench.json'),
      JSON.stringify({ schema: 'aether.ci.gate.v1', gate: 'bench', ok: false, platform: process.platform, failing: [{ item: 'measure', code: 'measure-failed', detail: String(e.message).slice(0, 2000) }], notes: [] }, null, 2) + '\n',
    )
    process.exit(1)
  }
  if (argv.includes('--update')) {
    const prev = existsSync(baselinePath) ? JSON.parse(readFileSync(baselinePath, 'utf8')) : {}
    mkdirSync(dirname(baselinePath), { recursive: true })
    const metrics = { ...(prev.metrics ?? {}), ...current }
    const ceilings = { ...(prev.ceilings ?? {}) }
    for (const [id, , lower, , opts] of SPECS) {
      if (opts?.ceiling && id in current) ceilings[id] = Number((lower ? Math.max(current[id] * CEILING_FACTOR, CEILING_MIN_MS) : current[id] / CEILING_FACTOR).toPrecision(6))
    }
    writeFileSync(
      baselinePath,
      JSON.stringify(
        {
          schema: 'aether-bench-baseline/1',
          machine: process.env.AETHER_BENCH_MACHINE ?? 'unlabelled',
          date: new Date().toISOString().slice(0, 10),
          command: 'node scripts/bench-gate.mjs --update',
          tolerance: TOLERANCE,
          runs_best_of: RUNS,
          metrics,
          ceilings,
          world: prev.world,
        },
        null,
        2,
      ) + '\n',
    )
    console.log(`baseline written to ${baselinePath}`)
  } else {
    let baseline = JSON.parse(readFileSync(baselinePath, 'utf8'))
    const notes = []
    const tightenSpec = flagValue('--tighten')
    if (tightenSpec) {
      baseline = tighten(baseline, tightenSpec)
      notes.push(`SELF-TEST: baseline tightened (${tightenSpec}); this run is expected to fail`)
      console.log(notes[0])
    }
    const { rows, failed } = compare(current, baseline, deterministicOnly)
    console.log(table(rows))
    writeEvidence(rows, failed, notes)
    if (failed.length) {
      console.error(`bench-gate: ${failed.length} failing metric(s): ${failed.map((r) => r.metric).join(', ')}`)
      console.error('bench-gate: REGRESSION (or missing baseline entry). Re-baseline only for an intended change: docs/pipeline/CI_GATES.md')
      process.exit(1)
    }
    console.log('bench-gate: ok')
  }
}
