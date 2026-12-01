import type { Input } from './Input'

/** Remappable action map — engine-grade input, not raw keycodes in gameplay. */
export type ActionName =
  | 'move_forward'
  | 'move_back'
  | 'move_left'
  | 'move_right'
  | 'jump'
  | 'sprint'
  | 'ascend'
  | 'descend'
  | 'interact'

const DEFAULTS: Record<ActionName, string[]> = {
  move_forward: ['KeyW', 'ArrowUp'],
  move_back: ['KeyS', 'ArrowDown'],
  move_left: ['KeyA', 'ArrowLeft'],
  move_right: ['KeyD', 'ArrowRight'],
  jump: ['Space'],
  sprint: ['ShiftLeft', 'ShiftRight'],
  ascend: ['Space'],
  descend: ['ControlLeft', 'KeyC'],
  interact: ['KeyE'],
}

export class ActionMap {
  private readonly binds = new Map<ActionName, string[]>()

  constructor() {
    for (const [k, v] of Object.entries(DEFAULTS) as Array<[ActionName, string[]]>) {
      this.binds.set(k, [...v])
    }
  }

  pressed(input: Input, action: ActionName): boolean {
    const keys = this.binds.get(action) ?? []
    return keys.some((k) => input.keys.has(k))
  }

  rebind(action: ActionName, keys: string[]): void {
    this.binds.set(action, keys)
  }

  snapshot(): Record<string, string[]> {
    return Object.fromEntries(this.binds)
  }
}
