import type { Object3D } from 'three'

export type EntityId = number

export type Entity = {
  id: EntityId
  name: string
  tags: Set<string>
  object: Object3D
  velocity?: { x: number; y: number; z: number }
  lifetime?: number
  update?: (dt: number, world: World) => void
  onRemove?: () => void
}

export class World {
  private nextId = 1
  private readonly entities = new Map<EntityId, Entity>()
  private readonly byTag = new Map<string, Set<EntityId>>()

  get size(): number {
    return this.entities.size
  }

  values(): Entity[] {
    return [...this.entities.values()]
  }

  add(partial: Omit<Entity, 'id'> & { id?: EntityId }): Entity {
    const id = partial.id ?? this.nextId
    this.nextId = Math.max(this.nextId, id + 1)
    const entity: Entity = { ...partial, id, tags: new Set(partial.tags) }
    this.entities.set(id, entity)
    for (const tag of entity.tags) this.tag(id, tag)
    return entity
  }

  get(id: EntityId): Entity | undefined {
    return this.entities.get(id)
  }

  remove(id: EntityId): void {
    const e = this.entities.get(id)
    if (!e) return
    e.onRemove?.()
    e.object.parent?.remove(e.object)
    for (const tag of e.tags) this.byTag.get(tag)?.delete(id)
    this.entities.delete(id)
  }

  clear(predicate?: (e: Entity) => boolean): void {
    for (const e of [...this.entities.values()]) {
      if (!predicate || predicate(e)) this.remove(e.id)
    }
  }

  tagged(tag: string): Entity[] {
    const ids = this.byTag.get(tag)
    if (!ids) return []
    return [...ids].map((id) => this.entities.get(id)!).filter(Boolean)
  }

  update(dt: number): void {
    for (const e of [...this.entities.values()]) {
      if (e.lifetime != null) {
        e.lifetime -= dt
        if (e.lifetime <= 0) {
          this.remove(e.id)
          continue
        }
      }
      if (e.velocity) {
        e.object.position.x += e.velocity.x * dt
        e.object.position.y += e.velocity.y * dt
        e.object.position.z += e.velocity.z * dt
      }
      e.update?.(dt, this)
    }
  }

  private tag(id: EntityId, tag: string): void {
    let set = this.byTag.get(tag)
    if (!set) {
      set = new Set()
      this.byTag.set(tag, set)
    }
    set.add(id)
  }
}
