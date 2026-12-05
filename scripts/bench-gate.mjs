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
 *   node scripts/bench-gate.mjs --selftest            # check the comparison logic itself
 *
 * Metric kinds:
 *   deterministic - independent of machine speed (token counts, byte sizes, step checksums).
 *   timing        - wall-clock; best of RUNS runs; only comparable on the machine that wrote
 *                   the baseline, so it is skipped (and said so) when AETHER_BENCH_MACHINE
 *                   differs from the baseline's `machine`.
 *
 * Extra cargo flags (for example `--offline --locked -j 2`) come from BENCH_GATE_CARGO_ARGS.
 */
import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const baselinePath = join(root, 'bench', 'baseline', 'cpu-baseline.json')
const TOLERANCE = 0.1
const RUNS = 3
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
]

function measure(deterministicOnly) {
  const best = {}
  const runs = deterministicOnly ? 2 : RUNS // 2 runs still prove the counts do not vary
  for (let i = 0; i < runs; i++) {
    const m = { soa: bench('aether-core', 'soa_step'), tool: bench('aether-agent', 'tool_dispatch') }
    if (!deterministicOnly) {
      m.fill = bench('aether-core', 'instance_fill', ['--', '--json'])
      m.dispatch = bench('aether-host', 'agent_dispatch')
    }
    for (const [id, kind, lower, get] of SPECS) {
      if (deterministicOnly && kind === 'timing') continue
      const v = Number(get(m))
      if (!(id in best)) best[id] = v
      else if (kind === 'timing') best[id] = lower ? Math.min(best[id], v) : Math.max(best[id], v)
      // deterministic metrics must not vary between runs
      else if (best[id] !== v) throw new Error(`deterministic metric ${id} varied between runs: ${best[id]} vs ${v}`)
    }
  }
  return best
}

function compare(current, baseline, deterministicOnly) {
  const machine = process.env.AETHER_BENCH_MACHINE ?? null
  const sameMachine = machine !== null && machine === baseline.machine
  const rows = []
  let failed = false
  for (const [id, kind, lower] of SPECS) {
    const base = baseline.metrics?.[id]
    const value = current[id]
    if (base === undefined) {
      rows.push(`  MISSING-BASELINE ${id}`)
      failed = true
      continue
    }
    if (kind === 'timing' && (deterministicOnly || !sameMachine)) {
      rows.push(`  skipped          ${id} (timing; ${deterministicOnly ? 'deterministic-only run' : 'machine differs from baseline or AETHER_BENCH_MACHINE unset'})`)
      continue
    }
    const bad = regressed(value, base, lower)
    if (bad) failed = true
    rows.push(`  ${bad ? 'REGRESSION      ' : 'ok              '} ${id}: ${value} vs baseline ${base} (tolerance ${TOLERANCE * 100}%)`)
  }
  return { rows, failed }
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
if (argv.includes('--selftest')) {
  selftest()
} else if (argv[0] === '--world') {
  worldGate(argv.slice(1))
} else {
  const current = measure(argv.includes('--deterministic-only'))
  if (argv.includes('--update')) {
    const prev = existsSync(baselinePath) ? JSON.parse(readFileSync(baselinePath, 'utf8')) : {}
    mkdirSync(dirname(baselinePath), { recursive: true })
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
          metrics: current,
          world: prev.world,
        },
        null,
        2,
      ) + '\n',
    )
    console.log(`baseline written to ${baselinePath}`)
  } else {
    const baseline = JSON.parse(readFileSync(baselinePath, 'utf8'))
    const { rows, failed } = compare(current, baseline, argv.includes('--deterministic-only'))
    console.log(rows.join('\n'))
    if (failed) {
      console.error('bench-gate: REGRESSION (or missing baseline entry)')
      process.exit(1)
    }
    console.log('bench-gate: ok')
  }
}
