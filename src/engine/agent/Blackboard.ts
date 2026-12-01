/** Cross-tool agent memory — Unreal/Bevy don't ship this for LLM loops. */

export class Blackboard {
  private readonly data = new Map<string, unknown>()
  private readonly log: Array<{ k: string; op: string; t: number }> = []

  set(key: string, value: unknown): void {
    this.data.set(key, value)
    this.log.push({ k: key, op: 'set', t: performance.now() })
    if (this.log.length > 100) this.log.shift()
  }

  get(key: string): unknown {
    return this.data.get(key)
  }

  delete(key: string): boolean {
    const ok = this.data.delete(key)
    if (ok) this.log.push({ k: key, op: 'del', t: performance.now() })
    return ok
  }

  keys(): string[] {
    return [...this.data.keys()]
  }

  snapshot(): Record<string, unknown> {
    return Object.fromEntries(this.data)
  }

  clear(): void {
    this.data.clear()
  }
}
