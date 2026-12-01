import type { World } from '../ecs/World'
import type { NavPoint } from './GridNav'

type Follow = {
  entityId: number
  path: NavPoint[]
  index: number
  speed: number
}

/** Moves entities along smoothed nav paths each tick. */
export class PathFollower {
  private readonly jobs = new Map<number, Follow>()

  follow(entityId: number, path: NavPoint[], speed = 4): void {
    if (!path.length) return
    this.jobs.set(entityId, { entityId, path, index: 0, speed })
  }

  clear(entityId?: number): void {
    if (entityId == null) this.jobs.clear()
    else this.jobs.delete(entityId)
  }

  tick(dt: number, world: World): void {
    for (const job of [...this.jobs.values()]) {
      const e = world.get(job.entityId)
      if (!e) {
        this.jobs.delete(job.entityId)
        continue
      }
      const target = job.path[job.index]
      if (!target) {
        this.jobs.delete(job.entityId)
        continue
      }
      const dx = target.x - e.object.position.x
      const dz = target.z - e.object.position.z
      const dist = Math.hypot(dx, dz)
      if (dist < 0.15) {
        job.index++
        if (job.index >= job.path.length) this.jobs.delete(job.entityId)
        continue
      }
      const step = Math.min(dist, job.speed * dt)
      e.object.position.x += (dx / dist) * step
      e.object.position.z += (dz / dist) * step
      e.object.rotation.y = Math.atan2(dx, dz)
    }
  }

  active(): number {
    return this.jobs.size
  }
}
