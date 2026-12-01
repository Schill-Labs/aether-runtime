import type { World } from '../ecs/World'

/** FNV-1a byte fold — shared by string + compact numeric feeds. */
function fnvByte(h: number, b: number): number {
  return Math.imul(h ^ (b & 0xff), 16777619) >>> 0
}

function feedStr(h: number, s: string): number {
  for (let i = 0; i < s.length; i++) h = fnvByte(h, s.charCodeAt(i))
  return h
}

function feedU32(h: number, v: number): number {
  const x = v >>> 0
  h = fnvByte(h, x)
  h = fnvByte(h, x >>> 8)
  h = fnvByte(h, x >>> 16)
  h = fnvByte(h, x >>> 24)
  return h
}

function feedI32(h: number, v: number): number {
  return feedU32(h, v | 0)
}

/** Quantize to 0.01 world units (parity with Rust `quant_centi`). */
export function quantCenti(v: number): number {
  return Math.round(v * 100)
}

/** Reusable SoA scratch for agent verify hashing. */
export type HashScratch = {
  order: number[]
  px: Float32Array
  py: Float32Array
  pz: Float32Array
  yaw: Float32Array
  scale: Float32Array
  cap: number
}

export function createHashScratch(cap = 64): HashScratch {
  return {
    order: [],
    px: new Float32Array(cap),
    py: new Float32Array(cap),
    pz: new Float32Array(cap),
    yaw: new Float32Array(cap),
    scale: new Float32Array(cap),
    cap,
  }
}

function ensureCap(scratch: HashScratch, n: number): void {
  if (n <= scratch.cap) return
  let cap = scratch.cap || 64
  while (cap < n) cap *= 2
  scratch.px = new Float32Array(cap)
  scratch.py = new Float32Array(cap)
  scratch.pz = new Float32Array(cap)
  scratch.yaw = new Float32Array(cap)
  scratch.scale = new Float32Array(cap)
  scratch.cap = cap
}

/**
 * Compact FNV-1a world fingerprint for agent verify (no pixels, no clock).
 * SoA-packs transforms, hashes centi i32 LE — parity with Rust `hash.rs`.
 * Optional `materialOf` fingerprints editor material writes.
 */
export function hashWorld(
  world: World,
  extras: {
    scene: string
    mood: string
    instances: number
    /** Optional material fingerprint (editor closed-loop). */
    materialOf?: (id: number) => string | undefined
    /** Optional PoseSeal / clip-graph motion digest. */
    motion?: string
  },
  scratch?: HashScratch,
): { hash: string; entity_count: number } {
  const ents = world.values()
  ents.sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id)
  const n = ents.length
  const buf = scratch ?? createHashScratch(Math.max(64, n))
  ensureCap(buf, n)
  for (let i = 0; i < n; i++) {
    const e = ents[i]!
    buf.px[i] = e.object.position.x
    buf.py[i] = e.object.position.y
    buf.pz[i] = e.object.position.z
    buf.yaw[i] = e.object.rotation.y
    buf.scale[i] = e.object.scale.x
  }

  let h = 2166136261 >>> 0
  h = feedStr(h, extras.scene)
  h = feedStr(h, extras.mood)
  h = feedU32(h, extras.instances | 0)
  h = feedU32(h, n)
  for (let i = 0; i < n; i++) {
    const e = ents[i]!
    h = feedStr(h, e.name)
    const tags = [...e.tags].sort()
    for (let t = 0; t < tags.length; t++) {
      if (t) h = fnvByte(h, 0x2c) // ','
      h = feedStr(h, tags[t]!)
    }
    h = feedI32(h, quantCenti(buf.px[i]!))
    h = feedI32(h, quantCenti(buf.py[i]!))
    h = feedI32(h, quantCenti(buf.pz[i]!))
    h = feedI32(h, quantCenti(buf.yaw[i]!))
    h = feedI32(h, quantCenti(buf.scale[i]!))
    h = feedStr(h, extras.materialOf?.(e.id) ?? '-')
  }
  if (extras.motion) h = feedStr(h, extras.motion)
  return { hash: h.toString(16).padStart(8, '0'), entity_count: n }
}

/** FNV digest of a PoseSeal joint token string. */
export function fnvDigest(s: string): string {
  let h = 2166136261 >>> 0
  h = feedStr(h, s)
  return h.toString(16).padStart(8, '0')
}
