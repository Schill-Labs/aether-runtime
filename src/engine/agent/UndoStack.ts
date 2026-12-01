import type { WorldSnapshot } from '../world/Snapshot'

/** Agent-mutation undo — restores prior WorldSnapshot (sellable vs opaque editor history). */
export class UndoStack {
  private readonly stack: Array<{ label: string; snap: WorldSnapshot }> = []
  private readonly max: number

  constructor(max = 32) {
    this.max = max
  }

  push(label: string, snap: WorldSnapshot): void {
    this.stack.push({ label, snap })
    while (this.stack.length > this.max) this.stack.shift()
  }

  pop(): { label: string; snap: WorldSnapshot } | null {
    return this.stack.pop() ?? null
  }

  peek(): { label: string } | null {
    const top = this.stack[this.stack.length - 1]
    return top ? { label: top.label } : null
  }

  clear(): void {
    this.stack.length = 0
  }

  snapshot() {
    return {
      depth: this.stack.length,
      top: this.peek()?.label ?? null,
    }
  }
}
