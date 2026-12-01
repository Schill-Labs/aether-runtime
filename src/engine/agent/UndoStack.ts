import type { WorldSnapshot } from '../world/Snapshot'

function emptySnap(): WorldSnapshot {
  return {
    version: 1,
    mood: '',
    scene: undefined,
    camera: { x: 0, y: 0, z: 0, yaw: 0, pitch: 0 },
    entities: [],
    instances: 0,
    quality: '',
  }
}

/** Agent-mutation undo with checkpoint pooling (sellable vs opaque editor history). */
export class UndoStack {
  private readonly stack: Array<{ label: string; snap: WorldSnapshot }> = []
  private readonly pool: WorldSnapshot[] = []
  private readonly max: number

  constructor(max = 32) {
    this.max = Math.max(1, max)
  }

  /** Borrow a pooled snap for `captureWorldInto` before `push`. */
  acquire(): WorldSnapshot {
    return this.pool.pop() ?? emptySnap()
  }

  /** Return a snap after undo restore — keeps entity[] capacity. */
  release(snap: WorldSnapshot): void {
    snap.entities.length = 0
    if (this.pool.length < this.max) this.pool.push(snap)
  }

  push(label: string, snap: WorldSnapshot): void {
    this.stack.push({ label, snap })
    while (this.stack.length > this.max) {
      const old = this.stack.shift()
      if (old) this.release(old.snap)
    }
  }

  pop(): { label: string; snap: WorldSnapshot } | null {
    return this.stack.pop() ?? null
  }

  peek(): { label: string } | null {
    const top = this.stack[this.stack.length - 1]
    return top ? { label: top.label } : null
  }

  clear(): void {
    while (this.stack.length) {
      const e = this.stack.pop()
      if (e) this.release(e.snap)
    }
  }

  poolSize(): number {
    return this.pool.length
  }

  snapshot() {
    return {
      depth: this.stack.length,
      top: this.peek()?.label ?? null,
      pool: this.pool.length,
    }
  }
}
