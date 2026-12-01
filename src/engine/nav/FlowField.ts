import type { GridNav, NavPoint } from './GridNav'

/** Dijkstra integration field from a goal — cheap multi-agent steering. */
export class FlowField {
  readonly size: number
  private cost: Float32Array
  private dirX: Float32Array
  private dirZ: Float32Array
  private readonly nav: GridNav
  goal: NavPoint | null = null

  constructor(nav: GridNav) {
    this.nav = nav
    this.size = nav.size
    const n = this.size * this.size
    this.cost = new Float32Array(n)
    this.dirX = new Float32Array(n)
    this.dirZ = new Float32Array(n)
  }

  build(goal: NavPoint): boolean {
    this.goal = goal
    const { cx, cz } = this.nav.worldToCell(goal.x, goal.z)
    const goalIdx = cz * this.size + cx
    this.cost.fill(Infinity)
    this.dirX.fill(0)
    this.dirZ.fill(0)
    if (this.nav.isBlockedIndex(goalIdx)) return false

    this.cost[goalIdx] = 0
    const open: number[] = [goalIdx]
    const neigh: Array<[number, number]> = [
      [1, 0],
      [-1, 0],
      [0, 1],
      [0, -1],
      [1, 1],
      [1, -1],
      [-1, 1],
      [-1, -1],
    ]

    while (open.length) {
      let bi = 0
      for (let i = 1; i < open.length; i++) {
        if (this.cost[open[i]!]! < this.cost[open[bi]!]!) bi = i
      }
      const cur = open.splice(bi, 1)[0]!
      const x = cur % this.size
      const z = (cur / this.size) | 0
      for (const [dx, dz] of neigh) {
        const nx = x + dx
        const nz = z + dz
        if (nx < 0 || nz < 0 || nx >= this.size || nz >= this.size) continue
        const ni = nz * this.size + nx
        if (this.nav.isBlockedIndex(ni)) continue
        const step = Math.hypot(dx, dz)
        const tent = this.cost[cur]! + step
        if (tent >= this.cost[ni]!) continue
        this.cost[ni] = tent
        open.push(ni)
      }
    }

    for (let z = 0; z < this.size; z++) {
      for (let x = 0; x < this.size; x++) {
        const i = z * this.size + x
        if (!Number.isFinite(this.cost[i]!)) continue
        let best = this.cost[i]!
        let bdx = 0
        let bdz = 0
        for (const [dx, dz] of neigh) {
          const nx = x + dx
          const nz = z + dz
          if (nx < 0 || nz < 0 || nx >= this.size || nz >= this.size) continue
          const ni = nz * this.size + nx
          const c = this.cost[ni]!
          if (c < best) {
            best = c
            bdx = dx
            bdz = dz
          }
        }
        const len = Math.hypot(bdx, bdz) || 1
        this.dirX[i] = bdx / len
        this.dirZ[i] = bdz / len
      }
    }
    return true
  }

  sample(x: number, z: number): { dx: number; dz: number; cost: number } | null {
    const { cx, cz } = this.nav.worldToCell(x, z)
    const i = cz * this.size + cx
    const c = this.cost[i]!
    if (!Number.isFinite(c)) return null
    return { dx: this.dirX[i]!, dz: this.dirZ[i]!, cost: c }
  }

  /** Steer entity ids toward the field goal for one tick. */
  steer(
    ids: Iterable<{ id: number; x: number; z: number }>,
    speed: number,
    dt: number,
  ): Array<{ id: number; x: number; z: number }> {
    const out: Array<{ id: number; x: number; z: number }> = []
    for (const e of ids) {
      const s = this.sample(e.x, e.z)
      if (!s) continue
      out.push({
        id: e.id,
        x: e.x + s.dx * speed * dt,
        z: e.z + s.dz * speed * dt,
      })
    }
    return out
  }
}
