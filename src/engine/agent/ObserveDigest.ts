/** Agent-first observe digests — schema-min rows + optional delta + world_hash. Not editor dumps. */

export type DigestRow = [id: number, name: string, x: number, z: number]

export type ObserveDigest = {
  v: 1
  t: number
  f: number
  n: number
  s: string
  m: string
  h: string
  e: DigestRow[]
}

export type ObserveDelta = {
  v: 1
  d: number
  t: number
  n: number
  h: string
  u: DigestRow[]
  r: number[]
}

type Pose = { name: string; x: number; z: number }

const EPS = 0.001

export class ObserveDeltaTrack {
  private seq = 0
  private last = new Map<number, Pose>()

  reset(): void {
    this.seq = 0
    this.last.clear()
  }

  /** Full digest baseline — seeds delta state. */
  baseline(rows: DigestRow[]): { seq: number } {
    this.seq = 1
    this.last.clear()
    for (const [id, name, x, z] of rows) this.last.set(id, { name, x, z })
    return { seq: this.seq }
  }

  /** Incremental vs last baseline/delta. Updates tracked poses. */
  encode(rows: DigestRow[]): { seq: number; upserts: DigestRow[]; removes: number[] } {
    this.seq++
    const seen = new Set<number>()
    const upserts: DigestRow[] = []
    for (const row of rows) {
      const [id, name, x, z] = row
      seen.add(id)
      const prev = this.last.get(id)
      if (
        !prev ||
        prev.name !== name ||
        Math.abs(prev.x - x) > EPS ||
        Math.abs(prev.z - z) > EPS
      ) {
        upserts.push(row)
        this.last.set(id, { name, x, z })
      }
    }
    const removes: number[] = []
    for (const id of this.last.keys()) {
      if (!seen.has(id)) {
        removes.push(id)
        this.last.delete(id)
      }
    }
    return { seq: this.seq, upserts, removes }
  }
}

export function packDigest(args: {
  t: number
  fps: number
  n: number
  scene: string
  mood: string
  hash: string
  rows: DigestRow[]
}): ObserveDigest {
  return {
    v: 1,
    t: args.t,
    f: args.fps,
    n: args.n,
    s: args.scene,
    m: args.mood,
    h: args.hash,
    e: args.rows,
  }
}

export function packDelta(args: {
  seq: number
  t: number
  n: number
  hash: string
  upserts: DigestRow[]
  removes: number[]
}): ObserveDelta {
  return {
    v: 1,
    d: args.seq,
    t: args.t,
    n: args.n,
    h: args.hash,
    u: args.upserts,
    r: args.removes,
  }
}
