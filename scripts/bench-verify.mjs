/**
 * Node-side smoke for undo stack + FNV world-hash helpers (no DOM).
 * Agent closed-loop verify is the sellable wedge vs editor MCP.
 */
import assert from 'node:assert/strict'

class UndoStack {
  constructor(max = 32) {
    this.stack = []
    this.max = max
  }
  push(label, snap) {
    this.stack.push({ label, snap })
    while (this.stack.length > this.max) this.stack.shift()
  }
  pop() {
    return this.stack.pop() ?? null
  }
  snapshot() {
    const top = this.stack[this.stack.length - 1]
    return { depth: this.stack.length, top: top?.label ?? null }
  }
}

function fnv(parts) {
  let h = 2166136261 >>> 0
  for (const s of parts) {
    for (let i = 0; i < s.length; i++) {
      h ^= s.charCodeAt(i)
      h = Math.imul(h, 16777619) >>> 0
    }
  }
  return h.toString(16).padStart(8, '0')
}

const undo = new UndoStack(4)
undo.push('a', { n: 1 })
undo.push('b', { n: 2 })
assert.equal(undo.snapshot().depth, 2)
assert.equal(undo.pop()?.label, 'b')
assert.equal(undo.pop()?.snap.n, 1)
assert.equal(undo.pop(), null)

const h1 = fnv(['atrium', 'dusk', '10', '0.00', '2', '1', 'orb', '0.00', '1.00', '0.00', '0.00'])
const h2 = fnv(['atrium', 'dusk', '10', '0.00', '2', '1', 'orb', '1.00', '1.00', '0.00', '0.00'])
assert.notEqual(h1, h2)

console.log(
  JSON.stringify(
    {
      undo_depth_max: 4,
      hash_sample: h1,
      hash_moves_on_pos: true,
      pass: true,
      note: 'Closed-loop verify primitives (undo + world_hash) — ship with agent tools',
    },
    null,
    2,
  ),
)
