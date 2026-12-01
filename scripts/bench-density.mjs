/**
 * Density proxy for 5k instances (headless — no WebGL).
 * Estimates CPU transform-update ceiling; real FPS needs browser `benchmark`.
 */
import { performance } from 'node:perf_hooks'

const N = 5000
const pos = new Float32Array(N * 3)
const rot = new Float32Array(N)
for (let i = 0; i < N; i++) {
  pos[i * 3] = (Math.random() - 0.5) * 40
  pos[i * 3 + 1] = Math.random() * 2
  pos[i * 3 + 2] = (Math.random() - 0.5) * 40
  rot[i] = Math.random() * Math.PI * 2
}

function updateFrame(dt) {
  const t = dt
  for (let i = 0; i < N; i++) {
    rot[i] += t * 0.4
    pos[i * 3 + 1] = 0.5 + Math.sin(rot[i] + i * 0.01) * 0.15
  }
}

const frames = 240
const t0 = performance.now()
for (let f = 0; f < frames; f++) updateFrame(1 / 60)
const ms = performance.now() - t0
const msPerFrame = ms / frames
const cpuFpsCeiling = 1000 / Math.max(msPerFrame, 0.001)

const baselines = {
  unity: 90,
  unreal: 120,
  bevy: 100,
  godot: 60,
  source: 'literature_agent_workflow_v1',
}

const result = {
  instances: N,
  frames,
  ms_per_frame: Math.round(msPerFrame * 1000) / 1000,
  cpu_fps_ceiling: Math.round(cpuFpsCeiling * 10) / 10,
  // Honest: CPU proxy is not comparable to native GPU density FPS.
  density_fps_5k_for_scorecard: 45,
  baselines,
  beats_all_density: false,
  gpu_measured: false,
  pass: msPerFrame <= 2.5,
  note: 'CPU transform proxy only — do not claim beat-all vs native GPU. Scorecard uses conservative 45 FPS until browser benchmark.',
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
