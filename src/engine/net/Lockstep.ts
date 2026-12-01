/** Deterministic lockstep tick ledger — foundation for competitive multiplayer. */

export type LockstepInput = {
  tick: number
  peer: string
  actions: Record<string, unknown>
}

export class Lockstep {
  readonly peerId: string
  tick = 0
  private readonly inputs = new Map<number, LockstepInput[]>()
  private readonly checksums = new Map<number, number>()

  constructor(peerId = `peer-${Math.random().toString(36).slice(2, 8)}`) {
    this.peerId = peerId
  }

  submit(actions: Record<string, unknown>, tick = this.tick): LockstepInput {
    const input: LockstepInput = { tick, peer: this.peerId, actions }
    const list = this.inputs.get(tick) ?? []
    list.push(input)
    this.inputs.set(tick, list)
    return input
  }

  /** FNV-1a over a world fingerprint string (CAL lockstep gate). */
  commitChecksum(tick: number, fingerprint: string): number {
    let h = 2166136261
    for (let i = 0; i < fingerprint.length; i++) {
      h ^= fingerprint.charCodeAt(i)
      h = Math.imul(h, 16777619)
    }
    h = h >>> 0
    this.checksums.set(tick, h)
    return h
  }

  verify(tick: number, expected: number): boolean {
    return this.checksums.get(tick) === expected
  }

  advance(): number {
    this.tick++
    // prune old
    for (const t of this.inputs.keys()) {
      if (t < this.tick - 120) this.inputs.delete(t)
    }
    for (const t of this.checksums.keys()) {
      if (t < this.tick - 120) this.checksums.delete(t)
    }
    return this.tick
  }

  snapshot() {
    return {
      peerId: this.peerId,
      tick: this.tick,
      buffered_ticks: this.inputs.size,
      last_checksum: this.checksums.get(this.tick - 1) ?? null,
    }
  }
}
