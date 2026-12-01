import assert from 'node:assert/strict'
import { spawnSync, execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { basename, join, resolve } from 'node:path'
import { camera, cameraPosition, fixtureName, viewport } from '../bench-matched-browser/fixture.mjs'
import { comparePixels, qualityLimits } from '../bench-matched-browser/quality.mjs'

const [executable, referenceDir, outputDir, ...flags] = process.argv.slice(2)
assert(executable && referenceDir && outputDir
  && flags.every((flag) => /^--(?:quality-only|light-intensity=[\d.]+)$/.test(flag)),
'Usage: node scripts/bench-matched-bevy/run.mjs <exe> <qualified-browser-output> <output> [--quality-only] [--light-intensity=<value>]')
const root = resolve(referenceDir)
const output = resolve(outputDir)
const assets = join(output, 'assets')
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex')
const writeJson = (path, data) => writeFile(path, JSON.stringify(data, null, 2) + '\n')
const referenceBytes = await readFile(join(root, 'report.json'))
const reference = JSON.parse(referenceBytes.toString('utf8'))
assert.equal(reference.quality.passed, true)
assert.deepEqual(reference.viewport, viewport)
assert.deepEqual(reference.fixture.camera, camera)
assert.equal(reference.fixture.path, fixtureName)
const fixture = await readFile(join(root, fixtureName))
assert.equal(hash(fixture), reference.fixture.sha256)
const authored = JSON.parse(fixture.toString('utf8')).extensions.KHR_lights_punctual.lights[0].intensity
const intensity = flags.find((flag) => flag.startsWith('--light-intensity='))
const lightIntensity = intensity ? Number(intensity.split('=')[1]) : authored
assert(Number.isFinite(lightIntensity) && lightIntensity > 0)
await mkdir(assets, { recursive: true })
await writeFile(join(assets, fixtureName), fixture)

const views = []
for (const { frame, aether } of reference.quality.views) {
  assert.equal(basename(aether.path), aether.path)
  const path = join(root, aether.path)
  assert.equal(hash(await readFile(path)), aether.sha256)
  views.push({
    frame, eye: cameraPosition(frame, reference.measured_frames),
    reference: path, reference_sha256: aether.sha256,
  })
}
assert.equal(views.length, 3)
const base = { assets, fixture: fixtureName, camera, ...viewport, views, light_intensity: lightIntensity }

async function run(mode, stage, extra = {}) {
  const stageOutput = join(output, stage)
  await mkdir(stageOutput, { recursive: true })
  const input = join(stageOutput, 'job.json')
  await writeJson(input, { ...base, ...extra, mode, output: stageOutput })
  const child = spawnSync(resolve(executable), [input], {
    encoding: 'utf8', timeout: 120_000, maxBuffer: 8 * 1024 * 1024,
  })
  const log = (child.stdout ?? '') + (child.stderr ?? '')
  await writeFile(join(stageOutput, 'engine.log'), log)
  if (child.error) throw child.error
  assert.equal(child.status, 0, log)
  const result = JSON.parse(await readFile(join(stageOutput, 'bevy.json'), 'utf8'))
  assert.equal(result.adapter?.backend, 'Vulkan', log)
  assert.doesNotMatch(result.adapter.name, /software|llvmpipe|lavapipe|swiftshader/i)
  return result
}
function stats(values) {
  assert(values.every((value) => Number.isFinite(value) && value >= 0))
  const sorted = values.slice().sort((a, b) => a - b)
  const pick = (p) => sorted[Math.ceil(sorted.length * p) - 1]
  return { samples: values.length, p50: pick(.5), p95: pick(.95), p99: pick(.99) }
}

const report = {
  harness_revision: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  browser_reference_sha256: hash(referenceBytes), fixture_sha256: hash(fixture),
  viewport, authored_light_intensity: authored, light_intensity: lightIntensity,
  run_note: process.env.AETHER_BENCH_RUN_NOTE ?? null,
}
report.native = await run('quality', 'quality')
report.quality = { limits: qualityLimits, views: [] }
for (const view of views) {
  const [a, b, capture] = await Promise.all([
    readFile(join(output, 'quality', 'browser-f' + view.frame + '.rgba')),
    readFile(join(output, 'quality', 'bevy-f' + view.frame + '.rgba')),
    readFile(join(output, 'quality', 'bevy-f' + view.frame + '.png')),
  ])
  const metrics = comparePixels(a, b, viewport.width, viewport.height)
  report.quality.views.push({
    frame: view.frame, reference_sha256: view.reference_sha256,
    native_sha256: hash(capture), ...metrics,
  })
  console.log(JSON.stringify({ frame: view.frame, ...metrics }))
}
report.quality.passed = report.quality.views.every((view) => view.passed)
await writeJson(join(output, 'report.json'), report)
assert(report.quality.passed, 'Image quality gate failed; timing has not started')
if (!flags.includes('--quality-only')) {
  const frames = 240
  const positions = Array.from({ length: frames }, (_, i) => cameraPosition(i, frames))
  report.timing = { frames, warmup: 60, scope: 'Bevy main opaque 3D pass', repeats: [] }
  for (let i = 1; i <= 3; i++) {
    const result = await run('timing', 'timing-' + i, { positions })
    assert.equal(result.adapter.name, report.native.adapter.name)
    assert.equal(result.gpu_ms.length, frames)
    assert.equal(result.render_cpu_ms.length, frames)
    report.timing.repeats.push(result)
  }
  report.timing.summary = Object.fromEntries(['gpu_ms', 'render_cpu_ms'].map(
    (metric) => [metric, stats(report.timing.repeats.flatMap((row) => row[metric]))],
  ))
  await writeJson(join(output, 'report.json'), report)
  console.log(JSON.stringify(report.timing.summary))
}
