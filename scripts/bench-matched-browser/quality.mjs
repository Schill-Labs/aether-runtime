import assert from 'node:assert/strict'

export const qualityLimits = Object.freeze({
  foreground_rgb_mae: 2,
  foreground_channel_p95_error: 4,
  foreground_mask_mismatch: 0.002,
  minimum_foreground_fraction: 0.1,
})

export function comparePixels(a, b, width, height) {
  assert.equal(a.length, width * height * 4)
  assert.equal(b.length, a.length)
  const histogram = new Uint32Array(256)
  let foreground = 0
  let maskMismatch = 0
  let totalError = 0
  let foregroundError = 0
  let minX = width, maxX = -1, minY = height, maxY = -1
  for (let pixel = 0, i = 0; i < a.length; pixel++, i += 4) {
    const litA = Math.max(a[i], a[i + 1], a[i + 2]) > 1
    const litB = Math.max(b[i], b[i + 1], b[i + 2]) > 1
    const lit = litA || litB
    if (lit) {
      foreground++
      maskMismatch += Number(litA !== litB)
      const x = pixel % width
      const y = Math.floor(pixel / width)
      minX = Math.min(minX, x)
      maxX = Math.max(maxX, x)
      minY = Math.min(minY, y)
      maxY = Math.max(maxY, y)
    }
    for (let channel = 0; channel < 3; channel++) {
      const error = Math.abs(a[i + channel] - b[i + channel])
      totalError += error
      if (lit) {
        foregroundError += error
        histogram[error]++
      }
    }
  }

  let p95 = null
  let accumulated = 0
  for (let error = 0; foreground && error < histogram.length; error++) {
    accumulated += histogram[error]
    if (accumulated >= Math.ceil(foreground * 3 * 0.95)) {
      p95 = error
      break
    }
  }

  const count = width * height
  const metrics = {
    full_frame_rgb_mae: totalError / (count * 3),
    foreground_fraction: foreground / count,
    foreground_rgb_mae: foreground ? foregroundError / (foreground * 3) : null,
    foreground_channel_p95_error: p95,
    foreground_mask_mismatch: foreground ? maskMismatch / foreground : null,
    foreground_crop: foreground ? [minX, minY, maxX + 1, maxY + 1] : null,
  }
  return {
    ...metrics,
    passed: metrics.foreground_fraction >= qualityLimits.minimum_foreground_fraction
      && metrics.foreground_rgb_mae <= qualityLimits.foreground_rgb_mae
      && p95 <= qualityLimits.foreground_channel_p95_error
      && metrics.foreground_mask_mismatch <= qualityLimits.foreground_mask_mismatch,
  }
}
