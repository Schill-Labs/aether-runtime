import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises'
import { cpus, platform, release } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright-core'
import { build, preview } from 'vite'
import { camera, fixture, fixtureName, viewport } from './fixture.mjs'

const playcanvasVersion = '2.24.3'
const directory = process.argv[2]
const flags = process.argv.slice(3)
assert(directory && flags.every((flag) => ['--build-only', '--headed'].includes(flag)),
  'Usage: node scripts/bench-matched-browser/run.mjs <output directory> [--build-only] [--headed]')
const output = resolve(directory)
const root = fileURLToPath(new URL('.', import.meta.url))
const buildDir = resolve(output, 'build')
const headed = flags.includes('--headed')
const frames = 180
const warmup = 30
const repeats = 3
const captureFrames = [0, 45, 135]
const encode = (value) => JSON.stringify(value, null, 2) + '\n'
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex')
const fileHash = async (path) => hash(await readFile(path))
const playcanvasPackage = JSON.parse(await readFile(new URL('../../node_modules/playcanvas/package.json', import.meta.url), 'utf8'))
assert.equal(playcanvasPackage.version, playcanvasVersion, 'Install the documented PlayCanvas release')
const fixtureBytes = encode(fixture())
const fixtureSha = hash(fixtureBytes)

await mkdir(output, { recursive: true })
await build({ root, configFile: false, publicDir: false, build: { outDir: buildDir, emptyOutDir: true } })
await writeFile(join(buildDir, fixtureName), fixtureBytes)
await writeFile(join(output, fixtureName), fixtureBytes)
if (flags.includes('--build-only')) {
  console.log(JSON.stringify({ build: buildDir, fixture_sha256: fixtureSha }))
  process.exit(0)
}

const server = await preview({
  root, configFile: false, publicDir: false,
  build: { outDir: buildDir },
  preview: { host: '127.0.0.1', port: 0 },
})
const url = 'http://127.0.0.1:' + server.httpServer.address().port + '/'
let browser
try {
  browser = await chromium.launch({ channel: 'chrome', headless: !headed })
  const cdp = await browser.newBrowserCDPSession()
  const system = await cdp.send('SystemInfo.getInfo')
  await cdp.detach()
  const buildAssets = await readdir(join(buildDir, 'assets'))
  const report = {
    harness_revision: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
    build_hashes: Object.fromEntries(await Promise.all(['index.html', ...buildAssets.map((file) => 'assets/' + file)]
      .map(async (file) => [file, await fileHash(join(buildDir, file))]))),
    fixture: { path: fixtureName, sha256: fixtureSha, camera, capture_frames: captureFrames },
    host: { os: platform() + ' ' + release(), cpu: cpus()[0].model, browser: browser.version(), headed, gpu: system.gpu.devices },
    viewport,
    device_scale_factor: 1,
    options: {
      webgl: 2, output: 'sRGB', tone_mapping: 'linear', aa: false, shadows: false,
      ibl: false, post_processing: false, background: 'black',
    },
    warmup_frames: warmup,
    measured_frames: frames,
    repeats,
    run_note: process.env.AETHER_BENCH_RUN_NOTE ?? null,
    scenarios: [],
  }
  for (let i = 0; i < repeats; i++) {
    for (const engine of i % 2 === 0 ? ['aether', 'playcanvas'] : ['playcanvas', 'aether']) {
      const context = await browser.newContext({ viewport, deviceScaleFactor: 1 })
      try {
        await context.route('**/*', (route) => {
          const target = route.request().url()
          return target.startsWith(url) || /^(data|blob):/.test(target) ? route.continue() : route.abort()
        })
        const page = await context.newPage()
        const errors = []
        page.on('pageerror', (error) => errors.push(error.message))
        await page.goto(url, { waitUntil: 'domcontentloaded' })
        await page.waitForFunction(() => typeof window.createMatchedRenderer === 'function')
        const metadata = await page.evaluate((engine) => window.createMatchedRenderer(engine), engine)
        assert.deepEqual([metadata.width, metadata.height], [viewport.width, viewport.height])
        assert.match(metadata.webgl, /WebGL 2/)
        assert(metadata.renderer, 'WebGL adapter identification is required')
        assert.doesNotMatch(metadata.renderer, /swiftshader|software|llvmpipe/i, 'A hardware adapter is required')
        const previous = report.scenarios[0]?.metadata
        if (previous) {
          assert.equal(metadata.renderer, previous.renderer, 'Renderer adapter changed between runs')
          assert.deepEqual(metadata.context_attributes, previous.context_attributes, 'WebGL context attributes differ')
        }
        assert.equal(metadata.context_attributes.antialias, false)
        assert.equal(metadata.context_attributes.stencil, false)
        const timing = await page.evaluate((options) => window.runMatchedFrames(options), { frames, warmup })
        assert.equal(timing.raf_interval_ms.length, frames)
        assert.equal(timing.cpu_submit_ms.length, frames)
        const captures = []
        for (const frame of captureFrames) {
          const result = await page.evaluate(({ frame, frames }) => window.captureMatchedFrame(frame, frames), { frame, frames })
          assert(result.draw_calls > 0 && result.triangles > 0, 'Frame did not contain fixture draws')
          assert(result.non_black_pixels > viewport.width * viewport.height / 10, 'Fixture capture lacks lit geometry')
          const expected = report.scenarios[0]?.captures.find((capture) => capture.frame === frame)
          if (expected) {
            assert.equal(result.draw_calls, expected.draw_calls, 'Fixture draw counts differ')
            assert.equal(result.triangles, expected.triangles, 'Fixture triangle counts differ')
          }
          const path = engine + '-r' + (i + 1) + '-f' + frame + '.png'
          const data = Buffer.from(result.png, 'base64')
          assert.equal(data.readUInt32BE(16), viewport.width)
          assert.equal(data.readUInt32BE(20), viewport.height)
          await writeFile(join(output, path), data)
          captures.push({
            frame, path, sha256: hash(data), non_black_pixels: result.non_black_pixels,
            draw_calls: result.draw_calls, triangles: result.triangles,
          })
        }
        assert.deepEqual(errors, [], engine + ' browser errors')
        const result = { engine, repeat: i + 1, metadata, timing, captures }
        report.scenarios.push(result)
        console.log(JSON.stringify({ engine, repeat: i + 1, timer: timing.gpu_timer_status, first_capture: captures[0] }))
      } finally {
        await context.close()
      }
    }
  }
  const stats = (values) => {
    if (!values.length) return null
    const sorted = values.slice().sort((a, b) => a - b)
    const pick = (p) => sorted[Math.ceil(sorted.length * p) - 1]
    return { samples: values.length, p50: pick(0.5), p95: pick(0.95), p99: pick(0.99) }
  }
  report.summary = Object.fromEntries(['aether', 'playcanvas'].map((engine) => {
    const runs = report.scenarios.filter((row) => row.engine === engine)
    const merge = (metric) => runs.flatMap((row) => row.timing[metric])
    return [engine, {
      raf_interval_ms: stats(merge('raf_interval_ms')),
      cpu_submit_ms: stats(merge('cpu_submit_ms')),
      gpu_ms: runs.every((row) => row.timing.gpu_timer_status === 'complete') ? stats(merge('gpu_ms')) : null,
    }]
  }))
  await writeFile(join(output, 'report.json'), encode(report))
  console.log(JSON.stringify(report.summary))
} finally {
  await browser?.close()
  await new Promise((done) => server.httpServer.close(done))
}
