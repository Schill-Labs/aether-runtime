import { readFileSync } from 'node:fs'
import { performance } from 'node:perf_hooks'

const buf = readFileSync(new URL('../public/wasm/physics.wasm', import.meta.url))
const { instance } = await WebAssembly.instantiate(buf, {
  env: { abort: () => { throw new Error('abort') } },
})
const w = instance.exports

w.clear()
const N = 2000
for (let i = 0; i < N; i++) {
  w.alloc(i + 1, (Math.random() - 0.5) * 40, 1 + Math.random() * 5, (Math.random() - 0.5) * 40, 0.5, 1)
}

const frames = 600
const t0 = performance.now()
for (let f = 0; f < frames; f++) w.step(1 / 60)
const ms = performance.now() - t0
const per = ms / frames

// one bulk sync after (engine-like)
const stride = w.stride()
const view = new Float32Array(w.memory.buffer, w.dataPtr() >>> 0, w.maxBodies() * stride)
let alive = 0
for (let i = 0; i < w.bodyCount(); i++) if (view[i * stride + 9]) alive++

console.log(
  JSON.stringify(
    {
      backend: 'wasm-staticarray',
      bodies: N,
      frames,
      total_ms: Math.round(ms * 100) / 100,
      ms_per_frame: Math.round(per * 1000) / 1000,
      target_ms_per_frame: 1.5,
      pass: per <= 1.5,
      alive_after: alive,
      beats_js_soa_1_05: per < 1.05,
    },
    null,
    2,
  ),
)
