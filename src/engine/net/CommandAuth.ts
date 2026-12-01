/** Command-Authoritative Lockstep (CAL) helpers — agent-first production netcode. */

export type CalCommand = {
  seq?: number
  tool: string
  args?: Record<string, unknown>
  ok?: boolean
}

export function wireBytes(value: unknown): number {
  return JSON.stringify(value).length
}

export function packCommandBatch(entries: CalCommand[]) {
  const rows = entries.map((e) => ({
    seq: e.seq ?? null,
    tool: e.tool,
    args: e.args ?? {},
    ok: e.ok ?? false,
  }))
  return { kind: 'cal_commands' as const, n: rows.length, rows }
}

export function compactFingerprint(
  scene: string,
  count: number,
  poses: Array<{ id: number; x: number; z: number }>,
): string {
  let s = `${scene}|${count}`
  const n = Math.min(64, poses.length)
  for (let i = 0; i < n; i++) {
    const p = poses[i]!
    const xi = Math.round(p.x * 100)
    const zi = Math.round(p.z * 100)
    s += `|${p.id}:${xi},${zi}`
  }
  return s
}
