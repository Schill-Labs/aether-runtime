import type { World } from '../ecs/World'

/** Fast FNV-1a world fingerprint for agent verify (no pixels, no clock). */
export function hashWorld(
  world: World,
  extras: { scene: string; mood: string; instances: number; motion?: string },
): { hash: string; entity_count: number } {
  let h = 2166136261 >>> 0
  const feed = (s: string) => {
    for (let i = 0; i < s.length; i++) {
      h ^= s.charCodeAt(i)
      h = Math.imul(h, 16777619) >>> 0
    }
  }
  feed(extras.scene)
  feed(extras.mood)
  feed(String(extras.instances | 0))
  // Sort by name so recreate-after-undo (new ids) still verifies layout.
  const ents = [...world.values()].sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id)
  feed(String(ents.length))
  for (const e of ents) {
    feed(e.name)
    feed([...e.tags].sort().join(','))
    feed(e.object.position.x.toFixed(2))
    feed(e.object.position.y.toFixed(2))
    feed(e.object.position.z.toFixed(2))
    feed(e.object.rotation.y.toFixed(2))
    feed(e.object.scale.x.toFixed(2))
  }
  if (extras.motion) feed(extras.motion)
  return { hash: h.toString(16).padStart(8, '0'), entity_count: ents.length }
}
