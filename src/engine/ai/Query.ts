import type { World } from '../ecs/World'
import type { ComponentStore } from '../ecs/Components'
import type { SpatialHash } from '../ecs/SpatialHash'

export type QueryArgs = {
  tag?: string
  prefab?: string
  has?: string[]
  near?: { x: number; y: number; z: number; radius: number }
  limit?: number
}

export function queryEntities(
  world: World,
  components: ComponentStore,
  args: QueryArgs,
  spatial?: SpatialHash,
) {
  const limit = Math.max(1, Math.min(200, args.limit ?? 32))
  let ids: number[]

  if (args.near && spatial) {
    const { x, z, radius } = args.near
    ids = spatial.query(x, z, radius)
    if (args.tag) ids = ids.filter((id) => world.get(id)?.tags.has(args.tag!))
  } else {
    ids = args.tag
      ? world.tagged(args.tag).map((e) => e.id)
      : world.values().map((e) => e.id)
  }

  if (args.prefab) {
    ids = ids.filter((id) => world.get(id)?.tags.has(args.prefab!))
  }
  if (args.has?.length) {
    ids = ids.filter((id) => args.has!.every((c) => components.has(c as never, id)))
  }
  if (args.near) {
    const { x, y, z, radius } = args.near
    const r2 = radius * radius
    ids = ids.filter((id) => {
      const e = world.get(id)
      if (!e) return false
      const dx = e.object.position.x - x
      const dy = e.object.position.y - y
      const dz = e.object.position.z - z
      return dx * dx + dy * dy + dz * dz <= r2
    })
  }

  return ids.slice(0, limit).map((id) => {
    const e = world.get(id)!
    return {
      id,
      name: e.name,
      tags: [...e.tags],
      position: {
        x: round(e.object.position.x),
        y: round(e.object.position.y),
        z: round(e.object.position.z),
      },
      components: {
        transform: components.has('transform', id),
        renderable: components.has('renderable', id),
        rigidbody: components.has('rigidbody', id),
        animate: components.has('animate', id),
      },
    }
  })
}

function round(n: number): number {
  return Math.round(n * 1000) / 1000
}
