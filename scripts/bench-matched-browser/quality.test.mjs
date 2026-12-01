import assert from 'node:assert/strict'
import test from 'node:test'
import { comparePixels } from './quality.mjs'

function pixels(...levels) {
  return Buffer.from(levels.flatMap((level) => [level, level, level, 255]))
}

test('matching lit captures pass with a foreground crop', () => {
  const frame = pixels(0, 40, 0, 180)
  assert.deepEqual(comparePixels(frame, frame, 2, 2), {
    full_frame_rgb_mae: 0,
    foreground_fraction: 0.5,
    foreground_rgb_mae: 0,
    foreground_channel_p95_error: 0,
    foreground_mask_mismatch: 0,
    foreground_crop: [1, 0, 2, 2],
    passed: true,
  })
})

test('black frames, a small global but large foreground error, and displaced silhouettes fail', () => {
  assert.equal(comparePixels(pixels(0), pixels(0), 1, 1).passed, false)
  const changed = comparePixels(pixels(0, 40, 0, 0), pixels(0, 46, 0, 0), 2, 2)
  assert.equal(changed.full_frame_rgb_mae, 1.5)
  assert.equal(changed.foreground_rgb_mae, 6)
  assert.equal(changed.foreground_channel_p95_error, 6)
  assert.equal(changed.passed, false)
  const displaced = comparePixels(pixels(100, 0), pixels(0, 100), 2, 1)
  assert.equal(displaced.foreground_mask_mismatch, 1)
  assert.equal(displaced.passed, false)
})
