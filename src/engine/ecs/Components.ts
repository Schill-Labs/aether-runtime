/** Typed component bags — step toward a real ECS, not marketing. */

export type TransformC = {
  x: number
  y: number
  z: number
  yaw: number
  pitch: number
  roll: number
  sx: number
  sy: number
  sz: number
}

export type RenderableC = {
  prefab: string
  material: string
  castShadow: boolean
}

export type RigidBodyC = {
  radius: number
  mass: number
  kinematic: boolean
}

export type AnimateC = {
  clip: string
  time: number
  speed: number
  looping: boolean
}

export type ComponentMap = {
  transform: TransformC
  renderable: RenderableC
  rigidbody: RigidBodyC
  animate: AnimateC
}

export type ComponentName = keyof ComponentMap

export class ComponentStore {
  private readonly bags = new Map<ComponentName, Map<number, unknown>>()

  set<K extends ComponentName>(name: K, entityId: number, value: ComponentMap[K]): void {
    let bag = this.bags.get(name)
    if (!bag) {
      bag = new Map()
      this.bags.set(name, bag)
    }
    bag.set(entityId, value)
  }

  get<K extends ComponentName>(name: K, entityId: number): ComponentMap[K] | undefined {
    return this.bags.get(name)?.get(entityId) as ComponentMap[K] | undefined
  }

  has(name: ComponentName, entityId: number): boolean {
    return this.bags.get(name)?.has(entityId) ?? false
  }

  removeEntity(entityId: number): void {
    for (const bag of this.bags.values()) bag.delete(entityId)
  }

  clear(): void {
    this.bags.clear()
  }

  query<K extends ComponentName>(...names: K[]): number[] {
    if (!names.length) return []
    const first = this.bags.get(names[0]!)
    if (!first) return []
    const out: number[] = []
    for (const id of first.keys()) {
      if (names.every((n) => this.bags.get(n)?.has(id))) out.push(id)
    }
    return out
  }

  snapshot(): Record<string, Array<{ id: number; data: unknown }>> {
    const out: Record<string, Array<{ id: number; data: unknown }>> = {}
    for (const [name, bag] of this.bags) {
      out[name] = [...bag.entries()].map(([id, data]) => ({ id, data }))
    }
    return out
  }
}
