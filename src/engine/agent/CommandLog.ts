/** Append-only agent command log for replay / lockstep audits. */

export type LoggedCommand = {
  seq: number
  t: number
  tool: string
  args: Record<string, unknown>
  ok: boolean
  ms?: number
  error?: string
}

export class CommandLog {
  private seq = 0
  private readonly entries: LoggedCommand[] = []
  private readonly max: number

  constructor(max = 512) {
    this.max = max
  }

  push(entry: Omit<LoggedCommand, 'seq'>): LoggedCommand {
    const row: LoggedCommand = { ...entry, seq: ++this.seq }
    this.entries.push(row)
    if (this.entries.length > this.max) this.entries.shift()
    return row
  }

  clear(): void {
    this.entries.length = 0
    this.seq = 0
  }

  list(limit = 64): LoggedCommand[] {
    const n = Math.max(1, Math.min(this.max, limit))
    return this.entries.slice(-n)
  }

  /** Compact fingerprint for lockstep / regression checks. */
  fingerprint(): string {
    const last = this.entries.slice(-16)
    return last.map((e) => `${e.seq}:${e.tool}:${e.ok ? 1 : 0}`).join('|')
  }

  snapshot() {
    return { size: this.entries.length, seq: this.seq, fingerprint: this.fingerprint() }
  }
}
