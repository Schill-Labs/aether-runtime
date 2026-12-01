export type PoseSample = {
  t: number
  x: number
  y: number
  z: number
}

/** Ring buffer of pose samples with delayed interpolation (client-side net smoothing). */
export class InterpBuffer {
  private readonly samples: PoseSample[] = []
  private readonly max: number
  /** Render behind latest sample by this many seconds. */
  delay: number

  constructor(max = 32, delay = 0.1) {
    this.max = max
    this.delay = delay
  }

  push(sample: PoseSample): void {
    this.samples.push(sample)
    while (this.samples.length > this.max) this.samples.shift()
  }

  /** Sample at renderTime - delay. */
  sample(now: number): PoseSample | null {
    if (!this.samples.length) return null
    const target = now - this.delay
    if (this.samples.length === 1) return { ...this.samples[0]! }
    // Find surrounding samples
    let a = this.samples[0]!
    let b = this.samples[this.samples.length - 1]!
    for (let i = 0; i < this.samples.length - 1; i++) {
      const s0 = this.samples[i]!
      const s1 = this.samples[i + 1]!
      if (s0.t <= target && s1.t >= target) {
        a = s0
        b = s1
        break
      }
      if (s1.t < target) {
        a = s1
        b = s1
      }
    }
    const dt = b.t - a.t
    const u = dt > 1e-6 ? (target - a.t) / dt : 0
    const t = Math.max(0, Math.min(1, u))
    return {
      t: target,
      x: a.x + (b.x - a.x) * t,
      y: a.y + (b.y - a.y) * t,
      z: a.z + (b.z - a.z) * t,
    }
  }

  clear(): void {
    this.samples.length = 0
  }

  snapshot() {
    return { samples: this.samples.length, delay: this.delay }
  }
}

/** Per-entity prediction: integrate velocity locally until next authoritative sample. */
export class PredictionClock {
  private readonly poses = new Map<number, { x: number; y: number; z: number; vx: number; vy: number; vz: number; t: number }>()

  correct(id: number, x: number, y: number, z: number, t: number): void {
    const prev = this.poses.get(id)
    if (prev && t > prev.t) {
      const dt = Math.max(1e-3, t - prev.t)
      this.poses.set(id, {
        x,
        y,
        z,
        vx: (x - prev.x) / dt,
        vy: (y - prev.y) / dt,
        vz: (z - prev.z) / dt,
        t,
      })
    } else {
      this.poses.set(id, { x, y, z, vx: 0, vy: 0, vz: 0, t })
    }
  }

  predict(id: number, now: number): { x: number; y: number; z: number } | null {
    const p = this.poses.get(id)
    if (!p) return null
    const dt = Math.max(0, now - p.t)
    return {
      x: p.x + p.vx * dt,
      y: p.y + p.vy * dt,
      z: p.z + p.vz * dt,
    }
  }

  clear(): void {
    this.poses.clear()
  }

  snapshot() {
    return { tracked: this.poses.size }
  }
}
