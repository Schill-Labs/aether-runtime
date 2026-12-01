/**
 * Scorecard axis `instanced_fill_5k_ms`.
 * Mirrors lean InstancedField / InstanceSoa fill (typed-array matrices + SoA bases).
 * Literature baselines: literature_agent_workflow_v1.
 */

const N = 5000
const RADIUS = 20
const ITERS = 80

function leanFill(n, radius) {
  const mats = new Float32Array(n * 16)
  const colors = new Float32Array(n * 3)
  const phases = new Float32Array(n)
  const speeds = new Float32Array(n)
  const baseY = new Float32Array(n)
  const baseX = new Float32Array(n)
  const baseZ = new Float32Array(n)
  const baseS = new Float32Array(n)
  const baseYaw = new Float32Array(n)
  const twoPi = Math.PI * 2
  const inv = 1 / n
  for (let i = 0; i < n; i++) {
    const a = i * inv * twoPi
    const r = radius * (0.35 + ((i * 417) % 100) * 0.01)
    const x = Math.cos(a) * r
    const z = Math.sin(a) * r
    const y = 0.6 + ((i * 91) % 40) * 0.05
    const s = 0.55 + ((i * 53) % 50) * 0.0125
    phases[i] = ((i * 19) % 100) * 0.0625
    speeds[i] = 0.6 + ((i * 7) % 40) * 0.025
    baseY[i] = y
    baseX[i] = x
    baseZ[i] = z
    baseS[i] = s
    baseYaw[i] = a
    const cy = Math.cos(a)
    const sy = Math.sin(a)
    const o = i << 4
    mats[o] = s * cy
    mats[o + 2] = -s * sy
    mats[o + 5] = s
    mats[o + 8] = s * sy
    mats[o + 10] = s * cy
    mats[o + 12] = x
    mats[o + 13] = y
    mats[o + 14] = z
    mats[o + 15] = 1
    const c = i * 3
    const t = i * inv
    colors[c] = 0.55 + t * 0.25
    colors[c + 1] = 0.42 + t * 0.08
    colors[c + 2] = 0.28
  }
  return { count: n, mats, colors }
}

// warmup
for (let i = 0; i < 10; i++) leanFill(N, RADIUS)

const t0 = performance.now()
for (let i = 0; i < ITERS; i++) leanFill(N, RADIUS)
const ms = (performance.now() - t0) / ITERS

const baselines = {
  unity: 4,
  unreal: 5,
  bevy: 2,
  godot: 6,
  source: 'literature_agent_workflow_v1',
}

const beats_all =
  ms <= baselines.unity &&
  ms <= baselines.unreal &&
  ms <= baselines.bevy &&
  ms <= baselines.godot

const result = {
  axis: 'instanced_fill_5k_ms',
  N,
  iters: ITERS,
  ms_per_fill: ms,
  backend: 'instance_soa_js',
  baselines,
  beats_all,
  pass: beats_all && ms < 2,
  note: 'Lean typed-array SoA fill (parity with InstancedField / aether-core InstanceSoa)',
}

console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
