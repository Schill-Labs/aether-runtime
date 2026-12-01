/** Dense SoA store — hot path designed to port to WASM without API change. */

export const MAX_BODIES = 4096

export class SoaStore {
  readonly alive = new Uint8Array(MAX_BODIES)
  readonly entityId = new Int32Array(MAX_BODIES)
  readonly px = new Float32Array(MAX_BODIES)
  readonly py = new Float32Array(MAX_BODIES)
  readonly pz = new Float32Array(MAX_BODIES)
  readonly vx = new Float32Array(MAX_BODIES)
  readonly vy = new Float32Array(MAX_BODIES)
  readonly vz = new Float32Array(MAX_BODIES)
  readonly radius = new Float32Array(MAX_BODIES)
  readonly invMass = new Float32Array(MAX_BODIES)
  count = 0
  private free: number[] = []
  private readonly byEntity = new Map<number, number>()

  // Reused broadphase scratch (no per-frame Map alloc)
  private readonly cellHeads = new Int32Array(4096).fill(-1)
  private readonly cellNext = new Int32Array(MAX_BODIES)
  private readonly cellKeys = new Int32Array(MAX_BODIES)
  private stamp = 1
  private readonly cellStamp = new Int32Array(4096)

  alloc(entityId: number, x: number, y: number, z: number, radius: number, mass: number): number {
    const i = this.free.pop() ?? this.count++
    if (i >= MAX_BODIES) throw new Error('SoaStore full')
    this.alive[i] = 1
    this.entityId[i] = entityId
    this.px[i] = x
    this.py[i] = y
    this.pz[i] = z
    this.vx[i] = 0
    this.vy[i] = 0
    this.vz[i] = 0
    this.radius[i] = radius
    this.invMass[i] = mass > 0 ? 1 / mass : 0
    this.byEntity.set(entityId, i)
    return i
  }

  freeEntity(entityId: number): void {
    const i = this.byEntity.get(entityId)
    if (i == null) return
    this.alive[i] = 0
    this.byEntity.delete(entityId)
    this.free.push(i)
  }

  indexOf(entityId: number): number | undefined {
    return this.byEntity.get(entityId)
  }

  clear(): void {
    this.alive.fill(0)
    this.byEntity.clear()
    this.free.length = 0
    this.count = 0
  }

  /** Gravity + integrate + ground + hashed grid broadphase. */
  step(dt: number, gravity = -18, bounce = 0.35, damping = 0.12, cell = 2.5): number {
    const n = this.count
    let active = 0
    for (let i = 0; i < n; i++) {
      if (!this.alive[i]) continue
      active++
      if (this.invMass[i] === 0) continue
      this.vy[i]! += gravity * dt
      this.px[i]! += this.vx[i]! * dt
      this.py[i]! += this.vy[i]! * dt
      this.pz[i]! += this.vz[i]! * dt
      const r = this.radius[i]!
      if (this.py[i]! < r) {
        this.py[i] = r
        if (this.vy[i]! < 0) this.vy[i]! *= -bounce
        this.vx[i]! *= 1 - damping
        this.vz[i]! *= 1 - damping
        if (Math.abs(this.vy[i]!) < 0.4) this.vy[i] = 0
      }
    }

    this.stamp = (this.stamp + 1) | 0
    if (this.stamp === 0) {
      this.cellStamp.fill(0)
      this.stamp = 1
    }

    const invCell = 1 / cell
    for (let i = 0; i < n; i++) {
      if (!this.alive[i] || this.invMass[i] === 0) continue
      const cx = Math.floor(this.px[i]! * invCell)
      const cz = Math.floor(this.pz[i]! * invCell)
      const h = hashCell(cx, cz) & 4095
      this.cellKeys[i] = (cx << 16) ^ (cz & 0xffff)
      if (this.cellStamp[h] !== this.stamp) {
        this.cellStamp[h] = this.stamp
        this.cellHeads[h] = -1
      }
      this.cellNext[i] = this.cellHeads[h]!
      this.cellHeads[h] = i
    }

    for (let i = 0; i < n; i++) {
      if (!this.alive[i] || this.invMass[i] === 0) continue
      const cx = Math.floor(this.px[i]! * invCell)
      const cz = Math.floor(this.pz[i]! * invCell)
      for (let oz = -1; oz <= 1; oz++) {
        for (let ox = -1; ox <= 1; ox++) {
          const h = hashCell(cx + ox, cz + oz) & 4095
          if (this.cellStamp[h] !== this.stamp) continue
          let j = this.cellHeads[h]!
          while (j >= 0) {
            if (j > i) {
              const dx = this.px[j]! - this.px[i]!
              const dy = this.py[j]! - this.py[i]!
              const dz = this.pz[j]! - this.pz[i]!
              const distSq = dx * dx + dy * dy + dz * dz
              const min = this.radius[i]! + this.radius[j]!
              if (distSq < min * min && distSq > 0) {
                const dist = Math.sqrt(distSq)
                const inv = 1 / dist
                const nx = dx * inv
                const ny = dy * inv
                const nz = dz * inv
                const imi = this.invMass[i]!
                const imj = this.invMass[j]!
                const imSum = imi + imj
                if (imSum <= 0) continue
                // Positional correction (Baumgarte-ish)
                const push = (min - dist) / imSum
                this.px[i]! -= nx * push * imi
                this.py[i]! -= ny * push * imi
                this.pz[i]! -= nz * push * imi
                this.px[j]! += nx * push * imj
                this.py[j]! += ny * push * imj
                this.pz[j]! += nz * push * imj
                // Relative velocity along normal
                const rvx = this.vx[j]! - this.vx[i]!
                const rvy = this.vy[j]! - this.vy[i]!
                const rvz = this.vz[j]! - this.vz[i]!
                const vn = rvx * nx + rvy * ny + rvz * nz
                if (vn < 0) {
                  const e = bounce
                  const jn = (-(1 + e) * vn) / imSum
                  this.vx[i]! -= jn * nx * imi
                  this.vy[i]! -= jn * ny * imi
                  this.vz[i]! -= jn * nz * imi
                  this.vx[j]! += jn * nx * imj
                  this.vy[j]! += jn * ny * imj
                  this.vz[j]! += jn * nz * imj
                  // Coulomb friction on tangential
                  let tx = rvx - vn * nx
                  let ty = rvy - vn * ny
                  let tz = rvz - vn * nz
                  const tlen = Math.hypot(tx, ty, tz)
                  if (tlen > 1e-6) {
                    tx /= tlen
                    ty /= tlen
                    tz /= tlen
                    const jt = Math.min(tlen / imSum, Math.abs(jn) * 0.35)
                    this.vx[i]! += jt * tx * imi
                    this.vy[i]! += jt * ty * imi
                    this.vz[i]! += jt * tz * imi
                    this.vx[j]! -= jt * tx * imj
                    this.vy[j]! -= jt * ty * imj
                    this.vz[j]! -= jt * tz * imj
                  }
                }
              }
            }
            j = this.cellNext[j]!
          }
        }
      }
    }
    return active
  }

  impulse(entityId: number, ix: number, iy: number, iz: number): boolean {
    const i = this.byEntity.get(entityId)
    if (i == null || !this.alive[i]) return false
    const im = this.invMass[i]!
    this.vx[i]! += ix * im
    this.vy[i]! += iy * im
    this.vz[i]! += iz * im
    return true
  }
}

function hashCell(cx: number, cz: number): number {
  let h = (cx * 73856093) ^ (cz * 19349663)
  h = (h ^ (h >>> 16)) * 0x45d9f3b
  return h
}
