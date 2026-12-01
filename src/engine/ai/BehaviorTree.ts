/** Minimal behavior tree for agent-driven NPC logic. */

export type BtStatus = 'success' | 'failure' | 'running'

export type BtNode =
  | { type: 'sequence'; children: BtNode[] }
  | { type: 'selector'; children: BtNode[] }
  | { type: 'wait'; seconds: number }
  | { type: 'set'; key: string; value: unknown }
  | { type: 'goto'; x: number; z: number }
  | { type: 'idle' }

type Runtime = {
  entityId: number
  root: BtNode
  /** Index into current sequence/selector child. */
  index: number
  waitUntil: number
  loop: boolean
}

/** Tick simple trees; goto writes target xz onto blackboard for PathFollower consumers. */
export class BehaviorForest {
  private readonly trees = new Map<number, Runtime>()

  attach(entityId: number, root: BtNode, loop = true): void {
    this.trees.set(entityId, { entityId, root, index: 0, waitUntil: 0, loop })
  }

  clear(entityId?: number): void {
    if (entityId == null) this.trees.clear()
    else this.trees.delete(entityId)
  }

  tick(now: number, blackboard: Map<string, unknown>): void {
    for (const rt of this.trees.values()) {
      const status = this.tickNode(rt.root, rt, now, blackboard)
      if (status !== 'running') {
        rt.index = 0
        rt.waitUntil = 0
        if (!rt.loop && status === 'success') this.trees.delete(rt.entityId)
      }
    }
  }

  active(): number {
    return this.trees.size
  }

  private tickNode(
    node: BtNode,
    rt: Runtime,
    now: number,
    board: Map<string, unknown>,
  ): BtStatus {
    switch (node.type) {
      case 'sequence': {
        while (rt.index < node.children.length) {
          const child = node.children[rt.index]!
          const s = this.tickLeafOrNested(child, rt, now, board)
          if (s === 'running') return 'running'
          if (s === 'failure') {
            rt.index = 0
            return 'failure'
          }
          rt.index++
          rt.waitUntil = 0
        }
        return 'success'
      }
      case 'selector': {
        while (rt.index < node.children.length) {
          const child = node.children[rt.index]!
          const s = this.tickLeafOrNested(child, rt, now, board)
          if (s === 'running') return 'running'
          if (s === 'success') {
            rt.index = 0
            return 'success'
          }
          rt.index++
          rt.waitUntil = 0
        }
        return 'failure'
      }
      default:
        return this.tickLeafOrNested(node, rt, now, board)
    }
  }

  private tickLeafOrNested(
    node: BtNode,
    rt: Runtime,
    now: number,
    board: Map<string, unknown>,
  ): BtStatus {
    if (node.type === 'sequence' || node.type === 'selector') {
      // Nested composites reset their own index via a fresh eval — keep flat for v0.
      return this.tickNode(node, rt, now, board)
    }
    switch (node.type) {
      case 'wait': {
        if (rt.waitUntil === 0) rt.waitUntil = now + node.seconds
        if (now < rt.waitUntil) return 'running'
        rt.waitUntil = 0
        return 'success'
      }
      case 'set':
        board.set(node.key, node.value)
        return 'success'
      case 'goto':
        board.set(`bt_goto_${rt.entityId}`, { x: node.x, z: node.z })
        return 'success'
      case 'idle':
        return 'success'
    }
  }
}

/** Built-in patrol tree: goto A → wait → goto B → wait (loops by default). */
export function patrolTree(
  ax: number,
  az: number,
  bx: number,
  bz: number,
  wait = 1,
): BtNode {
  return {
    type: 'sequence',
    children: [
      { type: 'goto', x: ax, z: az },
      { type: 'wait', seconds: wait },
      { type: 'goto', x: bx, z: bz },
      { type: 'wait', seconds: wait },
    ],
  }
}
