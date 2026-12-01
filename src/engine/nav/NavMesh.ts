import type { NavPoint } from './GridNav'

export type NavPoly = {
  id: number
  /** Convex polygon verts in XZ */
  verts: NavPoint[]
  neighbors: number[]
}

/** Simple polygonal navmesh with portal funnel — step toward Recast-class pathing. */
export class NavMesh {
  private polys: NavPoly[] = []
  private nextId = 1

  clear(): void {
    this.polys = []
    this.nextId = 1
  }

  addConvex(verts: NavPoint[], neighbors: number[] = []): number {
    const id = this.nextId++
    this.polys.push({ id, verts: verts.map((v) => ({ ...v })), neighbors: [...neighbors] })
    return id
  }

  /** Link two polys both ways if not already linked. */
  link(a: number, b: number): void {
    const pa = this.polys.find((p) => p.id === a)
    const pb = this.polys.find((p) => p.id === b)
    if (!pa || !pb) return
    if (!pa.neighbors.includes(b)) pa.neighbors.push(b)
    if (!pb.neighbors.includes(a)) pb.neighbors.push(a)
  }

  list(): Array<{ id: number; verts: number; neighbors: number[] }> {
    return this.polys.map((p) => ({
      id: p.id,
      verts: p.verts.length,
      neighbors: [...p.neighbors],
    }))
  }

  polyAt(x: number, z: number): NavPoly | null {
    for (const p of this.polys) {
      if (pointInConvex(x, z, p.verts)) return p
    }
    return null
  }

  /** A* over polys, then funnel-smooth through shared portals. */
  path(from: NavPoint, to: NavPoint): NavPoint[] | null {
    const start = this.polyAt(from.x, from.z)
    const goal = this.polyAt(to.x, to.z)
    if (!start || !goal) return null
    if (start.id === goal.id) return [from, to]

    const came = new Map<number, number>()
    const g = new Map<number, number>()
    g.set(start.id, 0)
    const open = [start.id]
    const goalC = centroid(goal.verts)

    while (open.length) {
      let bi = 0
      for (let i = 1; i < open.length; i++) {
        const fa = (g.get(open[i]!) ?? Infinity) + heuristic(open[i]!, goalC, this.polys)
        const fb = (g.get(open[bi]!) ?? Infinity) + heuristic(open[bi]!, goalC, this.polys)
        if (fa < fb) bi = i
      }
      const cur = open.splice(bi, 1)[0]!
      if (cur === goal.id) {
        const chain = [cur]
        let c = cur
        while (came.has(c)) {
          c = came.get(c)!
          chain.push(c)
        }
        chain.reverse()
        return this.funnel(from, to, chain)
      }
      const poly = this.polys.find((p) => p.id === cur)!
      for (const nid of poly.neighbors) {
        const tent = (g.get(cur) ?? Infinity) + 1
        if (tent >= (g.get(nid) ?? Infinity)) continue
        came.set(nid, cur)
        g.set(nid, tent)
        if (!open.includes(nid)) open.push(nid)
      }
    }
    return null
  }

  /** Build a ring of quads around origin — demo navmesh for atrium-scale scenes. */
  buildDemoArena(radius = 14, cells = 4): number {
    this.clear()
    const step = (radius * 2) / cells
    const ids: number[][] = []
    for (let z = 0; z < cells; z++) {
      ids[z] = []
      for (let x = 0; x < cells; x++) {
        const x0 = -radius + x * step
        const z0 = -radius + z * step
        const id = this.addConvex([
          { x: x0, z: z0 },
          { x: x0 + step, z: z0 },
          { x: x0 + step, z: z0 + step },
          { x: x0, z: z0 + step },
        ])
        ids[z]![x] = id
      }
    }
    for (let z = 0; z < cells; z++) {
      for (let x = 0; x < cells; x++) {
        const id = ids[z]![x]!
        if (x + 1 < cells) this.link(id, ids[z]![x + 1]!)
        if (z + 1 < cells) this.link(id, ids[z + 1]![x]!)
      }
    }
    return this.polys.length
  }

