import type { NavPoint } from './GridNav'

/** Douglas–Peucker style simplify for nav polygon outlines (Recast contour stage). */
export function simplifyContour(verts: NavPoint[], epsilon = 0.35): NavPoint[] {
  if (verts.length <= 3) return verts.map((v) => ({ ...v }))
  // Closed poly: operate on ring without duplicating first
  const pts = verts.map((v) => ({ ...v }))
  const keep = new Uint8Array(pts.length)
  keep[0] = 1
  keep[pts.length - 1] = 1
  simplifySection(pts, 0, pts.length - 1, epsilon, keep)
  const out: NavPoint[] = []
  for (let i = 0; i < pts.length; i++) if (keep[i]) out.push(pts[i]!)
  // Ensure closed-ish convex remains ≥3
  return out.length >= 3 ? out : verts.map((v) => ({ ...v }))
}

function simplifySection(
  pts: NavPoint[],
  first: number,
  last: number,
  epsilon: number,
  keep: Uint8Array,
): void {
  if (last <= first + 1) return
  let maxDist = 0
  let index = first
  const a = pts[first]!
  const b = pts[last]!
  for (let i = first + 1; i < last; i++) {
    const d = perpDist(pts[i]!, a, b)
    if (d > maxDist) {
      maxDist = d
      index = i
    }
  }
  if (maxDist > epsilon) {
    keep[index] = 1
    simplifySection(pts, first, index, epsilon, keep)
    simplifySection(pts, index, last, epsilon, keep)
  }
}

function perpDist(p: NavPoint, a: NavPoint, b: NavPoint): number {
  const dx = b.x - a.x
  const dz = b.z - a.z
  const len = Math.hypot(dx, dz) || 1
  return Math.abs((p.x - a.x) * dz - (p.z - a.z) * dx) / len
}
