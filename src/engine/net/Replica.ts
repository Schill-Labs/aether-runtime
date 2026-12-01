/** Lightweight local replication bus — foundation for multiplayer, not full netcode. */

export type ReplicaEvent =
  | { type: 'snapshot'; t: number; entities: Array<{ id: number; x: number; y: number; z: number; name: string }> }
  | {
      type: 'delta'
      seq: number
      t: number
      baselined: boolean
      upserts: Array<{ id: number; x: number; y: number; z: number; name: string }>
      removes: number[]
    }
  | { type: 'spawn'; id: number; name: string; x: number; y: number; z: number }
  | { type: 'despawn'; id: number }
  | { type: 'custom'; name: string; payload: unknown }

export class ReplicaBus {
  readonly channel: BroadcastChannel
  private readonly handlers = new Set<(ev: ReplicaEvent) => void>()

  constructor(name = 'aether-replica') {
    this.channel = new BroadcastChannel(name)
    this.channel.onmessage = (m) => {
      const data = m.data as ReplicaEvent
      for (const h of this.handlers) h(data)
    }
  }

  publish(ev: ReplicaEvent): void {
    this.channel.postMessage(ev)
    for (const h of this.handlers) h(ev)
  }

  subscribe(fn: (ev: ReplicaEvent) => void): () => void {
    this.handlers.add(fn)
    return () => this.handlers.delete(fn)
  }

  dispose(): void {
    this.channel.close()
    this.handlers.clear()
  }
}
