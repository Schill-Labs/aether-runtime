import type { InterestEntity } from './Interest'

export type EntityPose = InterestEntity

export type DeltaSnapshot = {
  seq: number
  t: number
  baselined: boolean
  upserts: EntityPose[]
  removes: number[]
}

/** Sequence + delta encoding against last published poses. */
export class DeltaCodec {
  private seq = 0
  private last = new Map<number, EntityPose>()

  encode(t: number, entities: EntityPose[], eps = 0.02): DeltaSnapshot {
    this.seq++
    const seen = new Set<number>()
    const upserts: EntityPose[] = []
    for (const e of entities) {
      seen.add(e.id)
      const prev = this.last.get(e.id)
      if (
        !prev ||
        Math.abs(prev.x - e.x) > eps ||
        Math.abs(prev.y - e.y) > eps ||
        Math.abs(prev.z - e.z) > eps ||
        prev.name !== e.name
      ) {
        upserts.push(e)
        this.last.set(e.id, { ...e })
      }
    }
    const removes: number[] = []
    for (const id of this.last.keys()) {
      if (!seen.has(id)) {
        removes.push(id)
        this.last.delete(id)
      }
    }
    return {
      seq: this.seq,
      t,
      baselined: this.seq === 1,
      upserts,
      removes,
    }
  }

  reset(): void {
    this.seq = 0
    this.last.clear()
  }

  snapshot() {
    return { seq: this.seq, tracked: this.last.size }
  }
}
