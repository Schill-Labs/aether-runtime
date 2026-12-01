import { SoaStore } from './SoaStore'

type WasmExports = {
  memory: WebAssembly.Memory
  clear(): void
  bodyCount(): number
  maxBodies(): number
  stride(): number
  dataPtr(): number
  alloc(eid: number, x: number, y: number, z: number, r: number, mass: number): number
  freeEntity(eid: number): void
  impulse(eid: number, ix: number, iy: number, iz: number): number
  step(dt: number): number
}

export type PhysicsBackend = 'wasm' | 'js'

/** Prefer WASM SoA with bulk memory views; fall back to JS SoaStore. */
export class PhysicsEngine {
  backend: PhysicsBackend = 'js'
  private wasm: WasmExports | null = null
  private view: Float32Array | null = null
  private stride = 10
  private readonly js = new SoaStore()

  async init(url = '/wasm/physics.wasm'): Promise<PhysicsBackend> {
    try {
      const res = await fetch(url)
      if (!res.ok) throw new Error(`wasm http ${res.status}`)
      const buf = await res.arrayBuffer()
      const { instance } = await WebAssembly.instantiate(buf, {
        env: {
          abort: () => {
            throw new Error('aether wasm abort')
          },
        },
      })
      this.wasm = instance.exports as unknown as WasmExports
      this.stride = this.wasm.stride()
      this.refreshView()
      this.wasm.clear()
      // Race a tiny workload — pick the faster backend on this device.
      this.backend = this.pickFasterBackend()
    } catch {
      this.backend = 'js'
      this.js.clear()
    }
    return this.backend
  }

  /** Prefer whichever SoA path wins a local microbench (often JS on V8). */
  private pickFasterBackend(): PhysicsBackend {
    if (!this.wasm) return 'js'
    const N = 800
    const frames = 40
    const seed = (salt: number) => {
      this.wasm!.clear()
      this.js.clear()
      for (let i2 = 0; i2 < N; i2++) {
        const x = ((i2 * 17 + salt) % 100) - 50
        const z = ((i2 * 31 + salt) % 100) - 50
        this.wasm!.alloc(i2 + 1, x, 2, z, 0.5, 1)
        this.js.alloc(i2 + 1, x, 2, z, 0.5, 1)
      }
    }
    seed(1)
    const t0 = performance.now()
    for (let f = 0; f < frames; f++) this.wasm.step(1 / 60)
    const wasmMs = performance.now() - t0
    seed(2)
    const t1 = performance.now()
    for (let f = 0; f < frames; f++) this.js.step(1 / 60)
    const jsMs = performance.now() - t1
    this.wasm.clear()
    this.js.clear()
    return wasmMs < jsMs ? 'wasm' : 'js'
  }

  private refreshView(): void {
    if (!this.wasm) return
    const ptr = this.wasm.dataPtr() >>> 0
    const max = this.wasm.maxBodies()
    this.view = new Float32Array(this.wasm.memory.buffer, ptr, max * this.stride)
  }

  clear(): void {
    if (this.backend === 'wasm' && this.wasm) this.wasm.clear()
    else this.js.clear()
  }

  get count(): number {
    if (this.backend === 'wasm' && this.wasm) return this.wasm.bodyCount()
    return this.js.count
  }

  alloc(entityId: number, x: number, y: number, z: number, radius: number, mass: number): number {
    if (this.backend === 'wasm' && this.wasm) {
      return this.wasm.alloc(entityId, x, y, z, radius, mass)
    }
    return this.js.alloc(entityId, x, y, z, radius, mass)
  }

  indexOf(entityId: number): number | undefined {
    if (this.backend === 'wasm' && this.wasm && this.view) {
      this.ensureView()
      const n = this.wasm.bodyCount()
      const s = this.stride
      const v = this.view!
      for (let i = 0; i < n; i++) {
        const o = i * s
        if (v[o + 9] && (v[o + 8]! | 0) === entityId) return i
      }
      return undefined
    }
    return this.js.indexOf(entityId)
  }

  impulse(entityId: number, ix: number, iy: number, iz: number): boolean {
    if (this.backend === 'wasm' && this.wasm) return this.wasm.impulse(entityId, ix, iy, iz) === 1
    return this.js.impulse(entityId, ix, iy, iz)
  }

  step(dt: number): number {
    if (this.backend === 'wasm' && this.wasm) {
      const n = this.wasm.step(dt)
      this.ensureView()
      return n
    }
    return this.js.step(dt)
  }

  forEachAlive(fn: (entityId: number, x: number, y: number, z: number) => void): void {
    if (this.backend === 'wasm' && this.wasm && this.view) {
      this.ensureView()
      const n = this.wasm.bodyCount()
      const s = this.stride
      const v = this.view
      for (let i = 0; i < n; i++) {
        const o = i * s
        if (!v[o + 9]) continue
        fn(v[o + 8]! | 0, v[o]!, v[o + 1]!, v[o + 2]!)
      }
      return
    }
    for (let i = 0; i < this.js.count; i++) {
      if (!this.js.alive[i]) continue
      fn(this.js.entityId[i]!, this.js.px[i]!, this.js.py[i]!, this.js.pz[i]!)
    }
  }

  private ensureView(): void {
    if (!this.wasm || !this.view) return
    // memory may grow
    if (this.view.buffer !== this.wasm.memory.buffer) this.refreshView()
  }
}
