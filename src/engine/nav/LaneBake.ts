/**
 * LaneBake — agent-first Recast-class nav (MIT OR Apache-2.0).
 *
 * Invented differentiators vs Recast/Detour:
 * 1. Dirty-AABB incremental rebake (agent mutates → partial raster, not full scene)
 * 2. Follow contracts feed arrived/stuck digests for agent verify loops
 * 3. Same bake feeds funnel paths + flow fields (no Detour Crowd plugin hunt)
 *
 * Pipeline: voxel heightfield → watershed → span merge → contour → portal funnel.
 * No GPL Recast code.
 */
import type { NavMesh } from './NavMesh'
import { bakeHeightfield, type BakeObstacle } from './HeightfieldBake'
import type { TriXZ } from './TriangleRaster'
import { rasterizeTriangles } from './TriangleRaster'
import { mergeRegionSpans, spanToVerts, watershedRegions } from './Watershed'
import { simplifyContour } from './ContourSimplify'
import type { NavPoint } from './GridNav'

export type DirtyAabb = { x0: number; z0: number; x1: number; z1: number }

export type LaneBakeResult = {
  polys: number
  blocked: number
  cells: number
  regions: number
  spans: number
  tris: number
  mode: 'full' | 'dirty'
  dirty_cells: number
  build_ms: number
  /** Walk mask snapshot for subsequent dirty rebakes. */
  walk: Uint8Array
  raster: { steep: number; flat: number; blocked: number }
  contour: { rawVerts: number; simplifiedVerts: number }
  invention: 'lanebake_v1'
}

export type LaneBakeOpts = {
  originX?: number
  originZ?: number
  width?: number
  depth?: number
  cell?: number
  obstacles?: BakeObstacle[]
  triangles?: TriXZ[]
  agentRadius?: number
  /** When set with a prior walk mask, only re-rasterize this world AABB. */
  dirty?: DirtyAabb
  /** Previous walk mask for dirty rebake (length = nx*nz). */
  priorWalk?: Uint8Array
}

/** Full or dirty-span LaneBake into navmesh. */
export function laneBake(navmesh: NavMesh, opts: LaneBakeOpts = {}): LaneBakeResult {
  const t0 =
    typeof performance !== 'undefined' && performance.now
      ? performance.now()
      : Date.now()
  const originX = opts.originX ?? -16
  const originZ = opts.originZ ?? -16
  const width = opts.width ?? 32
  const depth = opts.depth ?? 32
  const cell = opts.cell ?? 1
  const agentR = opts.agentRadius ?? 0.55
  const nx = Math.max(1, Math.floor(width / cell))
  const nz = Math.max(1, Math.floor(depth / cell))
  const dirty = opts.dirty
  const canDirty =
    Boolean(dirty) &&
    opts.priorWalk &&
    opts.priorWalk.length === nx * nz

  if (!canDirty) {
    const bake = bakeHeightfield(navmesh, opts)
    const walk = walkMaskFromBakeOpts(opts, nx, nz, originX, originZ, cell, agentR)
    const t1 =
      typeof performance !== 'undefined' && performance.now
        ? performance.now()
        : Date.now()
    return {
      ...bake,
      mode: 'full',
      dirty_cells: nx * nz,
      build_ms: t1 - t0,
      walk,
      invention: 'lanebake_v1',
    }
  }

  // Dirty path: clone prior walk, clear + re-rasterize only the dirty AABB.
  const walk = new Uint8Array(opts.priorWalk!)
  const d = dirty!
  const ix0 = Math.max(0, Math.floor((d.x0 - originX) / cell))
  const ix1 = Math.min(nx - 1, Math.floor((d.x1 - originX) / cell))
  const iz0 = Math.max(0, Math.floor((d.z0 - originZ) / cell))
  const iz1 = Math.min(nz - 1, Math.floor((d.z1 - originZ) / cell))
  let dirtyCells = 0
  for (let z = iz0; z <= iz1; z++) {
    for (let x = ix0; x <= ix1; x++) {
      walk[z * nx + x] = 1
      dirtyCells++
    }
  }

  let blocked = 0
  let raster = { steep: 0, flat: 0, blocked: 0 }
  const tris = (opts.triangles ?? []).filter((t) =>
    triTouchesAabb(t, d.x0, d.z0, d.x1, d.z1),
  )
  if (tris.length) {
    const agentCells = Math.max(0, Math.ceil(agentR / cell))
    // Raster into a scratch covering full field but only marked dirty cells start walkable-reset
    raster = rasterizeTriangles(walk, nx, nz, originX, originZ, cell, tris, {
      walkableSlopeCos: 0.55,
      agentCells,
    })
    blocked += raster.blocked
  }
  for (const o of opts.obstacles ?? []) {
    if (!circleTouchesAabb(o.x, o.z, o.radius + agentR, d)) continue
    const r = o.radius + agentR
    const minX = Math.floor((o.x - r - originX) / cell)
    const maxX = Math.floor((o.x + r - originX) / cell)
    const minZ = Math.floor((o.z - r - originZ) / cell)
    const maxZ = Math.floor((o.z + r - originZ) / cell)
    for (let z = minZ; z <= maxZ; z++) {
      for (let x = minX; x <= maxX; x++) {
        if (x < 0 || z < 0 || x >= nx || z >= nz) continue
        const cx = originX + (x + 0.5) * cell
        const cz = originZ + (z + 0.5) * cell
        if ((cx - o.x) ** 2 + (cz - o.z) ** 2 <= r * r) {
          const i = z * nx + x
          if (walk[i]) {
            walk[i] = 0
            blocked++
          }
        }
      }
    }
  }

  const { regions, regionCount } = watershedRegions(walk, nx, nz)
  const spans = mergeRegionSpans(regions, nx, nz)
  navmesh.clear()
  const spanIds: number[] = []
  let simplifiedVerts = 0
  let rawVerts = 0
  for (const span of spans) {
    const raw = spanToVerts(span, originX, originZ, cell)
    rawVerts += raw.length
    const verts = simplifyContour(raw, cell * 0.15)
    simplifiedVerts += verts.length
    spanIds.push(navmesh.addConvex(verts))
  }
  for (let i = 0; i < spans.length; i++) {
    for (let j = i + 1; j < spans.length; j++) {
      if (spansShareEdge(spans[i]!, spans[j]!)) {
        navmesh.link(spanIds[i]!, spanIds[j]!)
      }
    }
  }

  const t1 =
    typeof performance !== 'undefined' && performance.now
      ? performance.now()
      : Date.now()
  return {
    polys: navmesh.list().length,
    blocked,
    cells: nx * nz,
    regions: regionCount,
    spans: spans.length,
    tris: tris.length,
    mode: 'dirty',
    dirty_cells: dirtyCells,
    build_ms: t1 - t0,
    walk,
    raster,
    contour: { rawVerts, simplifiedVerts },
    invention: 'lanebake_v1',
  }
}

