import type { NavPoint } from './GridNav'

/** Region id per cell; 0 = blocked/unassigned. */
export type RegionMap = {
  nx: number
  nz: number
  cell: number
  originX: number
  originZ: number
  regions: Int32Array
  regionCount: number
}

/**
 * Flood-fill contiguous walkable cells into regions (Recast watershed-lite).
 * Then merge axis-aligned spans into larger convex quads.
 */
export function watershedRegions(
  walk: Uint8Array,
  nx: number,
  nz: number,
): { regions: Int32Array; regionCount: number } {
  const regions = new Int32Array(nx * nz)
  let regionCount = 0
  const stack: number[] = []

  for (let i = 0; i < walk.length; i++) {
    if (!walk[i] || regions[i]) continue
    regionCount++
    const id = regionCount
    stack.length = 0
    stack.push(i)
    regions[i] = id
    while (stack.length) {
      const cur = stack.pop()!
      const x = cur % nx
      const z = (cur / nx) | 0
      const neigh = [
        x > 0 ? cur - 1 : -1,
        x + 1 < nx ? cur + 1 : -1,
        z > 0 ? cur - nx : -1,
        z + 1 < nz ? cur + nx : -1,
      ]
      for (const n of neigh) {
        if (n < 0 || !walk[n] || regions[n]) continue
        regions[n] = id
        stack.push(n)
      }
    }
  }
  return { regions, regionCount }
}

export type MergedSpan = {
  region: number
  x0: number
  z0: number
  x1: number
  z1: number
}

/** Greedy horizontal then vertical span merge within each region. */
export function mergeRegionSpans(
  regions: Int32Array,
  nx: number,
  nz: number,
): MergedSpan[] {
  const used = new Uint8Array(nx * nz)
  const spans: MergedSpan[] = []

  for (let z = 0; z < nz; z++) {
    for (let x = 0; x < nx; x++) {
      const i = z * nx + x
      const rid = regions[i]!
      if (!rid || used[i]) continue

      // Expand in +x
      let x1 = x
      while (
        x1 + 1 < nx &&
        regions[z * nx + (x1 + 1)] === rid &&
        !used[z * nx + (x1 + 1)]
      ) {
        x1++
      }
      // Expand in +z while full row matches
      let z1 = z
      outer: while (z1 + 1 < nz) {
        for (let xx = x; xx <= x1; xx++) {
          const j = (z1 + 1) * nx + xx
          if (regions[j] !== rid || used[j]) break outer
        }
        z1++
      }
      for (let zz = z; zz <= z1; zz++) {
        for (let xx = x; xx <= x1; xx++) used[zz * nx + xx] = 1
      }
      spans.push({ region: rid, x0: x, z0: z, x1, z1 })
    }
  }
  return spans
}

export function spanToVerts(
  span: MergedSpan,
  originX: number,
  originZ: number,
  cell: number,
): NavPoint[] {
  const x0 = originX + span.x0 * cell
  const z0 = originZ + span.z0 * cell
  const x1 = originX + (span.x1 + 1) * cell
  const z1 = originZ + (span.z1 + 1) * cell
  return [
    { x: x0, z: z0 },
    { x: x1, z: z0 },
    { x: x1, z: z1 },
    { x: x0, z: z1 },
  ]
}
