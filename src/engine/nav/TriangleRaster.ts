/**
 * Recast-class triangle → 2D heightfield rasterization (XZ projection + slope filter).
 * Marks cells blocked where geometry is too steep to walk, with optional agent dilation.
 */

export type TriXZ = {
  ax: number
  ay: number
  az: number
  bx: number
  by: number
  bz: number
  cx: number
  cy: number
  cz: number
}

/** True if axis-aligned cell square [x0,x1]×[z0,z1] overlaps triangle ABC in XZ. */
export function triOverlapsCell(
  ax: number,
  az: number,
  bx: number,
  bz: number,
  cx: number,
  cz: number,
  x0: number,
  z0: number,
  x1: number,
  z1: number,
): boolean {
  // Any vertex inside cell
  if (inBox(ax, az, x0, z0, x1, z1) || inBox(bx, bz, x0, z0, x1, z1) || inBox(cx, cz, x0, z0, x1, z1))
    return true
  // Cell corners inside triangle
  if (
    pointInTri(x0, z0, ax, az, bx, bz, cx, cz) ||
    pointInTri(x1, z0, ax, az, bx, bz, cx, cz) ||
    pointInTri(x0, z1, ax, az, bx, bz, cx, cz) ||
    pointInTri(x1, z1, ax, az, bx, bz, cx, cz) ||
    pointInTri((x0 + x1) * 0.5, (z0 + z1) * 0.5, ax, az, bx, bz, cx, cz)
  )
    return true
  // Edges vs cell (coarse)
  return (
    edgeHitsBox(ax, az, bx, bz, x0, z0, x1, z1) ||
    edgeHitsBox(bx, bz, cx, cz, x0, z0, x1, z1) ||
    edgeHitsBox(cx, cz, ax, az, x0, z0, x1, z1)
  )
}

function inBox(x: number, z: number, x0: number, z0: number, x1: number, z1: number): boolean {
  return x >= x0 && x <= x1 && z >= z0 && z <= z1
}

function pointInTri(
  px: number,
  pz: number,
  ax: number,
  az: number,
  bx: number,
  bz: number,
  cx: number,
  cz: number,
): boolean {
  const d1 = sign(px, pz, ax, az, bx, bz)
  const d2 = sign(px, pz, bx, bz, cx, cz)
  const d3 = sign(px, pz, cx, cz, ax, az)
  const hasNeg = d1 < 0 || d2 < 0 || d3 < 0
  const hasPos = d1 > 0 || d2 > 0 || d3 > 0
  return !(hasNeg && hasPos)
}

function sign(px: number, pz: number, ax: number, az: number, bx: number, bz: number): number {
  return (px - bx) * (az - bz) - (ax - bx) * (pz - bz)
}

function edgeHitsBox(
  x0: number,
  z0: number,
  x1: number,
  z1: number,
  bx0: number,
  bz0: number,
  bx1: number,
  bz1: number,
): boolean {
  // Liang-Barsky-ish: sample midpoint + endpoints already covered
  const mx = (x0 + x1) * 0.5
  const mz = (z0 + z1) * 0.5
  return inBox(mx, mz, bx0, bz0, bx1, bz1)
}

/** World Y normal of triangle; walkable if ~upright (ny above threshold). */
export function triNormalY(t: TriXZ): number {
  const abx = t.bx - t.ax
  const aby = t.by - t.ay
  const abz = t.bz - t.az
  const acx = t.cx - t.ax
  const acy = t.cy - t.ay
  const acz = t.cz - t.az
  const nx = aby * acz - abz * acy
  const ny = abz * acx - abx * acz
  const nz = abx * acy - aby * acx
  const len = Math.hypot(nx, ny, nz) || 1
  return ny / len
}

/**
 * Rasterize triangles into walk mask (1=walkable). Steep faces block; flat keep walkable.
 * Returns cells newly blocked.
 */
export function rasterizeTriangles(
  walk: Uint8Array,
  nx: number,
  nz: number,
  originX: number,
  originZ: number,
  cell: number,
  tris: TriXZ[],
  opts?: { walkableSlopeCos?: number; agentCells?: number },
): { blocked: number; steep: number; flat: number } {
  const slopeCos = opts?.walkableSlopeCos ?? 0.55 // ~cos(57°) — walls/steep block
  const dilate = Math.max(0, opts?.agentCells ?? 0)
  let steep = 0
  let flat = 0
  const mark = new Uint8Array(nx * nz)

  for (const t of tris) {
    const ny = triNormalY(t)
    const minX = Math.min(t.ax, t.bx, t.cx)
    const maxX = Math.max(t.ax, t.bx, t.cx)
    const minZ = Math.min(t.az, t.bz, t.cz)
    const maxZ = Math.max(t.az, t.bz, t.cz)
    const ix0 = Math.floor((minX - originX) / cell)
    const ix1 = Math.floor((maxX - originX) / cell)
    const iz0 = Math.floor((minZ - originZ) / cell)
    const iz1 = Math.floor((maxZ - originZ) / cell)
    const isSteep = Math.abs(ny) < slopeCos
    if (isSteep) steep++
    else flat++
    if (!isSteep) continue // walkable surface — leave walk=1

    for (let z = iz0; z <= iz1; z++) {
      for (let x = ix0; x <= ix1; x++) {
        if (x < 0 || z < 0 || x >= nx || z >= nz) continue
        const x0 = originX + x * cell
        const z0 = originZ + z * cell
        const x1 = x0 + cell
        const z1 = z0 + cell
        if (triOverlapsCell(t.ax, t.az, t.bx, t.bz, t.cx, t.cz, x0, z0, x1, z1)) {
          mark[z * nx + x] = 1
        }
      }
    }
  }

  // Dilate blocked footprint by agent radius (in cells)
  if (dilate > 0) {
    const dil = new Uint8Array(mark)
    for (let z = 0; z < nz; z++) {
      for (let x = 0; x < nx; x++) {
        if (!mark[z * nx + x]) continue
        for (let dz = -dilate; dz <= dilate; dz++) {
          for (let dx = -dilate; dx <= dilate; dx++) {
            if (dx * dx + dz * dz > dilate * dilate) continue
            const xx = x + dx
            const zz = z + dz
            if (xx < 0 || zz < 0 || xx >= nx || zz >= nz) continue
            dil[zz * nx + xx] = 1
          }
        }
      }
    }
    mark.set(dil)
  }

  let blocked = 0
  for (let i = 0; i < mark.length; i++) {
    if (mark[i] && walk[i]) {
      walk[i] = 0
      blocked++
    }
  }
  return { blocked, steep, flat }
}
