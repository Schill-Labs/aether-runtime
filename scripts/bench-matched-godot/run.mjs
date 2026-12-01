import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises'
import { platform, release } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { camera, cameraPosition, fixtureName, viewport } from '../bench-matched-browser/fixture.mjs'
import { comparePixels, qualityLimits } from '../bench-matched-browser/quality.mjs'

const [executable, referenceDir, outputDir, ...flags] = process.argv.slice(2)
assert(executable && referenceDir && outputDir
  && flags.every((flag) => /^--(?:inspect-only|quality-only|light-energy=[\d.]+)$/.test(flag)),
'Usage: node scripts/bench-matched-godot/run.mjs <Godot console> <qualified browser output> <output> [--inspect-only | --quality-only] [--light-energy=<value>]')
const mode = flags.includes('--inspect-only') ? 'inspect' : flags.includes('--quality-only') ? 'quality' : 'full'
const referenceRoot = resolve(referenceDir)
const output = resolve(outputDir)
const project = join(output, 'project')
const here = fileURLToPath(new URL('.', import.meta.url))
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex')
const readJson = async (path) => JSON.parse(await readFile(path, 'utf8'))
const writeJson = (path, data) => writeFile(path, JSON.stringify(data, null, 2) + '\n')
const sourceBytes = await readFile(join(referenceRoot, 'report.json'))
const source = JSON.parse(sourceBytes.toString('utf8'))
assert.equal(source.quality.passed, true, 'The browser reference must have passed its quality gate')
assert.deepEqual(source.viewport, viewport)
assert.deepEqual(source.fixture.camera, camera)
assert.equal(source.fixture.path, fixtureName)
const asset = await readFile(join(referenceRoot, fixtureName))
assert.equal(hash(asset), source.fixture.sha256, 'Browser fixture transfer hash differs')
const authoredEnergy = JSON.parse(asset.toString('utf8')).extensions.KHR_lights_punctual.lights[0].intensity
const energyFlag = flags.find((flag) => flag.startsWith('--light-energy='))
// Godot's Forward+ light storage multiplies non-physical directional energy by pi.
const lightEnergy = energyFlag ? Number(energyFlag.split('=')[1]) : authoredEnergy / Math.PI
assert(Number.isFinite(lightEnergy) && lightEnergy > 0)

await mkdir(project, { recursive: true })
await Promise.all(['project.godot', 'capture.gd'].map((file) => copyFile(join(here, file), join(project, file))))
const fixture = join(output, fixtureName)
await writeFile(fixture, asset)

