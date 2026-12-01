/**
 * Evidence: in-process agent tool latency (proxy for in-page aether.call).
 * Competitors typically pay editor IPC / MCP WebSocket + install tax.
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

/** Mirror Planner compact defaults — goal → step count without DOM. */
function planGoal(goal) {
  const g = goal.trim().toLowerCase()
  const steps = [{ tool: 'observe', args: { limit: 16, compact: true } }]
  if (/crowd|army|\b\d{3,5}\b/.test(g)) {
    const m = g.match(/\b(\d{3,5})\b/)
    steps.push({
      tool: 'burst_spawn',
      args: { count: Math.min(20000, Math.max(200, m ? Number(m[1]) : 2000)), radius: 22 },
    })
  } else if (/verify|world.?hash|undo\b/.test(g)) {
    steps.push({ tool: 'undo_checkpoint', args: { label: 'agent_verify' } })
    steps.push({ tool: 'world_hash', args: {} })
  } else if (/neon|yard|atrium|ember/.test(g)) {
    steps.push({ tool: 'load_scene', args: { name: /neon/.test(g) ? 'neon_yard' : 'atrium' } })
  } else if (g) {
    steps.push({ tool: 'compose', args: { prompt: goal.slice(0, 240) } })
  }
  steps.push({ tool: 'observe', args: { limit: 16, compact: true } })
  return { goal, steps }
}

function bench(fn, iters = 5000) {
  const t0 = performance.now()
  let last
  for (let i = 0; i < iters; i++) last = fn()
  const ms = performance.now() - t0
  return { ms_total: ms, ms_per_call: ms / iters, bytes: JSON.stringify(last).length }
}

const compact = bench(observeCompact)
const full = bench(observeFull)
const plan = bench(() => planGoal('4000 neon crowd'), 2000)
const verifyPlan = planGoal('closed loop verify world hash')
const compactSmaller = compact.bytes < full.bytes
const planUsesCompact = verifyPlan.steps.every(
  (s) => s.tool !== 'observe' || s.args?.compact === true,
)

const result = {
  observe_compact: compact,
  observe_full: full,
  plan_compile: plan,
  verify_plan_tools: verifyPlan.steps.map((s) => s.tool),
  target_ms_per_call: 0.05,
  compact_bytes_lt_full: compactSmaller,
  plan_observe_compact: planUsesCompact,
  pass:
    compact.ms_per_call < 0.05 &&
    full.ms_per_call < 0.1 &&
    compactSmaller &&
    planUsesCompact &&
    plan.ms_per_call < 0.05,
  note: 'In-page structured observe + plan compile — no MCP socket, no editor round-trip',
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
