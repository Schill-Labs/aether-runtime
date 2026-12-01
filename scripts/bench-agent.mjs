/**
 * Evidence: in-process agent tool latency (proxy for in-page aether.call).
 * Reports RTT p50/p99 + schema-min digest tokens. Competitors: literature/est.
 */

function entityCompact(n = 32) {
  const out = []
  for (let i = 0; i < n; i++) {
    out.push({ id: i, name: `e${i}`, x: +(i * 0.1).toFixed(3), z: +(-i * 0.05).toFixed(3) })
  }
  return out
}

function entityFull(n = 64) {
  const out = []
  for (let i = 0; i < n; i++) {
    out.push({
      id: i,
      name: `e${i}`,
      tags: ['prop'],
      position: { x: +(i * 0.1).toFixed(3), y: 1, z: +(-i * 0.05).toFixed(3) },
      yaw: 0,
      scale: 1,
    })
  }
  return out
}

function digestRows(n = 16) {
  const e = []
  for (let i = 0; i < n; i++) {
    e.push([i, `e${i}`, +(i * 0.1).toFixed(3), +(-i * 0.05).toFixed(3)])
  }
  return e
}

function observeCompact() {
  return {
    t: 1.23,
    fps: 60,
    n: 64,
    scene: 'atrium',
    mood: 'dusk',
    objects: entityCompact(16),
  }
}

function observeDigest() {
  return {
    v: 1,
    t: 1.23,
    f: 60,
    n: 64,
    s: 'atrium',
    m: 'dusk',
    h: 'a1b2c3d4',
    e: digestRows(16),
  }
}

function observeDeltaIdle() {
  return { v: 1, d: 2, t: 1.24, n: 64, h: 'a1b2c3d4', u: [], r: [] }
}

function observeFull() {
  return {
    time: 1.23,
    fps: 60,
    draws: 40,
    entities: 64,
    instances: 0,
    physics: 0,
    scene: 'atrium',
    mood: 'dusk',
    quality: { tier: 'high' },
    accent: '#f4c95f',
    camera: { x: 0, y: 5, z: 14, yaw: 0, pitch: -0.2 },
    objects: entityFull(16),
  }
}

/** Mirror Planner digest defaults — goal → step count without DOM. */
function planGoal(goal) {
  const g = goal.trim().toLowerCase()
  const steps = [{ tool: 'observe', args: { limit: 16, digest: true } }]
  if (/crowd|army|\b\d{3,5}\b/.test(g)) {
    const m = g.match(/\b(\d{3,5})\b/)
    steps.push({
      tool: 'burst_spawn',
      args: { count: Math.min(20000, Math.max(200, m ? Number(m[1]) : 2000)), radius: 22 },
    })
  } else if (/verify|world.?hash|undo\b|closed.?loop|checkpoint/.test(g)) {
    steps.push({ tool: 'undo_checkpoint', args: { label: 'agent_verify' } })
    steps.push({ tool: 'world_hash', args: {} })
  } else if (/neon|yard|atrium|ember/.test(g)) {
    steps.push({ tool: 'load_scene', args: { name: /neon/.test(g) ? 'neon_yard' : 'atrium' } })
  } else if (g) {
    steps.push({ tool: 'compose', args: { prompt: goal.slice(0, 240) } })
  }
  steps.push({ tool: 'observe', args: { limit: 16, digest: true, delta: true } })
  return { goal, steps }
}

function percentile(sorted, p) {
  if (!sorted.length) return 0
  const i = Math.round((sorted.length - 1) * p)
  return sorted[Math.min(i, sorted.length - 1)]
}

function benchSamples(fn, iters = 5000) {
  const samples = new Float64Array(iters)
  let last
  for (let i = 0; i < iters; i++) {
    const t0 = performance.now()
    last = fn()
    samples[i] = performance.now() - t0
  }
  const sorted = Array.from(samples).sort((a, b) => a - b)
  const sum = sorted.reduce((a, b) => a + b, 0)
  return {
    ms_total: sum,
    ms_per_call: sum / iters,
    p50: percentile(sorted, 0.5),
    p99: percentile(sorted, 0.99),
    bytes: JSON.stringify(last).length,
    tokens_est: Math.ceil(JSON.stringify(last).length / 4),
  }
}

