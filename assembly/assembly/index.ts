/** Aether SoA physics — StaticArray backing for fast WASM + JS bulk views. */

const MAX: i32 = 4096
const STRIDE: i32 = 10
// Layout: px py pz vx vy vz radius invMass entityId alive
const data = new StaticArray<f32>(MAX * STRIDE)

const cellHeads = new StaticArray<i32>(4096)
const cellNext = new StaticArray<i32>(MAX)
const cellStamp = new StaticArray<i32>(4096)

let count: i32 = 0
let stamp: i32 = 1
const freeList = new StaticArray<i32>(MAX)
let freeTop: i32 = 0

function hashCell(cx: i32, cz: i32): i32 {
  let h = (cx * 73856093) ^ (cz * 19349663)
  h = (h ^ (h >>> 16)) * 0x45d9f3b
  return h
}

function off(i: i32): i32 {
  return i * STRIDE
}

export function maxBodies(): i32 {
  return MAX
}
export function stride(): i32 {
  return STRIDE
}
export function dataPtr(): usize {
  return changetype<usize>(data)
}

export function clear(): void {
  for (let i: i32 = 0; i < data.length; i++) data[i] = 0
  count = 0
  freeTop = 0
}

export function bodyCount(): i32 {
  return count
}

export function alloc(eid: i32, x: f32, y: f32, z: f32, r: f32, mass: f32): i32 {
  let i: i32
  if (freeTop > 0) {
    freeTop--
    i = freeList[freeTop]
  } else {
    i = count
    count = count + 1
  }
  if (i >= MAX) return -1
  const o = off(i)
  data[o] = x
  data[o + 1] = y
  data[o + 2] = z
  data[o + 3] = 0
  data[o + 4] = 0
  data[o + 5] = 0
  data[o + 6] = r
  data[o + 7] = mass > 0 ? 1.0 / mass : 0
  data[o + 8] = eid as f32
  data[o + 9] = 1
  return i
}

export function freeEntity(eid: i32): void {
  for (let i: i32 = 0; i < count; i++) {
    const o = off(i)
    if (data[o + 9] != 0 && (data[o + 8] as i32) == eid) {
      data[o + 9] = 0
      if (freeTop < MAX) {
        freeList[freeTop] = i
        freeTop++
      }
      return
    }
  }
}

export function impulse(eid: i32, ix: f32, iy: f32, iz: f32): i32 {
  for (let i: i32 = 0; i < count; i++) {
    const o = off(i)
    if (data[o + 9] != 0 && (data[o + 8] as i32) == eid) {
      const im = data[o + 7]
      data[o + 3] = data[o + 3] + ix * im
      data[o + 4] = data[o + 4] + iy * im
      data[o + 5] = data[o + 5] + iz * im
      return 1
    }
  }
  return 0
}

export function step(dt: f32): i32 {
  const gravity: f32 = -18
  const bounce: f32 = 0.35
  const damping: f32 = 0.12
  const cell: f32 = 2.5
  const invCell: f32 = 1.0 / cell
  let active: i32 = 0

  for (let i: i32 = 0; i < count; i++) {
    const o = off(i)
    if (data[o + 9] == 0) continue
    active++
    if (data[o + 7] == 0) continue
    data[o + 4] = data[o + 4] + gravity * dt
    data[o] = data[o] + data[o + 3] * dt
    data[o + 1] = data[o + 1] + data[o + 4] * dt
    data[o + 2] = data[o + 2] + data[o + 5] * dt
    const r = data[o + 6]
    if (data[o + 1] < r) {
      data[o + 1] = r
      if (data[o + 4] < 0) data[o + 4] = data[o + 4] * -bounce
      data[o + 3] = data[o + 3] * (1 - damping)
      data[o + 5] = data[o + 5] * (1 - damping)
      if (Math.abs(data[o + 4]) < 0.4) data[o + 4] = 0
    }
  }

  stamp = stamp + 1
  if (stamp == 0) {
    for (let h: i32 = 0; h < 4096; h++) cellStamp[h] = 0
    stamp = 1
  }

  for (let i: i32 = 0; i < count; i++) {
    const o = off(i)
    if (data[o + 9] == 0 || data[o + 7] == 0) continue
    const cx = Mathf.floor(data[o] * invCell) as i32
    const cz = Mathf.floor(data[o + 2] * invCell) as i32
    const h = hashCell(cx, cz) & 4095
    if (cellStamp[h] != stamp) {
      cellStamp[h] = stamp
      cellHeads[h] = -1
    }
    cellNext[i] = cellHeads[h]
    cellHeads[h] = i
  }

  for (let i: i32 = 0; i < count; i++) {
    const o = off(i)
    if (data[o + 9] == 0 || data[o + 7] == 0) continue
    const cx = Mathf.floor(data[o] * invCell) as i32
    const cz = Mathf.floor(data[o + 2] * invCell) as i32
    for (let oz: i32 = -1; oz <= 1; oz++) {
      for (let ox: i32 = -1; ox <= 1; ox++) {
        const h = hashCell(cx + ox, cz + oz) & 4095
        if (cellStamp[h] != stamp) continue
        let j = cellHeads[h]
        while (j >= 0) {
          if (j > i) {
            const oj = off(j)
            const dx = data[oj] - data[o]
            const dy = data[oj + 1] - data[o + 1]
            const dz = data[oj + 2] - data[o + 2]
            const distSq = dx * dx + dy * dy + dz * dz
            const min = data[o + 6] + data[oj + 6]
            if (distSq < min * min && distSq > 0) {
              const dist = Mathf.sqrt(distSq)
              const inv = 1.0 / dist
              const nx = dx * inv
              const ny = dy * inv
              const nz = dz * inv
              const imi = data[o + 7]
              const imj = data[oj + 7]
              const imSum = imi + imj
              if (imSum > 0) {
                const push = (min - dist) / imSum
                data[o] = f32(data[o] - nx * push * imi)
                data[o + 1] = f32(data[o + 1] - ny * push * imi)
                data[o + 2] = f32(data[o + 2] - nz * push * imi)
                data[oj] = f32(data[oj] + nx * push * imj)
                data[oj + 1] = f32(data[oj + 1] + ny * push * imj)
                data[oj + 2] = f32(data[oj + 2] + nz * push * imj)
                const rvx = data[oj + 3] - data[o + 3]
                const rvy = data[oj + 4] - data[o + 4]
                const rvz = data[oj + 5] - data[o + 5]
                const vn = rvx * nx + rvy * ny + rvz * nz
                if (vn < 0) {
                  const jn = (-(1.0 + bounce) * vn) / imSum
                  data[o + 3] = f32(data[o + 3] - jn * nx * imi)
                  data[o + 4] = f32(data[o + 4] - jn * ny * imi)
                  data[o + 5] = f32(data[o + 5] - jn * nz * imi)
                  data[oj + 3] = f32(data[oj + 3] + jn * nx * imj)
                  data[oj + 4] = f32(data[oj + 4] + jn * ny * imj)
                  data[oj + 5] = f32(data[oj + 5] + jn * nz * imj)
                }
              }
            }
          }
          j = cellNext[j]
        }
      }
    }
  }
  return active
}
