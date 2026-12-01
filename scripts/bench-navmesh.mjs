/** Navmesh + watershed merge smoke. */

function pointInConvex(x, z, verts) {
  let sign = 0
  for (let i = 0; i < verts.length; i++) {
    const a = verts[i]
    const b = verts[(i + 1) % verts.length]
    const cross = (b.x - a.x) * (z - a.z) - (b.z - a.z) * (x - a.x)
    if (cross === 0) continue
    const s = cross > 0 ? 1 : -1
    if (sign === 0) sign = s
    else if (s !== sign) return false
  }
  return true
}

function watershed(walk, nx, nz) {
  const regions = new Int32Array(nx * nz)
  let regionCount = 0
  const stack = []
  for (let i = 0; i < walk.length; i++) {
    if (!walk[i] || regions[i]) continue
    regionCount++
    const id = regionCount
    stack.length = 0
    stack.push(i)
    regions[i] = id
    while (stack.length) {
      const cur = stack.pop()
      const x = cur % nx
      const z = (cur / nx) | 0
      for (const n of [
        x > 0 ? cur - 1 : -1,
        x + 1 < nx ? cur + 1 : -1,
        z > 0 ? cur - nx : -1,
        z + 1 < nz ? cur + nx : -1,
      ]) {
        if (n < 0 || !walk[n] || regions[n]) continue
        regions[n] = id
        stack.push(n)
      }
    }
  }
  return { regions, regionCount }
}

function mergeSpans(regions, nx, nz) {
  const used = new Uint8Array(nx * nz)
  const spans = []
  for (let z = 0; z < nz; z++) {
    for (let x = 0; x < nx; x++) {
      const i = z * nx + x
      const rid = regions[i]
      if (!rid || used[i]) continue
      let x1 = x
      while (x1 + 1 < nx && regions[z * nx + (x1 + 1)] === rid && !used[z * nx + (x1 + 1)]) x1++
      let z1 = z
      outer: while (z1 + 1 < nz) {
        for (let xx = x; xx <= x1; xx++) {
          const j = (z1 + 1) * nx + xx
          if (regions[j] !== rid || used[j]) break outer
        }
        z1++
      }
      for (let zz = z; zz <= z1; zz++) for (let xx = x; xx <= x1; xx++) used[zz * nx + xx] = 1
      spans.push({ rid, x0: x, z0: z, x1, z1 })
    }
  }
  return spans
}

const nx = 16
const nz = 16
const walk = new Uint8Array(nx * nz).fill(1)
// Block a cross through the middle → multiple regions
for (let i = 0; i < nx; i++) walk[8 * nx + i] = 0
for (let i = 0; i < nz; i++) walk[i * nx + 8] = 0
walk[8 * nx + 8] = 0

const { regions, regionCount } = watershed(walk, nx, nz)
const spans = mergeSpans(regions, nx, nz)
const cellPolys = walk.reduce((a, v) => a + v, 0)
const merged = spans.length < cellPolys

const result = {
  cells: nx * nz,
  walkable: cellPolys,
  regions: regionCount,
  spans: spans.length,
  merge_reduces_polys: merged,
  pass: regionCount >= 4 && merged && spans.length > 0,
}
console.log(JSON.stringify(result, null, 2))
if (!result.pass) process.exit(1)