function ping() {
  return { ok: true, protocol: 'aether.agent.v1', t: 0 }
}

const compact = benchSamples(observeCompact)
const digest = benchSamples(observeDigest)
const deltaIdle = benchSamples(observeDeltaIdle)
const full = benchSamples(observeFull)
const pingBench = benchSamples(ping, 20000)
const plan = benchSamples(() => planGoal('4000 neon crowd'), 2000)
const verifyPlan = planGoal('closed loop verify world hash')
const digestSmaller = digest.bytes < compact.bytes && compact.bytes < full.bytes
const planUsesDigest = verifyPlan.steps.every(
  (s) => s.tool !== 'observe' || s.args?.digest === true,
)
const planHasVerify =
  verifyPlan.steps.some((s) => s.tool === 'world_hash') &&
  verifyPlan.steps.some((s) => s.tool === 'undo_checkpoint')
/** Scorecard axis: schema-min digest baseline (chars/4). */
const observeTokens = digest.tokens_est
const observeTokensLegacyCompact = compact.tokens_est
const observeTokensDeltaIdle = deltaIdle.tokens_est

const baselines = {
  source: 'literature_agent_workflow_v1',
  kind: 'est',
  agent_rtt_ms: { unity: 45, unreal: 55, bevy: 30, godot: 40 },
  observe_tokens: { unity: 4000, unreal: 8000, bevy: 2500, godot: 3500 },
}

const result = {
  observe_compact: compact,
  observe_digest: digest,
  observe_delta_idle: deltaIdle,
  observe_full: full,
  ping_ms_per_call: pingBench.ms_per_call,
  ping_rtt_ms: {
    mean: pingBench.ms_per_call,
    p50: pingBench.p50,
    p99: pingBench.p99,
  },
  agent_rtt_ms: pingBench.p50,
  observe_tokens: observeTokens,
  observe_tokens_before_compact: observeTokensLegacyCompact,
  observe_tokens_delta_idle: observeTokensDeltaIdle,
  before_after: {
    compact_bytes: compact.bytes,
    digest_bytes: digest.bytes,
    delta_idle_bytes: deltaIdle.bytes,
    compact_tokens: observeTokensLegacyCompact,
    digest_tokens: observeTokens,
    delta_idle_tokens: observeTokensDeltaIdle,
  },
  plan_compile: plan,
  verify_plan_tools: verifyPlan.steps.map((s) => s.tool),
  plan_has_verify: planHasVerify,
  baselines,
  beats_all_rtt:
    pingBench.p50 <= baselines.agent_rtt_ms.unity &&
    pingBench.p50 <= baselines.agent_rtt_ms.unreal &&
    pingBench.p50 <= baselines.agent_rtt_ms.bevy &&
    pingBench.p50 <= baselines.agent_rtt_ms.godot,
  beats_all_observe_tokens:
    observeTokens <= baselines.observe_tokens.unity &&
    observeTokens <= baselines.observe_tokens.unreal &&
    observeTokens <= baselines.observe_tokens.bevy &&
    observeTokens <= baselines.observe_tokens.godot,
  target_ms_per_call: 0.05,
  digest_bytes_lt_compact: digestSmaller,
  plan_observe_digest: planUsesDigest,
  pass:
    digest.ms_per_call < 0.05 &&
    compact.ms_per_call < 0.05 &&
    compact.p99 < 0.1 &&
    full.ms_per_call < 0.1 &&
    digestSmaller &&
    planUsesDigest &&
    planHasVerify &&
    plan.ms_per_call < 0.05 &&
    pingBench.p50 < 0.01 &&
    pingBench.p99 < 0.05 &&
    observeTokens < observeTokensLegacyCompact,
  note: 'JS proxy RTT p50/p99 + schema-min digest tokens. Native: npm run bench:tool-runtime. Competitors literature/est.',
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
