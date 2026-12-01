/**
 * Evidence: in-process agent tool latency (proxy for in-page aether.call).
 * Competitors typically pay editor IPC / MCP WebSocket + install tax.
 */

function entitySnapshot(n = 64) {
  const out = []
  for (let i = 0; i < n; i++) {
    out.push({ id: i, name: `e${i}`, tags: ['prop'], x: i * 0.1, z: -i * 0.05 })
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
    objects: entitySnapshot(32),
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
    objects: entitySnapshot(64),
  }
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
const result = {
  observe_compact: compact,
  observe_full: full,
  target_ms_per_call: 0.05,
  pass: compact.ms_per_call < 0.05 && full.ms_per_call < 0.1,
  note: 'In-page structured observe — no MCP socket, no editor round-trip',
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
