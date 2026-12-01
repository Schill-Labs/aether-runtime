import assert from 'node:assert/strict'
import { pollGamepad } from '../src/engine/core/GamepadInput.ts'

const pad = {
  connected: true,
  mapping: 'standard',
  axes: [0.1, -0.1, 0, 0],
  buttons: Array.from({ length: 16 }, () => ({ pressed: false })),
}
const document = { hidden: false, hasFocus: () => true, activeElement: null }
let getGamepads = () => [null, { ...pad, mapping: '' }, pad]
globalThis.document = document
Object.defineProperty(globalThis, 'navigator', { value: { getGamepads: () => getGamepads() } })

const centered = pollGamepad()
assert.equal(centered.strafe, 0)
assert.ok(centered.forward === 0)

pad.axes = [0, -0.6, 0.6, 0]
pad.buttons[0].pressed = true
pad.buttons[10].pressed = true
const moving = pollGamepad()
assert.ok(Math.abs(moving.forward - 0.5) < 1e-6)
assert.ok(Math.abs(moving.lookX - 0.5) < 1e-6)
assert.equal(moving.jump, true)
assert.equal(moving.sprint, true)

pad.buttons[15].pressed = true
assert.equal(pollGamepad().strafe, 1)

pad.connected = false
assert.equal(pollGamepad(), undefined)
pad.connected = true
document.hasFocus = () => false
assert.equal(pollGamepad(), undefined)
document.hasFocus = () => true
getGamepads = () => { throw new DOMException('Gamepad is blocked', 'SecurityError') }
assert.equal(pollGamepad(), undefined)

console.log('Standard gamepad deadzone, analog mapping, buttons, disconnect, and permissions checks passed.')
