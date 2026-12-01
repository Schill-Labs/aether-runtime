/** Main-thread bridge for physics.worker — 1-frame-lag optional path. */

export class WorkerPhysics {
  private worker: Worker | null = null
  private pending: ArrayBuffer | null = null
  private ready = true
  lastMs = 0

  start(): boolean {
    if (this.worker) return true
    try {
      this.worker = new Worker(new URL('./physics.worker.ts', import.meta.url), { type: 'module' })
      this.worker.onmessage = (ev: MessageEvent) => {
        const msg = ev.data as { type: string; buffer?: ArrayBuffer }
        if (msg.type === 'done' && msg.buffer) {
          this.pending = msg.buffer
          this.ready = true
        }
      }
      return true
    } catch {
      this.worker = null
      return false
    }
  }

  /** Kick async step; returns previous completed buffer if any. */
  stepAsync(data: Float32Array, count: number, dt: number): Float32Array | null {
    if (!this.worker || !this.ready) return null
    this.ready = false
    const t0 = performance.now()
    const copy = data.slice().buffer
    this.worker.postMessage({ type: 'step', dt, count, buffer: copy }, [copy])
    this.lastMs = performance.now() - t0
    if (!this.pending) return null
    const out = new Float32Array(this.pending)
    this.pending = null
    return out
  }

  dispose(): void {
    this.worker?.terminate()
    this.worker = null
  }
}