function walkMaskFromBakeOpts(
  opts: LaneBakeOpts,
  nx: number,
  nz: number,
  originX: number,
  originZ: number,
  cell: number,
  agentR: number,
): Uint8Array {
  const walk = new Uint8Array(nx * nz)
  walk.fill(1)
  if (opts.triangles?.length) {
    rasterizeTriangles(walk, nx, nz, originX, originZ, cell, opts.triangles, {
      walkableSlopeCos: 0.55,
      agentCells: Math.max(0, Math.ceil(agentR / cell)),
    })
  }
  for (const o of opts.obstacles ?? []) {
    const r = o.radius + agentR
    const minX = Math.floor((o.x - r - originX) / cell)
    const maxX = Math.floor((o.x + r - originX) / cell)
    const minZ = Math.floor((o.z - r - originZ) / cell)
    const maxZ = Math.floor((o.z + r - originZ) / cell)
    for (let z = minZ; z <= maxZ; z++) {
      for (let x = minX; x <= maxX; x++) {
        if (x < 0 || z < 0 || x >= nx || z >= nz) continue
        const cx = originX + (x + 0.5) * cell
        const cz = originZ + (z + 0.5) * cell
        if ((cx - o.x) ** 2 + (cz - o.z) ** 2 <= r * r) walk[z * nx + x] = 0
      }
    }
  }
  return walk
}

/** Path length / clear euclidean — lower is better (1 = geodesic). */
export function pathStretch(path: NavPoint[], from: NavPoint, to: NavPoint): number {
  if (!path.length) return Infinity
  let len = 0
  for (let i = 1; i < path.length; i++) {
    const a = path[i - 1]!
    const b = path[i]!
    len += Math.hypot(b.x - a.x, b.z - a.z)
  }
  const clear = Math.hypot(to.x - from.x, to.z - from.z) || 1e-6
  return len / clear
}

/**
 * Simulate Detour-class corridor follow without steering plugins.
 * Returns arrived/stuck for agent verify contracts.
 */
