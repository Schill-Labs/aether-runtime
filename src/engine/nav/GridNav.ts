export type NavPoint = { x: number; z: number }

/** Uniform grid A* on XZ — enough for agent pathing demos, not Recast. */
export class GridNav {
  readonly size: number
  readonly cell: number
  private blocked: Uint8Array

  constructor(size = 64, cell = 1) {
    this.size = size
    this.cell = cell
    this.blocked = new Uint8Array(size * size)
  }

  clear(): void {
    this.blocked.fill(0)
  }

  isBlockedCell(cx: number, cz: number): boolean {
    if (cx < 0 || cz < 0 || cx >= this.size || cz >= this.size) return true
    return this.blocked[cz * this.size + cx] === 1
  }

  isBlockedIndex(i: number): boolean {
    return this.blocked[i] === 1
  }

  worldToCell(x: number, z: number): { cx: number; cz: number } {
    const half = (this.size * this.cell) / 2
    return {
      cx: Math.max(0, Math.min(this.size - 1, Math.floor((x + half) / this.cell))),
      cz: Math.max(0, Math.min(this.size - 1, Math.floor((z + half) / this.cell))),
    }
  }

  cellToWorld(cx: number, cz: number): NavPoint {
    const half = (this.size * this.cell) / 2
    return {
      x: -half + (cx + 0.5) * this.cell,
      z: -half + (cz + 0.5) * this.cell,
    }
  }

  blockWorld(x: number, z: number, radius = 1): void {
    const r = Math.ceil(radius / this.cell)
    const { cx, cz } = this.worldToCell(x, z)
    for (let dz = -r; dz <= r; dz++) {
      for (let dx = -r; dx <= r; dx++) {
        const x2 = cx + dx
        const z2 = cz + dz
        if (x2 < 0 || z2 < 0 || x2 >= this.size || z2 >= this.size) continue
        this.blocked[z2 * this.size + x2] = 1
      }
    }
  }

  path(from: NavPoint, to: NavPoint, maxSteps = 4000): NavPoint[] | null {
    const a = this.worldToCell(from.x, from.z)
    const b = this.worldToCell(to.x, to.z)
    const start = a.cz * this.size + a.cx
    const goal = b.cz * this.size + b.cx
    if (this.blocked[goal]) return null

    const open: number[] = [start]
    const came = new Int32Array(this.size * this.size).fill(-1)
    const gScore = new Float32Array(this.size * this.size).fill(Infinity)
    gScore[start] = 0
    const fScore = new Float32Array(this.size * this.size).fill(Infinity)
    fScore[start] = heuristic(a.cx, a.cz, b.cx, b.cz)

    let steps = 0
    while (open.length && steps++ < maxSteps) {
      let bi = 0
      for (let i = 1; i < open.length; i++) {
        if (fScore[open[i]!]! < fScore[open[bi]!]!) bi = i
      }
      const current = open.splice(bi, 1)[0]!
      if (current === goal) {
        const raw = reconstruct(came, current, this)
        return this.smooth(raw)
      }

      const cx = current % this.size
      const cz = (current / this.size) | 0
      for (const [dx, dz] of neighbors) {
        const nx = cx + dx
        const nz = cz + dz
        if (nx < 0 || nz < 0 || nx >= this.size || nz >= this.size) continue
        const ni = nz * this.size + nx
        if (this.blocked[ni]) continue
        const tent = gScore[current]! + Math.hypot(dx, dz)
        if (tent >= gScore[ni]!) continue
        came[ni] = current
        gScore[ni] = tent
        fScore[ni] = tent + heuristic(nx, nz, b.cx, b.cz)
        if (!open.includes(ni)) open.push(ni)
      }
    }
    return null
  }

  /** String-pull / funnel-style shortcut: keep only necessary waypoints. */
  smooth(path: NavPoint[]): NavPoint[] {
    if (path.length <= 2) return path
    const out: NavPoint[] = [path[0]!]
    let i = 0
    while (i < path.length - 1) {
      let furthest = i + 1
      for (let j = i + 2; j < path.length; j++) {
        if (this.lineClear(path[i]!, path[j]!)) furthest = j
        else break
      }
      out.push(path[furthest]!)
      i = furthest
    }
    return out
  }

  lineClear(a: NavPoint, b: NavPoint): boolean {
    const steps = Math.max(2, Math.ceil(Math.hypot(b.x - a.x, b.z - a.z) / (this.cell * 0.5)))
    for (let s = 0; s <= steps; s++) {
      const t = s / steps
      const x = a.x + (b.x - a.x) * t
      const z = a.z + (b.z - a.z) * t
      const { cx, cz } = this.worldToCell(x, z)
      if (this.blocked[cz * this.size + cx]) return false
    }
    return true
  }
}

const neighbors: Array<[number, number]> = [
  [1, 0],
  [-1, 0],
  [0, 1],
  [0, -1],
  [1, 1],
  [1, -1],
  [-1, 1],
  [-1, -1],
]

function heuristic(ax: number, ay: number, bx: number, by: number): number {
  return Math.hypot(ax - bx, ay - by)
}

function reconstruct(came: Int32Array, current: number, nav: GridNav): NavPoint[] {
  const cells = [current]
  while (came[current]! >= 0) {
    current = came[current]!
    cells.push(current)
  }
  cells.reverse()
  return cells.map((i) => nav.cellToWorld(i % nav.size, (i / nav.size) | 0))
}
