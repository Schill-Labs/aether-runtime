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

/** Name-sorted layout hash — mirrors WorldHash (ids may change after undo recreate). */
function layoutHash(ents, extras) {
  const sorted = [...ents].sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id)
  const parts = [extras.scene, extras.mood, String(extras.instances), String(sorted.length)]
  for (const e of sorted) {
    parts.push(
      e.name,
      e.tags,
      e.x.toFixed(2),
      e.y.toFixed(2),
      e.z.toFixed(2),
      e.yaw.toFixed(2),
      e.scale.toFixed(2),
    )
  }
  return fnv(parts)
}

const undo = new UndoStack(4)
const worldA = [
  { id: 1, name: 'orb', tags: 'prop', x: 0, y: 1, z: 0, yaw: 0, scale: 1 },
  { id: 2, name: 'monolith', tags: 'prop', x: 2, y: 0, z: -1, yaw: 0.1, scale: 1 },
]
undo.push('a', { ents: structuredClone(worldA) })
const hBefore = layoutHash(worldA, { scene: 'atrium', mood: 'dusk', instances: 10 })

worldA[0].x = 1
const hMoved = layoutHash(worldA, { scene: 'atrium', mood: 'dusk', instances: 10 })
assert.notEqual(hBefore, hMoved)

const snap = undo.pop()
assert.equal(snap?.label, 'a')
const restored = snap.snap.ents
// Recreate with new ids — hash must still match pre-move layout.
restored[0].id = 99
restored[1].id = 100
const hRestored = layoutHash(restored, { scene: 'atrium', mood: 'dusk', instances: 10 })
assert.equal(hBefore, hRestored)
assert.equal(undo.pop(), null)

const hStable = layoutHash(
  [
    { id: 7, name: 'a', tags: '', x: 0, y: 0, z: 0, yaw: 0, scale: 1 },
    { id: 3, name: 'b', tags: '', x: 1, y: 0, z: 0, yaw: 0, scale: 1 },
  ],
  { scene: 's', mood: 'm', instances: 0 },
)
const hStable2 = layoutHash(
  [
    { id: 1, name: 'b', tags: '', x: 1, y: 0, z: 0, yaw: 0, scale: 1 },
    { id: 2, name: 'a', tags: '', x: 0, y: 0, z: 0, yaw: 0, scale: 1 },
  ],
  { scene: 's', mood: 'm', instances: 0 },
)
assert.equal(hStable, hStable2)

console.log(
  JSON.stringify(
    {
      undo_depth_max: 4,
      hash_sample: hBefore,
      hash_moves_on_pos: true,
      hash_stable_across_id_remap: true,
      hash_name_sorted: true,
      pass: true,
      note: 'Closed-loop verify: undo + name-sorted world_hash — ship with agent tools',
    },
    null,
    2,
  ),
)