export function simulateFollow(
  path: NavPoint[],
  speed: number,
  dt: number,
  timeout: number,
  arriveEps = 0.15,
): { arrived: boolean; stuck: boolean; steps: number; dist_left: number } {
  if (!path.length) return { arrived: false, stuck: true, steps: 0, dist_left: Infinity }
  let x = path[0]!.x
  let z = path[0]!.z
  let index = 0
  let steps = 0
  let idle = 0
  const maxSteps = Math.ceil(timeout / dt)
  while (steps < maxSteps) {
    const target = path[index]
    if (!target) {
      return { arrived: true, stuck: false, steps, dist_left: 0 }
    }
    const dx = target.x - x
    const dz = target.z - z
    const dist = Math.hypot(dx, dz)
    if (dist < arriveEps) {
      index++
      idle = 0
      if (index >= path.length) {
        return { arrived: true, stuck: false, steps, dist_left: 0 }
      }
      continue
    }
    const step = Math.min(dist, speed * dt)
    const px = x
    const pz = z
    x += (dx / dist) * step
    z += (dz / dist) * step
    if (Math.hypot(x - px, z - pz) < 1e-6) idle++
    else idle = 0
    if (idle > 30) {
      return {
        arrived: false,
        stuck: true,
        steps,
        dist_left: Math.hypot(path[path.length - 1]!.x - x, path[path.length - 1]!.z - z),
      }
    }
    steps++
  }
  const goal = path[path.length - 1]!
  return {
    arrived: false,
    stuck: true,
    steps,
    dist_left: Math.hypot(goal.x - x, goal.z - z),
  }
}

function triTouchesAabb(
  t: TriXZ,
  x0: number,
  z0: number,
  x1: number,
  z1: number,
): boolean {
  const minX = Math.min(t.ax, t.bx, t.cx)
  const maxX = Math.max(t.ax, t.bx, t.cx)
  const minZ = Math.min(t.az, t.bz, t.cz)
  const maxZ = Math.max(t.az, t.bz, t.cz)
  return !(maxX < x0 || minX > x1 || maxZ < z0 || minZ > z1)
}

function circleTouchesAabb(
  x: number,
  z: number,
  r: number,
  d: DirtyAabb,
): boolean {
  const cx = Math.max(d.x0, Math.min(x, d.x1))
  const cz = Math.max(d.z0, Math.min(z, d.z1))
  return (cx - x) ** 2 + (cz - z) ** 2 <= r * r
}

function spansShareEdge(
  a: { x0: number; z0: number; x1: number; z1: number },
  b: { x0: number; z0: number; x1: number; z1: number },
): boolean {
  if (a.x1 + 1 === b.x0 || b.x1 + 1 === a.x0) {
    if (Math.min(a.z1, b.z1) - Math.max(a.z0, b.z0) >= 0) return true
  }
  if (a.z1 + 1 === b.z0 || b.z1 + 1 === a.z0) {
    if (Math.min(a.x1, b.x1) - Math.max(a.x0, b.x0) >= 0) return true
  }
  return false
}

/** Snapshot walk mask from a full bake (for subsequent dirty rebakes). */
export function walkMaskFromObstacles(
  opts: {
    originX?: number
    originZ?: number
    width?: number
    depth?: number
    cell?: number
    obstacles?: BakeObstacle[]
    agentRadius?: number
  },
): Uint8Array {
  const originX = opts.originX ?? -16
  const originZ = opts.originZ ?? -16
  const width = opts.width ?? 32
  const depth = opts.depth ?? 32
  const cell = opts.cell ?? 1
  const agentR = opts.agentRadius ?? 0.55
  const nx = Math.max(1, Math.floor(width / cell))
  const nz = Math.max(1, Math.floor(depth / cell))
  const walk = new Uint8Array(nx * nz)
  walk.fill(1)
  for (const o of opts.obstacles ?? []) {
    const r = o.radius + agentR
    const minX = Math.floor((o.x - r - originX) / cell)
    const maxX = Math.floor((o.x + r - originX) / cell)
    const minZ = Math.floor((o.z - r - originZ) / cell)
    const maxZ = Math.floor((o.z + r - originZ) / cell)
    for (let z = minZ; z <= maxZ; z++) {
      for (let x = minX; x <= maxX; x++) {
        if (x < 0 || z < 0 || x >= nx || z >= nz) continue
        const cx = originX + (x + 0.5) * cell
        const cz = originZ + (z + 0.5) * cell
        if ((cx - o.x) ** 2 + (cz - o.z) ** 2 <= r * r) walk[z * nx + x] = 0
      }
    }
  }
  return walk
}
