import type { AnimateC } from '../ecs/Components'
import type { World } from '../ecs/World'
import type { PrefabKind } from '../ai/Prefabs'

type SnapshotAnimation = AnimateC & { baseY?: number }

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
    animate?: SnapshotAnimation
    position: { x: number; y: number; z: number }
    yaw: number
    scale: number
  }>
  instances: number
  quality: string
}

type CaptureOpts = {
  world: World
  mood: string
  scene?: string
  camera: { x: number; y: number; z: number; yaw: number; pitch: number }
  instances: number
  quality: string
  materialOf?: (id: number) => string | undefined
  animationOf?: (id: number) => SnapshotAnimation | undefined
}

function entityRows(opts: CaptureOpts): WorldSnapshot['entities'] {
  return opts.world.values().map((e) => ({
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
    animate: opts.animationOf?.(e.id),
    position: {
      x: e.object.position.x,
      y: e.object.position.y,
      z: e.object.position.z,
    },
    yaw: e.object.rotation.y,
    scale: e.object.scale.x,
  }))
}

export function captureWorld(opts: CaptureOpts): WorldSnapshot {
  return {
    version: 1,
    mood: opts.mood,
    scene: opts.scene,
    camera: { ...opts.camera },
    instances: opts.instances,
    quality: opts.quality,
    entities: entityRows(opts),
  }
}

/** Fill a pooled snap in place (checkpoint pooling for agent verify loops). */
export function captureWorldInto(snap: WorldSnapshot, opts: CaptureOpts): WorldSnapshot {
  snap.version = 1
  snap.mood = opts.mood
  snap.scene = opts.scene
  snap.camera.x = opts.camera.x
  snap.camera.y = opts.camera.y
  snap.camera.z = opts.camera.z
  snap.camera.yaw = opts.camera.yaw
  snap.camera.pitch = opts.camera.pitch
  snap.instances = opts.instances
  snap.quality = opts.quality
  const rows = entityRows(opts)
  snap.entities.length = 0
  for (let i = 0; i < rows.length; i++) snap.entities.push(rows[i]!)
  return snap
}
