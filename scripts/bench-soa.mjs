/** Headless SoA physics microbench — mirrors SoaStore hashed broadphase. */
import { performance } from 'node:perf_hooks'

const MAX = 4096
const N = 2000
const alive = new Uint8Array(MAX)
const px = new Float32Array(MAX)
const py = new Float32Array(MAX)
const pz = new Float32Array(MAX)
const vx = new Float32Array(MAX)
const vy = new Float32Array(MAX)
const vz = new Float32Array(MAX)
const radius = new Float32Array(MAX)
const invMass = new Float32Array(MAX)
const cellHeads = new Int32Array(4096).fill(-1)
const cellNext = new Int32Array(MAX)
const cellStamp = new Int32Array(4096)
let stamp = 1

for (let i = 0; i < N; i++) {
  alive[i] = 1
  px[i] = (Math.random() - 0.5) * 40
  py[i] = 1 + Math.random() * 5
  pz[i] = (Math.random() - 0.5) * 40
  radius[i] = 0.5
  invMass[i] = 1
}

function hashCell(cx, cz) {
  let h = (cx * 73856093) ^ (cz * 19349663)
  h = (h ^ (h >>> 16)) * 0x45d9f3b
  return h
}

function step(dt) {
  const cell = 2.5
  const invCell = 1 / cell
  for (let i = 0; i < N; i++) {
    vy[i] += -18 * dt
    px[i] += vx[i] * dt
    py[i] += vy[i] * dt
    pz[i] += vz[i] * dt
    if (py[i] < radius[i]) {
      py[i] = radius[i]
      vy[i] *= -0.35
    }
  }
  stamp = (stamp + 1) | 0
  if (stamp === 0) {
    cellStamp.fill(0)
    stamp = 1
  }
  for (let i = 0; i < N; i++) {
    const h = hashCell(Math.floor(px[i] * invCell), Math.floor(pz[i] * invCell)) & 4095
    if (cellStamp[h] !== stamp) {
      cellStamp[h] = stamp
      cellHeads[h] = -1
    }
    cellNext[i] = cellHeads[h]
    cellHeads[h] = i
  }
  let contacts = 0
  for (let i = 0; i < N; i++) {
    const cx = Math.floor(px[i] * invCell)
    const cz = Math.floor(pz[i] * invCell)
    for (let oz = -1; oz <= 1; oz++) {
      for (let ox = -1; ox <= 1; ox++) {
        const h = hashCell(cx + ox, cz + oz) & 4095
        if (cellStamp[h] !== stamp) continue
        let j = cellHeads[h]
        while (j >= 0) {
          if (j > i) {
            const dx = px[j] - px[i]
            const dy = py[j] - py[i]
            const dz = pz[j] - pz[i]
            const distSq = dx * dx + dy * dy + dz * dz
            const min = radius[i] + radius[j]
            if (distSq < min * min && distSq > 0) {
              contacts++
              const dist = Math.sqrt(distSq)
              const push = (min - dist) * 0.5
              const inv = 1 / dist
              px[i] -= dx * inv * push
              py[i] -= dy * inv * push
              pz[i] -= dz * inv * push
              px[j] += dx * inv * push
              py[j] += dy * inv * push
              pz[j] += dz * inv * push
            }
          }
          j = cellNext[j]
        }
      }
    }
  }
  return contacts
}

const frames = 600
const t0 = performance.now()
let contacts = 0
for (let f = 0; f < frames; f++) contacts = step(1 / 60)
const ms = performance.now() - t0
const per = ms / frames
const baselines = {
  soa_step_ms: { unity: 0.5, unreal: 0.35, bevy: 0.25, godot: 0.7 },
  source: 'literature_agent_workflow_v1',
}
const msPer = Math.round(per * 1000) / 1000
console.log(
  JSON.stringify(
    {
      bodies: N,
      frames,
      total_ms: Math.round(ms * 100) / 100,
      ms_per_frame: msPer,
      soa_step_ms: msPer,
      last_contacts: contacts,
      baselines,
      beats_all_soa:
        msPer <= baselines.soa_step_ms.unity &&
        msPer <= baselines.soa_step_ms.unreal &&
        msPer <= baselines.soa_step_ms.bevy &&
        msPer <= baselines.soa_step_ms.godot,
      target_ms_per_frame: 1.5,
      pass: per <= 1.5,
      note: 'JS SoA hashed broadphase — compare to native PhysX/Chaos/Rapier baselines',
    },
    null,
    2,
  ),
)
