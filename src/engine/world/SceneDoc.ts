/** Declarative scene document — the unit of content, not a full Unreal map. */

import type { GroundEnvironmentOcclusionDoc } from '../render/GroundEnvironmentOcclusion'

export type SceneEntityDoc = {
  name: string
  prefab: string
  material?: string
  position?: [number, number, number]
  yaw?: number
  scale?: number
  animate?: { clip: string; speed?: number }
  physics?: { radius?: number }
  tags?: string[]
}

type SceneModelDoc = { url: string; translation: [number, number, number]; scale: number }

type StudioDoc = {
  model: SceneModelDoc
  camera: { eye: [number, number, number]; target: [number, number, number]; fov: number }
  environment: {
    hdri: string
    intensity: number
    exposure: number
    background: string
    ground: {
      color: string
      roughness: number
      metalness: number
      occlusion?: GroundEnvironmentOcclusionDoc
    }
  }
}

export type SceneDoc = {
  version: 1
  name: string
  mood: string
  camera?: { x: number; y: number; z: number; yaw: number; pitch: number }
  entities: SceneEntityDoc[]
  instances?: { count: number; radius?: number }
  model?: SceneModelDoc
  stageFixtures?: boolean
  studio?: StudioDoc
}

export const DEMO_SCENES: Record<string, SceneDoc> = {
  atrium: {
    version: 1,
    name: 'atrium',
    mood: 'dusk',
    camera: { x: 0, y: 5, z: 14, yaw: 0, pitch: -0.2 },
    entities: [
      { name: 'gate', prefab: 'arch', position: [0, 0, 6], scale: 1.2, material: 'gold_emit' },
      { name: 'left', prefab: 'monolith', position: [-5, 0, -2], material: 'metal_dark' },
      { name: 'right', prefab: 'monolith', position: [5, 0, -2], material: 'metal_dark' },
      { name: 'heart', prefab: 'orb', position: [0, 0, -4], animate: { clip: 'idle_bob' }, material: 'teal_glass' },
      { name: 'knot', prefab: 'knot', position: [-7, 0, 3], animate: { clip: 'spin', speed: 0.6 }, material: 'gold_emit' },
    ],
  },
  neon_yard: {
    version: 1,
    name: 'neon_yard',
    mood: 'neon',
    camera: { x: 4, y: 6, z: 16, yaw: -0.2, pitch: -0.25 },
    entities: [
      { name: 'beacon', prefab: 'tower', position: [0, 0, -6], material: 'teal_glass' },
      { name: 'd1', prefab: 'drone', position: [3, 2, 0], animate: { clip: 'orbit_yaw' }, physics: { radius: 0.5 } },
      { name: 'd2', prefab: 'drone', position: [-3, 2.5, 2], animate: { clip: 'idle_bob' } },
      { name: 'spire', prefab: 'spire', position: [8, 0, -2], material: 'ice' },
    ],
    instances: { count: 800, radius: 20 },
  },
  ember_field: {
    version: 1,
    name: 'ember_field',
    mood: 'ember',
    entities: [
      { name: 'a', prefab: 'crystal', position: [-4, 0, -4], material: 'ember', animate: { clip: 'pulse' } },
      { name: 'b', prefab: 'crystal', position: [4, 0, -3], material: 'ember', animate: { clip: 'pulse', speed: 1.2 } },
      { name: 'c', prefab: 'tower', position: [0, 0, -8], material: 'ember' },
    ],
    instances: { count: 1500, radius: 24 },
  },
  storm_bridge: {
    version: 1,
    name: 'storm_bridge',
    mood: 'storm',
    camera: { x: -2, y: 5, z: 12, yaw: 0.15, pitch: -0.2 },
    entities: [
      { name: 'bridge', prefab: 'arch', position: [0, 0, 0], scale: 1.4, material: 'ice' },
      { name: 'pylon_l', prefab: 'spire', position: [-6, 0, -2], material: 'metal_dark' },
      { name: 'pylon_r', prefab: 'spire', position: [6, 0, -2], material: 'metal_dark' },
      { name: 'lamp', prefab: 'orb', position: [0, 0, -5], material: 'ice', animate: { clip: 'idle_bob' } },
      {
        name: 'scout',
        prefab: 'drone',
        position: [2, 3, 4],
        material: 'teal_glass',
        animate: { clip: 'orbit_yaw' },
        physics: { radius: 0.45 },
      },
    ],
    instances: { count: 400, radius: 16 },
  },
  crystal_garden: {
    version: 1,
    name: 'crystal_garden',
    mood: 'crystal',
    camera: { x: 0, y: 4, z: 11, yaw: 0, pitch: -0.22 },
    entities: [
      { name: 'c1', prefab: 'crystal', position: [-3, 0, -2], material: 'ice', animate: { clip: 'pulse' } },
      { name: 'c2', prefab: 'crystal', position: [0, 0, -4], material: 'teal_glass', animate: { clip: 'pulse', speed: 0.8 } },
      { name: 'c3', prefab: 'crystal', position: [3, 0, -2], material: 'ice', animate: { clip: 'spin', speed: 0.3 } },
      { name: 'obelisk', prefab: 'monolith', position: [0, 0, -8], material: 'metal_dark' },
    ],
  },
}

export function listScenes(): string[] {
  return Object.keys(DEMO_SCENES)
}
