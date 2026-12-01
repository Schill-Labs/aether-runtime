import type { World } from '../ecs/World'
import type { NavPoint } from './GridNav'

type Follow = {
  entityId: number
  path: NavPoint[]
  index: number
  speed: number
  idle: number
  lastX: number
  lastZ: number
}

/** Moves entities along smoothed nav paths; exposes arrive/stuck contracts for agents. */
export class PathFollower {
  private readonly jobs = new Map<number, Follow>()
  private arrivedTotal = 0
  private stuckTotal = 0

  follow(entityId: number, path: NavPoint[], speed = 4): void {
    if (!path.length) return
    const start = path[0]!
    this.jobs.set(entityId, {
      entityId,
      path,
      index: 0,
      speed,
      idle: 0,
      lastX: start.x,
      lastZ: start.z,
    })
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
        this.arrivedTotal++
        continue
      }
      const dx = target.x - e.object.position.x
      const dz = target.z - e.object.position.z
      const dist = Math.hypot(dx, dz)
      if (dist < 0.15) {
        job.index++
        job.idle = 0
        if (job.index >= job.path.length) {
          this.jobs.delete(job.entityId)
          this.arrivedTotal++
        }
        continue
      }
      const step = Math.min(dist, job.speed * dt)
      e.object.position.x += (dx / dist) * step
      e.object.position.z += (dz / dist) * step
      e.object.rotation.y = Math.atan2(dx, dz)
      const moved = Math.hypot(
        e.object.position.x - job.lastX,
        e.object.position.z - job.lastZ,
      )
      job.lastX = e.object.position.x
      job.lastZ = e.object.position.z
      if (moved < 1e-4) job.idle++
      else job.idle = 0
      if (job.idle > 45) {
        this.jobs.delete(job.entityId)
        this.stuckTotal++
      }
    }
  }

  active(): number {
    return this.jobs.size
  }

  /** Agent verify digest — Detour-class follow contract without Crowd plugin. */
  contract(): {
    active: number
    arrived_total: number
    stuck_total: number
    success_rate: number
  } {
    const done = this.arrivedTotal + this.stuckTotal
    return {
      active: this.jobs.size,
      arrived_total: this.arrivedTotal,
      stuck_total: this.stuckTotal,
      success_rate: done === 0 ? 1 : this.arrivedTotal / done,
    }
  }
}
