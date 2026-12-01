import type { World } from '../ecs/World'

export type ScriptContext = {
  id: number
  dt: number
  time: number
  world: World
  bb: { get: (k: string) => unknown; set: (k: string, v: unknown) => void }
}

export type ScriptFn = (ctx: ScriptContext) => void

const builtins: Record<string, ScriptFn> = {
  spin_y: (ctx) => {
    const e = ctx.world.get(ctx.id)
    if (e) e.object.rotation.y += ctx.dt * 1.2
  },
  bob: (ctx) => {
    const e = ctx.world.get(ctx.id)
    if (!e) return
    const base = Number(ctx.bb.get(`bob_base_${ctx.id}`) ?? e.object.position.y)
    ctx.bb.set(`bob_base_${ctx.id}`, base)
    e.object.position.y = base + Math.sin(ctx.time * 2 + ctx.id) * 0.25
  },
  seek_origin: (ctx) => {
    const e = ctx.world.get(ctx.id)
    if (!e) return
    e.object.position.x += (0 - e.object.position.x) * Math.min(1, ctx.dt * 0.4)
    e.object.position.z += (0 - e.object.position.z) * Math.min(1, ctx.dt * 0.4)
  },
  pulse_scale: (ctx) => {
    const e = ctx.world.get(ctx.id)
    if (!e) return
    const s = 1 + Math.sin(ctx.time * 3 + ctx.id) * 0.1
    e.object.scale.setScalar(s)
  },
}

export class ScriptSystem {
  private readonly attached = new Map<number, string>()

  list(): string[] {
    return Object.keys(builtins)
  }

  attach(entityId: number, name: string): boolean {
    if (!builtins[name]) return false
    this.attached.set(entityId, name)
    return true
  }

  detach(entityId: number): void {
    this.attached.delete(entityId)
  }

  clear(): void {
    this.attached.clear()
  }

  tick(dt: number, time: number, world: World, bb: ScriptContext['bb']): void {
    for (const [id, name] of this.attached) {
      if (!world.get(id)) {
        this.attached.delete(id)
        continue
      }
      builtins[name]!({ id, dt, time, world, bb })
    }
  }
}
