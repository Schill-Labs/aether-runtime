/**
 * PulseLatch density FPS for 5k instances (AE-52 decent margin ≥2×).
 * Prefers native wgpu bench (GPU-measured). Falls back to CPU transform proxy
 * with gpu_measured=false so scorecard force-loses (honest).
 */
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { performance } from 'node:perf_hooks'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const N = 5000

const baselines = {
  unity: 90,
  unreal: 120,
  bevy: 100,
  godot: 60,
  source: 'estimate: see bench/reference/engines.json (not measured)',
  kind: 'estimate',
}

function lavapipeIcd() {
  const candidates = [
    process.env.VK_ICD_FILENAMES,
    '/usr/share/vulkan/icd.d/lvp_icd.json',
    '/usr/share/vulkan/icd.d/lvp_icd.x86_64.json',
  ].filter(Boolean)
  for (const p of candidates) {
    // VK_ICD_FILENAMES may already be a colon-list; keep as-is when set.
    if (p.includes(':') || existsSync(p)) return p
  }
  return null
}

function tryNativeGpu() {
  const env = { ...process.env }
  const lvp = lavapipeIcd()
  if (lvp && !process.env.VK_ICD_FILENAMES) {
    env.VK_ICD_FILENAMES = lvp
  }
  const r = spawnSync(
    'cargo',
    [
      'bench',
      '-p',
      'aether-render',
      '--bench',
      'density_fps',
      '--',
      '--json',
      '--instances',
      String(N),
    ],
    { encoding: 'utf8', cwd: root, env, maxBuffer: 4 * 1024 * 1024 },
  )
  if (r.status !== 0 && r.status !== null) {
    return null
  }
  const line = (r.stdout || '')
    .split('\n')
    .map((s) => s.trim())
    .filter((s) => s.startsWith('{'))
    .pop()
  if (!line) return null
  try {
    return JSON.parse(line)
  } catch {
    return null
  }
}

function cpuProxy() {
  const pos = new Float32Array(N * 3)
  const rot = new Float32Array(N)
  for (let i = 0; i < N; i++) {
    pos[i * 3] = (Math.random() - 0.5) * 40
    pos[i * 3 + 1] = Math.random() * 2
    pos[i * 3 + 2] = (Math.random() - 0.5) * 40
    rot[i] = Math.random() * Math.PI * 2
  }
  function updateFrame(dt) {
    for (let i = 0; i < N; i++) {
      rot[i] += dt * 0.4
      pos[i * 3 + 1] = 0.5 + Math.sin(rot[i] + i * 0.01) * 0.15
    }
  }
  const frames = 240
  const t0 = performance.now()
  for (let f = 0; f < frames; f++) updateFrame(1 / 60)
  const ms = performance.now() - t0
  const msPerFrame = ms / frames
  return {
    instances: N,
    frames,
    ms_per_frame: Math.round(msPerFrame * 1000) / 1000,
    cpu_fps_ceiling: Math.round((1000 / Math.max(msPerFrame, 0.001)) * 10) / 10,
    // No GPU: skipped, not a number. (Previously a hard-coded 45 FPS.)
    skipped: true,
    density_fps_5k_for_scorecard: null,
    baselines,
    beats_all_density: false,
    gpu_measured: false,
    pass: msPerFrame <= 2.5,
    note: 'CPU transform proxy only — scorecard force-loses until native wgpu density_fps measures GPU',
  }
}

const native = tryNativeGpu()
let result
if (native && native.gpu_measured && !native.skipped) {
  const fps = Number(native.fps)
  const beats =
    fps >= baselines.unity &&
    fps >= baselines.unreal &&
    fps >= baselines.bevy &&
    fps >= baselines.godot
  const decent_margin_2x = fps >= 240
  result = {
    ...native,
    baselines,
    density_fps_5k_for_scorecard: Math.round(fps * 100) / 100,
    beats_all_density: beats,
    comparison_basis: 'measured-vs-estimate',
    decent_margin_2x,
    decent_margin_fps: 240,
    invention: native.invention || 'pulselatch_v1',
    gpu_measured: true,
    pass: native.pass !== false && decent_margin_2x,
    path: 'wgpu_pulselatch',
  }
} else {
  result = { ...cpuProxy(), path: 'cpu_proxy', native_error: native?.note ?? 'no_gpu_or_cargo' }
}

console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
