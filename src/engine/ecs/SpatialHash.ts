/** Uniform grid spatial hash for O(k) neighborhood queries. */

export class SpatialHash {
  readonly cell: number
  private readonly buckets = new Map<number, number[]>()

  constructor(cell = 4) {
    this.cell = cell
  }

  clear(): void {
    this.buckets.clear()
  }

  private key(cx: number, cz: number): number {
    return ((cx & 0xffff) << 16) | (cz & 0xffff)
  }

  private cellOf(x: number, z: number): { cx: number; cz: number } {
    return { cx: Math.floor(x / this.cell), cz: Math.floor(z / this.cell) }
  }

  insert(id: number, x: number, z: number): void {
    const { cx, cz } = this.cellOf(x, z)
    const k = this.key(cx, cz)
    const list = this.buckets.get(k)
    if (list) list.push(id)
    else this.buckets.set(k, [id])
  }

  /** Ids in cells overlapping the circle (x,z,radius). Deduped. */
  query(x: number, z: number, radius: number): number[] {
    const r = Math.max(0, radius)
    const minC = this.cellOf(x - r, z - r)
    const maxC = this.cellOf(x + r, z + r)
    const seen = new Set<number>()
    const out: number[] = []
    for (let cz = minC.cz; cz <= maxC.cz; cz++) {
      for (let cx = minC.cx; cx <= maxC.cx; cx++) {
        const list = this.buckets.get(this.key(cx, cz))
        if (!list) continue
        for (const id of list) {
          if (seen.has(id)) continue
          seen.add(id)
          out.push(id)
        }
      }
    }
    return out
  }

  stats() {
    return { cells: this.buckets.size, cell: this.cell }
  }
}
