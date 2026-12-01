/** Distance interest management for replica snapshots. */

export type InterestEntity = {
  id: number
  name: string
  x: number
  y: number
  z: number
}

export function filterInterest(
  entities: InterestEntity[],
  focus: { x: number; y: number; z: number },
  radius: number,
  max = 64,
): InterestEntity[] {
  const r2 = radius * radius
  return entities
    .map((e) => {
      const dx = e.x - focus.x
      const dy = e.y - focus.y
      const dz = e.z - focus.z
      return { e, d2: dx * dx + dy * dy + dz * dz }
    })
    .filter((row) => row.d2 <= r2)
    .sort((a, b) => a.d2 - b.d2)
    .slice(0, max)
    .map((row) => row.e)
}