const views = []
for (const { frame, aether } of source.quality.views) {
  assert.equal(basename(aether.path), aether.path)
  const referencePng = join(referenceRoot, aether.path)
  assert.equal(hash(await readFile(referencePng)), aether.sha256)
  views.push({
    frame,
    eye: cameraPosition(frame, source.measured_frames),
    reference_png: referencePng,
    reference_sha256: aether.sha256,
    reference_rgba: join(output, 'browser-f' + frame + '.rgba'),
    native_rgba: join(output, 'godot-f' + frame + '.rgba'),
    native_png: join(output, 'godot-f' + frame + '.png'),
  })
}
assert.equal(views.length, 3)
const baseJob = {
  fixture, camera, width: viewport.width, height: viewport.height, views,
  light_energy: lightEnergy,
}
async function execute(stage, suffix = '', extra = {}) {
  const stem = stage + suffix
  const input = join(output, stem + '-job.json')
  const result = join(output, stem + '-godot.json')
  await writeJson(input, { ...baseJob, ...extra, stage, result })
  const renderer = stage === 'inspect'
    ? ['--headless', '--rendering-driver', 'dummy']
    : ['--rendering-method', 'forward_plus', '--rendering-driver', 'vulkan', '--disable-vsync']
  const launched = spawnSync(resolve(executable), [
    '--path', project, '--log-file', join(output, stem + '-engine.log'),
    '--audio-driver', 'Dummy', ...renderer, '--script', 'res://capture.gd', '--', input,
  ], { encoding: 'utf8', timeout: 60_000, maxBuffer: 4 * 1024 * 1024 })
  await writeFile(join(output, stem + '.log'), (launched.stdout ?? '') + (launched.stderr ?? ''))
  if (launched.error) throw launched.error
  assert.equal(launched.status, 0, (launched.stdout ?? '') + (launched.stderr ?? ''))
  const info = await readJson(result)
  assert.match(info.engine.string, /^4\.7\.2[.\-]stable/)
  assert.equal(info.fixture_meshes, 101)
  assert.equal(Object.keys(info.materials).length, 5)
  if (stage !== 'inspect') {
    assert.equal(info.rendering_method, 'forward_plus')
    assert.equal(info.rendering_driver, 'vulkan')
    assert(info.adapter)
    assert.doesNotMatch(info.adapter, /llvmpipe|swiftshader|lavapipe|software|microsoft basic/i)
  }
  return info
}
function statistics(values) {
  assert(values.every((value) => Number.isFinite(value) && value >= 0))
  const sorted = values.slice().sort((a, b) => a - b)
  const at = (p) => sorted[Math.ceil(sorted.length * p) - 1]
  return { samples: values.length, p50: at(0.5), p95: at(0.95), p99: at(0.99) }
}

const report = {
  harness_revision: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  host: platform() + ' ' + release(),
  browser_reference_sha256: hash(sourceBytes),
  fixture_sha256: source.fixture.sha256,
  viewport,
  authored_light_energy: authoredEnergy,
  light_energy: lightEnergy,
  run_note: process.env.AETHER_BENCH_RUN_NOTE ?? null,
}
if (mode === 'inspect') {
  report.inspect = await execute('inspect')
  await writeJson(join(output, 'report.json'), report)
  console.log(JSON.stringify(report.inspect))
} else {
  report.native = await execute('quality')
  report.quality = { limits: qualityLimits, views: [] }
  for (const view of views) {
    const [browserPixels, nativePixels, png] = await Promise.all([
      readFile(view.reference_rgba), readFile(view.native_rgba), readFile(view.native_png),
    ])
    const metrics = comparePixels(browserPixels, nativePixels, viewport.width, viewport.height)
    report.quality.views.push({
      frame: view.frame, native_capture: basename(view.native_png), native_sha256: hash(png),
      reference_sha256: view.reference_sha256, ...metrics,
    })
    console.log(JSON.stringify({ frame: view.frame, ...metrics }))
  }
  report.quality.passed = report.quality.views.every((view) => view.passed)
  await writeJson(join(output, 'report.json'), report)
  assert(report.quality.passed, 'Image quality gate failed. Timing has not started.')
  if (mode === 'full') {
    const frames = 240
    const warmup = 60
    const positions = Array.from({ length: frames + warmup }, (_, i) => cameraPosition(i - warmup, frames))
    report.timing = { frames, warmup, repeats: [] }
    for (let repeat = 1; repeat <= 3; repeat++) {
      const data = await execute('timing', '-' + repeat, { positions, warmup })
      assert.equal(data.adapter, report.native.adapter)
      for (const key of ['gpu_ms', 'render_cpu_ms', 'draw_interval_ms']) assert.equal(data[key].length, frames)
      assert(data.gpu_ms.every((value) => value > 0), 'Godot GPU timer returned invalid samples')
      report.timing.repeats.push(data)
    }
    report.timing.summary = Object.fromEntries(['gpu_ms', 'render_cpu_ms', 'draw_interval_ms'].map(
      (metric) => [metric, statistics(report.timing.repeats.flatMap((sample) => sample[metric]))],
    ))
    await writeJson(join(output, 'report.json'), report)
    console.log(JSON.stringify(report.timing.summary))
  }
}
