/// <reference lib="webworker" />
/**
 * Optional off-main-thread physics stepper.
 * Main thread posts {type:'step', dt, bodies:Float32Array} — worker returns positions.
 * For now mirrors JS SoA integrate+grid (no WASM-in-worker yet).
 */

const MAX = 4096
const STRIDE = 10

function step(data: Float32Array, count: number, dt: number): void {
  const gravity = -18
  const bounce = 0.35
  const damping = 0.12
  const cell = 2.5
  const invCell = 1 / cell
  const heads = new Int32Array(4096).fill(-1)
  const next = new Int32Array(MAX)
  const stampArr = new Int32Array(4096)
  let stamp = 1

  for (let i = 0; i < count; i++) {
    const o = i * STRIDE
    if (!data[o + 9] || !data[o + 7]) continue
    data[o + 4]! += gravity * dt
    data[o]! += data[o + 3]! * dt
    data[o + 1]! += data[o + 4]! * dt
    data[o + 2]! += data[o + 5]! * dt
    const r = data[o + 6]!
    if (data[o + 1]! < r) {
      data[o + 1] = r
      if (data[o + 4]! < 0) data[o + 4]! *= -bounce
      data[o + 3]! *= 1 - damping
      data[o + 5]! *= 1 - damping
    }
  }

  stamp++
  for (let i = 0; i < count; i++) {
    const o = i * STRIDE
    if (!data[o + 9] || !data[o + 7]) continue
    const cx = Math.floor(data[o]! * invCell)
    const cz = Math.floor(data[o + 2]! * invCell)
    const h = ((cx * 73856093) ^ (cz * 19349663)) & 4095
    if (stampArr[h] !== stamp) {
      stampArr[h] = stamp
      heads[h] = -1
    }
    next[i] = heads[h]!
    heads[h] = i
  }

  for (let i = 0; i < count; i++) {
    const o = i * STRIDE
    if (!data[o + 9] || !data[o + 7]) continue
    const cx = Math.floor(data[o]! * invCell)
    const cz = Math.floor(data[o + 2]! * invCell)
    for (let oz = -1; oz <= 1; oz++) {
      for (let ox = -1; ox <= 1; ox++) {
        const h = (((cx + ox) * 73856093) ^ ((cz + oz) * 19349663)) & 4095
        if (stampArr[h] !== stamp) continue
        let j = heads[h]!
        while (j >= 0) {
          if (j > i) {
            const oj = j * STRIDE
            const dx = data[oj]! - data[o]!
            const dy = data[oj + 1]! - data[o + 1]!
            const dz = data[oj + 2]! - data[o + 2]!
            const distSq = dx * dx + dy * dy + dz * dz
            const min = data[o + 6]! + data[oj + 6]!
            if (distSq < min * min && distSq > 0) {
              const dist = Math.sqrt(distSq)
              const push = (min - dist) * 0.5
              const inv = 1 / dist
              data[o]! -= dx * inv * push
              data[o + 1]! -= dy * inv * push
              data[o + 2]! -= dz * inv * push
              data[oj]! += dx * inv * push
              data[oj + 1]! += dy * inv * push
              data[oj + 2]! += dz * inv * push
            }
          }
          j = next[j]!
        }
      }
    }
  }
}

self.onmessage = (ev: MessageEvent) => {
  const msg = ev.data as { type: string; dt?: number; count?: number; buffer?: ArrayBuffer }
  if (msg.type === 'step' && msg.buffer && msg.count != null && msg.dt != null) {
    const data = new Float32Array(msg.buffer)
    step(data, msg.count, msg.dt)
    ;(self as unknown as Worker).postMessage({ type: 'done', buffer: msg.buffer }, [msg.buffer])
  }
}
