import type { World } from '../ecs/World'
import type { PrefabKind } from '../ai/Prefabs'

export type WorldSnapshot = {
  version: 1
  mood: string
  scene?: string
  camera: { x: number; y: number; z: number; yaw: number; pitch: number }
  entities: Array<{
    id: number
    name: string
    tags: string[]
    kind?: PrefabKind
    material?: string
    position: { x: number; y: number; z: number }
    yaw: number
    scale: number
  }>
  instances: number
  quality: string
}

export function captureWorld(opts: {
  world: World
  mood: string
  scene?: string
  camera: { x: number; y: number; z: number; yaw: number; pitch: number }
  instances: number
  quality: string
  materialOf?: (id: number) => string | undefined
}): WorldSnapshot {
  return {
    version: 1,
    mood: opts.mood,
    scene: opts.scene,
    camera: opts.camera,
    instances: opts.instances,
    quality: opts.quality,
    entities: opts.world.values().map((e) => ({
      id: e.id,
      name: e.name,
      tags: [...e.tags],
      kind: (e.tags.has('monolith') ||
      e.tags.has('crystal') ||
      e.tags.has('orb') ||
      e.tags.has('tower') ||
      e.tags.has('knot') ||
      e.tags.has('spire') ||
      e.tags.has('arch') ||
      e.tags.has('drone')
        ? ([...e.tags].find((t) =>
            ['monolith', 'crystal', 'orb', 'tower', 'knot', 'spire', 'arch', 'drone'].includes(t),
          ) as PrefabKind | undefined)
        : undefined),
      material: opts.materialOf?.(e.id),
      position: {
        x: e.object.position.x,
        y: e.object.position.y,
        z: e.object.position.z,
      },
      yaw: e.object.rotation.y,
      scale: e.object.scale.x,
    })),
  }
}
