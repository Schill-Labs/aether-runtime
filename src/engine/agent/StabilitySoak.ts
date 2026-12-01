/**
 * Browser sequential lockstep soak — same seeded fuzz twice must agree on world_hash.
 * Native twin ToolRuntime gate: `cargo bench-stability`.
 */

const KINDS = ['orb', 'crystal', 'monolith', 'tower', 'knot', 'spire', 'arch', 'drone'] as const
const MOODS = ['dusk', 'neon', 'storm', 'ember', 'crystal'] as const
const FIXED_DT = 1 / 60

class Rng {
  private s: number
  constructor(seed: number) {
    this.s = (seed | 0) || 1
  }
  next(): number {
    let x = this.s >>> 0
    x ^= x << 13
    x ^= x >>> 17
    x ^= x << 5
    this.s = x >>> 0
    return this.s / 0xffffffff
  }
  pick<T>(xs: readonly T[]): T {
    return xs[Math.floor(this.next() * xs.length) % xs.length]!
  }
}

export type SoakCall = (tool: string, args: Record<string, unknown>) => Promise<unknown> | unknown

export type SoakReport = {
  ok: boolean
  seed: number
  steps: number
  checkpoints: number
  hash_agreements: number
  hash_mismatches: number
  panics: number
  tool_errors: number
  final_hash_a: string
  final_hash_b: string
  pass_rate: number
  crash_free: boolean
  stability_index: number
  invention: string
  note: string
}

function fuzzOp(rng: Rng, ids: number[]): { tool: string; args: Record<string, unknown> } {
  const roll = Math.floor(rng.next() * 10)
  if (roll === 0) {
    return {
      tool: 'spawn',
      args: {
        kind: rng.pick(KINDS),
        x: (rng.next() - 0.5) * 20,
        y: rng.next() * 2,
        z: (rng.next() - 0.5) * 20,
        scale: 0.5 + rng.next(),
        yaw: rng.next() * 6.28,
      },
    }
  }
  if (roll === 1 && ids.length) {
    return {
      tool: 'set_transform',
      args: {
        id: ids[Math.floor(rng.next() * ids.length)]!,
        x: (rng.next() - 0.5) * 16,
        y: rng.next() * 3,
        z: (rng.next() - 0.5) * 16,
      },
    }
  }
  if (roll === 2 && ids.length) {
    return { tool: 'despawn', args: { id: ids[Math.floor(rng.next() * ids.length)]! } }
  }
  if (roll === 3) return { tool: 'sim_step', args: { seconds: FIXED_DT } }
  if (roll === 4) return { tool: 'set_mood', args: { mood: rng.pick(MOODS) } }
  if (roll === 5) {
    return {
      tool: 'set_camera',
      args: {
        x: (rng.next() - 0.5) * 10,
        y: 2 + rng.next() * 4,
        z: 8 + rng.next() * 6,
        yaw: (rng.next() - 0.5) * 2,
        pitch: -0.3,
      },
    }
  }
  if (roll === 6) return { tool: 'burst_spawn', args: { count: 4 + Math.floor(rng.next() * 12) } }
  if (roll === 7) return { tool: 'undo_checkpoint', args: { label: 'soak' } }
  if (roll === 8) return { tool: 'undo', args: {} }
  if (roll === 9 && ids.length) {
    return {
      tool: 'impulse',
      args: {
        id: ids[Math.floor(rng.next() * ids.length)]!,
        x: (rng.next() - 0.5) * 2,
        y: rng.next(),
        z: (rng.next() - 0.5) * 2,
      },
    }
  }
  return { tool: 'ping', args: {} }
}

async function runPass(
  call: SoakCall,
  seed: number,
  steps: number,
  every: number,
): Promise<{ hashes: string[]; errors: number; final: string }> {
  await call('sim_pause', { paused: true })
  await call('clear', { all: true })
  const rng = new Rng(seed)
  const ids: number[] = []
  const hashes: string[] = []
  let errors = 0
  for (let i = 0; i < steps; i++) {
    const { tool, args } = fuzzOp(rng, ids)
    try {
      const v = await call(tool, args)
      if (tool === 'spawn' && v && typeof v === 'object' && 'id' in v) {
        ids.push(Number((v as { id: number }).id))
      }
      if (tool === 'despawn' || tool === 'undo' || tool === 'burst_spawn' || tool === 'clear') {
        // cheap rebuild: observe compact entities if available — skip; ids best-effort
        if (tool === 'despawn' && args.id != null) {
          const ix = ids.indexOf(Number(args.id))
          if (ix >= 0) ids.splice(ix, 1)
        }
      }
    } catch {
      errors++
    }
    if ((i + 1) % every === 0 || i + 1 === steps) {
      const h = (await call('world_hash', {})) as { hash?: string }
      hashes.push(String(h?.hash ?? ''))
    }
  }
  const last = (await call('world_hash', {})) as { hash?: string }
  return { hashes, errors, final: String(last?.hash ?? '') }
}

/** Sequential twin: same seed twice → identical hash stream. */
export async function sequentialLockstepSoak(
  call: SoakCall,
  seed = 0xae74e4,
  steps = 256,
  checkpointEvery = 16,
): Promise<SoakReport> {
  const stepsN = Math.min(10_000, Math.max(1, steps | 0))
  const every = Math.max(1, checkpointEvery | 0)
  let panics = 0
  let a: { hashes: string[]; errors: number; final: string }
  let b: { hashes: string[]; errors: number; final: string }
  try {
    a = await runPass(call, seed, stepsN, every)
    b = await runPass(call, seed, stepsN, every)
  } catch {
    panics = 1
    return {
      ok: false,
      seed,
      steps: stepsN,
      checkpoints: 0,
      hash_agreements: 0,
      hash_mismatches: 0,
      panics,
      tool_errors: 0,
      final_hash_a: '',
      final_hash_b: '',
      pass_rate: 0,
      crash_free: false,
      stability_index: 0,
      invention: 'tool_loop_lockstep_soak',
      note: 'Sequential browser soak panicked — native twin gate: cargo bench-stability',
    }
  }
  const checkpoints = a.hashes.length
  let agreements = 0
  let mismatches = 0
  for (let i = 0; i < checkpoints; i++) {
    if (a.hashes[i] === b.hashes[i]) agreements++
    else mismatches++
  }
  const crash_free = panics === 0
  const pass_rate = checkpoints ? agreements / checkpoints : 0
  const ok = crash_free && mismatches === 0 && a.final === b.final
  return {
    ok,
    seed,
    steps: stepsN,
    checkpoints,
    hash_agreements: agreements,
    hash_mismatches: mismatches,
    panics,
    tool_errors: a.errors + b.errors,
    final_hash_a: a.final,
    final_hash_b: b.final,
    pass_rate,
    crash_free,
    stability_index: ok ? 1 : 0,
    invention: 'tool_loop_lockstep_soak',
    note: 'Sequential browser replay; native twin ToolRuntime is the CI crash-free gate',
  }
}
