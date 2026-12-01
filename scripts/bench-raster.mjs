/**
 * Triangle → heightfield raster evidence (Recast-class step).
 * Steep wall blocks cells; flat floor does not.
 */
import assert from 'node:assert/strict'

function triNormalY(t) {
  const abx = t.bx - t.ax,
    aby = t.by - t.ay,
    abz = t.bz - t.az
  const acx = t.cx - t.ax,
    acy = t.cy - t.ay,
    acz = t.cz - t.az
  const nx = aby * acz - abz * acy
  const ny = abz * acx - abx * acz
  const nz = abx * acy - aby * acx
  const len = Math.hypot(nx, ny, nz) || 1
  return ny / len
}

function pointInTri(px, pz, ax, az, bx, bz, cx, cz) {
  const sign = (x, z, x1, z1, x2, z2) => (x - x2) * (z1 - z2) - (x1 - x2) * (z - z2)
  const d1 = sign(px, pz, ax, az, bx, bz)
  const d2 = sign(px, pz, bx, bz, cx, cz)
  const d3 = sign(px, pz, cx, cz, ax, az)
  const hasNeg = d1 < 0 || d2 < 0 || d3 < 0
  const hasPos = d1 > 0 || d2 > 0 || d3 > 0
  return !(hasNeg && hasPos)
}

function triOverlapsCell(ax, az, bx, bz, cx, cz, x0, z0, x1, z1) {
  const inBox = (x, z) => x >= x0 && x <= x1 && z >= z0 && z <= z1
  if (inBox(ax, az) || inBox(bx, bz) || inBox(cx, cz)) return true
  return (
    pointInTri(x0, z0, ax, az, bx, bz, cx, cz) ||
    pointInTri(x1, z0, ax, az, bx, bz, cx, cz) ||
    pointInTri(x0, z1, ax, az, bx, bz, cx, cz) ||
    pointInTri(x1, z1, ax, az, bx, bz, cx, cz) ||
    pointInTri((x0 + x1) * 0.5, (z0 + z1) * 0.5, ax, az, bx, bz, cx, cz)
  )
}

function rasterize(walk, nx, nz, originX, originZ, cell, tris, slopeCos = 0.55) {
  let blocked = 0
  let steep = 0
  let flat = 0
  for (const t of tris) {
    const ny = Math.abs(triNormalY(t))
    const isSteep = ny < slopeCos
    if (isSteep) steep++
    else {
      flat++
      continue
    }
    const minX = Math.min(t.ax, t.bx, t.cx)
    const maxX = Math.max(t.ax, t.bx, t.cx)
    const minZ = Math.min(t.az, t.bz, t.cz)
    const maxZ = Math.max(t.az, t.bz, t.cz)
    const ix0 = Math.floor((minX - originX) / cell)
    const ix1 = Math.floor((maxX - originX) / cell)
    const iz0 = Math.floor((minZ - originZ) / cell)
    const iz1 = Math.floor((maxZ - originZ) / cell)
    for (let z = iz0; z <= iz1; z++) {
      for (let x = ix0; x <= ix1; x++) {
        if (x < 0 || z < 0 || x >= nx || z >= nz) continue
        const x0 = originX + x * cell
        const z0 = originZ + z * cell
        if (triOverlapsCell(t.ax, t.az, t.bx, t.bz, t.cx, t.cz, x0, z0, x0 + cell, z0 + cell)) {
          const i = z * nx + x
          if (walk[i]) {
            walk[i] = 0
            blocked++
          }
        }
      }
    }
  }
  return { blocked, steep, flat }
}

const nx = 16
const nz = 16
const cell = 1
const originX = -8
const originZ = -8

// Vertical wall strip at x=0
const wall = {
  ax: 0,
  ay: 0,
  az: -2,
  bx: 0,
  by: 3,
  bz: -2,
  cx: 0,
  cy: 3,
  cz: 2,
}
// Flat floor
const floor = {
  ax: -4,
  ay: 0,
  az: -4,
  bx: 4,
  by: 0,
  bz: -4,
  cx: 0,
  cy: 0,
  cz: 4,
}

const walk = new Uint8Array(nx * nz).fill(1)
const t0 = performance.now()
const r = rasterize(walk, nx, nz, originX, originZ, cell, [wall, floor])
const ms = performance.now() - t0

assert.ok(r.steep >= 1, 'wall counted steep')
assert.ok(r.flat >= 1, 'floor counted flat')
assert.ok(r.blocked > 0, 'wall blocks cells')
// Center column around x=0 should be blocked
const midX = Math.floor((0 - originX) / cell)
assert.equal(walk[8 * nx + midX], 0, 'cell under wall blocked')
// Far corner still walkable (floor did not block)
assert.equal(walk[0], 1, 'far cell walkable')

console.log(
  JSON.stringify(
    {
      blocked: r.blocked,
      steep: r.steep,
      flat: r.flat,
      ms: Math.round(ms * 1000) / 1000,
      pass: true,
      note: 'Triangle raster: steep blocks, flat keeps walkable (Recast-class)',
    },
    null,
    2,
  ),
)
