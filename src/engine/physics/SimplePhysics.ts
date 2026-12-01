import type { World } from '../ecs/World'

export type Body = {
  entityId: number
  radius: number
  mass: number
  vx: number
  vy: number
  vz: number
  grounded: boolean
}

/** Sphere physics with uniform-grid broadphase — O(n) neighbor checks vs O(n²). */
export class SimplePhysics {
  readonly bodies = new Map<number, Body>()
  gravity = -18
  damping = 0.12
  bounce = 0.35
  cellSize = 2.5

  attach(entityId: number, radius = 0.5, mass = 1): Body {
    const body: Body = {
      entityId,
      radius,
      mass,
      vx: 0,
      vy: 0,
      vz: 0,
      grounded: false,
    }
    this.bodies.set(entityId, body)
    return body
  }

  detach(entityId: number): void {
    this.bodies.delete(entityId)
  }

  clear(): void {
    this.bodies.clear()
  }

  impulse(entityId: number, ix: number, iy: number, iz: number): boolean {
    const b = this.bodies.get(entityId)
    if (!b) return false
    b.vx += ix / b.mass
    b.vy += iy / b.mass
    b.vz += iz / b.mass
    b.grounded = false
    return true
  }

  step(dt: number, world: World): void {
    const list: Body[] = []
    for (const b of this.bodies.values()) {
      const e = world.get(b.entityId)
      if (!e) {
        this.bodies.delete(b.entityId)
        continue
      }
      list.push(b)
      b.vy += this.gravity * dt
      e.object.position.x += b.vx * dt
      e.object.position.y += b.vy * dt
      e.object.position.z += b.vz * dt

      if (e.object.position.y < b.radius) {
        e.object.position.y = b.radius
        if (b.vy < 0) b.vy = -b.vy * this.bounce
        b.vx *= 1 - this.damping
        b.vz *= 1 - this.damping
        b.grounded = Math.abs(b.vy) < 0.4
        if (b.grounded) b.vy = 0
      }
    }

    if (list.length < 2) return

    const grid = new Map<number, number[]>()
    const cs = this.cellSize
    const key = (cx: number, cz: number) => ((cx + 512) << 16) | ((cz + 512) & 0xffff)

    for (let i = 0; i < list.length; i++) {
      const b = list[i]!
      const e = world.get(b.entityId)!
      const cx = Math.floor(e.object.position.x / cs)
      const cz = Math.floor(e.object.position.z / cs)
      const k = key(cx, cz)
      let cell = grid.get(k)
      if (!cell) {
        cell = []
        grid.set(k, cell)
      }
      cell.push(i)
    }

    const tested = new Set<number>()
    for (let i = 0; i < list.length; i++) {
      const a = list[i]!
      const ea = world.get(a.entityId)!
      const cx = Math.floor(ea.object.position.x / cs)
      const cz = Math.floor(ea.object.position.z / cs)
      for (let ox = -1; ox <= 1; ox++) {
        for (let oz = -1; oz <= 1; oz++) {
          const cell = grid.get(key(cx + ox, cz + oz))
          if (!cell) continue
          for (const j of cell) {
            if (j <= i) continue
            const pair = i * 100000 + j
            if (tested.has(pair)) continue
            tested.add(pair)
            const b = list[j]!
            const eb = world.get(b.entityId)!
            const dx = eb.object.position.x - ea.object.position.x
            const dy = eb.object.position.y - ea.object.position.y
            const dz = eb.object.position.z - ea.object.position.z
            const dist = Math.hypot(dx, dy, dz) || 1e-6
            const min = a.radius + b.radius
            if (dist >= min) continue
            const push = (min - dist) * 0.5
            const nx = dx / dist
            const ny = dy / dist
            const nz = dz / dist
            ea.object.position.x -= nx * push
            ea.object.position.y -= ny * push
            ea.object.position.z -= nz * push
            eb.object.position.x += nx * push
            eb.object.position.y += ny * push
            eb.object.position.z += nz * push
          }
        }
      }
    }
  }
}
