import * as THREE from 'three'
import type { ComponentStore } from '../ecs/Components'
import type { World } from '../ecs/World'
import type { SceneDoc } from '../world/SceneDoc'
/**
 * Agent-first in-engine editor — sticky selection + tool-loop mutate/export.
 * Not a Blender/Unity DCC: no viewport gizmos suite; agents drive select/xform/material/export + hash.
 */
export class Editor {
  selectedId: number | null = null
  private readonly outline = new THREE.Mesh(
    new THREE.BoxGeometry(1.05, 1.05, 1.05),
    new THREE.MeshBasicMaterial({
      color: 0x5eead4,
      wireframe: true,
      depthTest: false,
      transparent: true,
      opacity: 0.85,
    }),
  )
  private readonly root = new THREE.Group()
  enabled = false

  constructor() {
    this.outline.visible = false
    this.root.add(this.outline)
    this.root.visible = false
  }

  attach(scene: THREE.Scene): void {
    scene.add(this.root)
  }

  setEnabled(on: boolean): void {
    this.enabled = on
    this.root.visible = on
    if (!on) {
      this.selectedId = null
      this.outline.visible = false
    }
  }

  select(world: World, id: number | null): { selected: number | null } {
    if (!this.enabled) this.setEnabled(true)
    this.selectedId = id
    const e = id != null ? world.get(id) : undefined
    if (!e) {
      this.outline.visible = false
      this.selectedId = null
      return { selected: null }
    }
    this.outline.visible = true
    const box = new THREE.Box3().setFromObject(e.object)
    const size = new THREE.Vector3()
    const center = new THREE.Vector3()
    box.getSize(size)
    box.getCenter(center)
    this.outline.position.copy(center)
    this.outline.scale.set(
      Math.max(0.2, size.x),
      Math.max(0.2, size.y),
      Math.max(0.2, size.z),
    )
    return { selected: id }
  }

  /** Apply material to sticky selection (agent loop — no id re-pass). */
  materialSelected(
    world: World,
    material: string,
    apply: (id: number, material: string) => boolean,
  ): boolean {
    if (this.selectedId == null) return false
    if (!world.get(this.selectedId)) return false
    if (!apply(this.selectedId, material)) return false
    this.select(world, this.selectedId)
    return true
  }

  /** Raycast from NDC coords against entity meshes. */
  pick(
    world: World,
    camera: THREE.Camera,
    ndcX: number,
    ndcY: number,
  ): { selected: number | null } {
    const raycaster = new THREE.Raycaster()
    raycaster.setFromCamera(new THREE.Vector2(ndcX, ndcY), camera)
    const meshes: THREE.Object3D[] = []
    const map = new Map<THREE.Object3D, number>()
    for (const e of world.values()) {
      e.object.traverse((o) => {
        if ((o as THREE.Mesh).isMesh) {
          meshes.push(o)
          map.set(o, e.id)
        }
      })
    }
    const hits = raycaster.intersectObjects(meshes, false)
    const hit = hits[0]
    if (!hit) return this.select(world, null)
    let o: THREE.Object3D | null = hit.object
    while (o) {
      const id = map.get(o)
      if (id != null) return this.select(world, id)
      o = o.parent
    }
    return this.select(world, null)
  }

  translateSelected(world: World, dx: number, dy: number, dz: number): boolean {
    if (this.selectedId == null) return false
    const e = world.get(this.selectedId)
    if (!e) return false
    e.object.position.x += dx
    e.object.position.y += dy
    e.object.position.z += dz
    this.select(world, this.selectedId)
    return true
  }

  rotateSelected(world: World, dyaw: number, dpitch = 0, droll = 0): boolean {
    if (this.selectedId == null) return false
    const e = world.get(this.selectedId)
    if (!e) return false
    e.object.rotation.y += dyaw
    e.object.rotation.x += dpitch
    e.object.rotation.z += droll
    this.select(world, this.selectedId)
    return true
  }

  scaleSelected(world: World, factor: number): boolean {
    if (this.selectedId == null) return false
    const e = world.get(this.selectedId)
    if (!e) return false
    const f = Math.max(0.05, Math.min(16, factor))
    e.object.scale.multiplyScalar(f)
    this.select(world, this.selectedId)
    return true
  }

  exportScene(
    world: World,
    components: ComponentStore,
    meta: { name: string; mood: string },
  ): SceneDoc {
    const entities = world.values().map((e) => {
      const renderable = components.get('renderable', e.id)
      const animate = components.get('animate', e.id)
      return {
        name: e.name,
        prefab: renderable?.prefab ?? e.name,
        material: renderable?.material,
        position: [
          round(e.object.position.x),
          round(e.object.position.y),
          round(e.object.position.z),
        ] as [number, number, number],
        yaw: round(e.object.rotation.y),
        scale: round(e.object.scale.x),
        ...(animate
          ? { animate: { clip: animate.clip, speed: animate.speed } }
          : {}),
        tags: [...e.tags].filter((t) => t !== 'prop' && t !== (renderable?.prefab ?? '')),
      }
    })
    return {
      version: 1,
      name: meta.name,
      mood: meta.mood,
      entities,
    }
  }

  snapshot() {
    return { enabled: this.enabled, selected: this.selectedId }
  }
}

function round(n: number): number {
  return Math.round(n * 1000) / 1000
}
