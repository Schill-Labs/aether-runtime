import type { NavMesh } from './NavMesh'
import { simplifyContour } from './ContourSimplify'
import { mergeRegionSpans, spanToVerts, watershedRegions } from './Watershed'
import { rasterizeTriangles, type TriXZ } from './TriangleRaster'

export type BakeObstacle = {
  x: number
  z: number
  radius: number
  height?: number
}

/**
 * Voxel heightfield → watershed regions → merged convex spans → linked navmesh.
 * Recast-class: triangle rasterize → watershed → span merge → contour simplify.
 */
export function bakeHeightfield(
  navmesh: NavMesh,
  opts: {
    originX?: number
    originZ?: number
    width?: number
    depth?: number
    cell?: number
    obstacles?: BakeObstacle[]
    triangles?: TriXZ[]
    agentRadius?: number
  },
): {
  polys: number
  blocked: number
  cells: number
  regions: number
  spans: number
  tris: number
  raster: { steep: number; flat: number; blocked: number }
  contour: { rawVerts: number; simplifiedVerts: number }
} {
  const originX = opts.originX ?? -16
  const originZ = opts.originZ ?? -16
  const width = opts.width ?? 32
  const depth = opts.depth ?? 32
  const cell = opts.cell ?? 2
  const agentR = opts.agentRadius ?? 0.6
  const nx = Math.max(1, Math.floor(width / cell))
  const nz = Math.max(1, Math.floor(depth / cell))
  const walk = new Uint8Array(nx * nz)
  walk.fill(1)

  let blocked = 0
  let raster = { steep: 0, flat: 0, blocked: 0 }
  const tris = opts.triangles ?? []

  if (tris.length) {
    const agentCells = Math.max(0, Math.ceil(agentR / cell))
    raster = rasterizeTriangles(walk, nx, nz, originX, originZ, cell, tris, {
      walkableSlopeCos: 0.55,
      agentCells,
    })
    blocked += raster.blocked
  }

  // Optional circle obstacles (fallback / dynamic blockers)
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

  // Link spans that share an edge (same region or adjacent)
  for (let i = 0; i < spans.length; i++) {
    for (let j = i + 1; j < spans.length; j++) {
      if (spansShareEdge(spans[i]!, spans[j]!)) {
        navmesh.link(spanIds[i]!, spanIds[j]!)
      }
    }
  }

  return {
    polys: navmesh.list().length,
    blocked,
    cells: nx * nz,
    regions: regionCount,
    spans: spans.length,
    tris: tris.length,
    raster,
    contour: { rawVerts, simplifiedVerts },
  }
}

function spansShareEdge(
  a: { x0: number; z0: number; x1: number; z1: number },
  b: { x0: number; z0: number; x1: number; z1: number },
): boolean {
  // Horizontal adjacency
  if (a.x1 + 1 === b.x0 || b.x1 + 1 === a.x0) {
    const zOverlap = Math.min(a.z1, b.z1) - Math.max(a.z0, b.z0)
    if (zOverlap >= 0) return true
  }
  // Vertical adjacency
  if (a.z1 + 1 === b.z0 || b.z1 + 1 === a.z0) {
    const xOverlap = Math.min(a.x1, b.x1) - Math.max(a.x0, b.x0)
    if (xOverlap >= 0) return true
  }
  return false
}