  private funnel(from: NavPoint, to: NavPoint, polyIds: number[]): NavPoint[] {
    const portals: Array<[NavPoint, NavPoint]> = []
    for (let i = 0; i < polyIds.length - 1; i++) {
      const a = this.polys.find((p) => p.id === polyIds[i]!)!
      const b = this.polys.find((p) => p.id === polyIds[i + 1]!)!
      const portal = sharedEdge(a.verts, b.verts)
      if (portal) portals.push(portal)
    }
    const path: NavPoint[] = [{ ...from }]
    let apex = from
    let left = from
    let right = from
    let leftIdx = 0
    let rightIdx = 0
    let i = 0
    while (i < portals.length) {
      const [pLeft, pRight] = portals[i]!
      if (triArea(apex, right, pRight) <= 0) {
        if (pointsEq(apex, right) || triArea(apex, left, pRight) > 0) {
          right = pRight
          rightIdx = i
        } else {
          path.push({ ...left })
          apex = left
          i = leftIdx
          left = apex
          right = apex
          leftIdx = i
          rightIdx = i
          i++
          continue
        }
      }
      if (triArea(apex, left, pLeft) >= 0) {
        if (pointsEq(apex, left) || triArea(apex, right, pLeft) < 0) {
          left = pLeft
          leftIdx = i
        } else {
          path.push({ ...right })
          apex = right
          i = rightIdx
          left = apex
          right = apex
          leftIdx = i
          rightIdx = i
          i++
          continue
        }
      }
      i++
    }
    path.push({ ...to })
    return path
  }
}

function centroid(verts: NavPoint[]): NavPoint {
  let x = 0
  let z = 0
  for (const v of verts) {
    x += v.x
    z += v.z
  }
  return { x: x / verts.length, z: z / verts.length }
}

function heuristic(id: number, goal: NavPoint, polys: NavPoly[]): number {
  const p = polys.find((q) => q.id === id)
  if (!p) return 0
  const c = centroid(p.verts)
  return Math.hypot(c.x - goal.x, c.z - goal.z)
}

function pointInConvex(x: number, z: number, verts: NavPoint[]): boolean {
  if (verts.length < 3) return false
  let sign = 0
  for (let i = 0; i < verts.length; i++) {
    const a = verts[i]!
    const b = verts[(i + 1) % verts.length]!
    const cross = (b.x - a.x) * (z - a.z) - (b.z - a.z) * (x - a.x)
    if (cross === 0) continue
    const s = cross > 0 ? 1 : -1
    if (sign === 0) sign = s
    else if (s !== sign) return false
  }
  return true
}

function sharedEdge(a: NavPoint[], b: NavPoint[]): [NavPoint, NavPoint] | null {
  const hits: NavPoint[] = []
  for (const va of a) {
    for (const vb of b) {
      if (Math.hypot(va.x - vb.x, va.z - vb.z) < 1e-4) hits.push(va)
    }
  }
  // Also match near-shared edge midpoints by closest pair of edges
  if (hits.length >= 2) return [hits[0]!, hits[1]!]
  let best: [NavPoint, NavPoint] | null = null
  let bestD = Infinity
  for (let i = 0; i < a.length; i++) {
    const a0 = a[i]!
    const a1 = a[(i + 1) % a.length]!
    const am = { x: (a0.x + a1.x) / 2, z: (a0.z + a1.z) / 2 }
    for (let j = 0; j < b.length; j++) {
      const b0 = b[j]!
      const b1 = b[(j + 1) % b.length]!
      const bm = { x: (b0.x + b1.x) / 2, z: (b0.z + b1.z) / 2 }
      const d = Math.hypot(am.x - bm.x, am.z - bm.z)
      if (d < bestD && d < 0.15) {
        bestD = d
        best = [a0, a1]
      }
    }
  }
  return best
}

function triArea(a: NavPoint, b: NavPoint, c: NavPoint): number {
  return (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)
}

function pointsEq(a: NavPoint, b: NavPoint): boolean {
  return Math.hypot(a.x - b.x, a.z - b.z) < 1e-6
}
