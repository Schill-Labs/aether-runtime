import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { platform, release } from 'node:os'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { preview } from 'vite'

const args = process.argv.slice(2)
const studio = args.at(-1) === '--studio'
const sponza = args.at(-1) === '--sponza'
if (studio || sponza) args.pop()
const [outputDir, buildDir = sponza ? 'target/sponza-preview' : 'dist'] = args
assert(args.length <= 2, 'Unexpected benchmark arguments')
assert(outputDir, 'Usage: npm run bench:browser -- <output directory> [built Vite directory] [--studio|--sponza]')
const frames = 120
const warmup = 30
const defaultViewport = { width: 1280, height: 720 }
const sponzaScene = sponza ? await readFile(resolve(buildDir, 'scenes/sponza.json'), 'utf8') : null
const traversal = sponzaScene ? JSON.parse(sponzaScene).traversal : null
const cases = sponza
  ? [{ scene: 'sponza', viewport: { width: 1920, height: 1080 }, deviceScaleFactor: 1, tiers: ['balanced'] }]
  : studio
  ? [720, 1080, 1440, 2160].map(height => ({
      scene: 'photoreal_studio', viewport: { width: height * 16 / 9, height }, deviceScaleFactor: 1, tiers: ['authored'],
    }))
  : ['atrium', 'orb-rush'].map(scene => ({
      scene, viewport: defaultViewport, deviceScaleFactor: 2, tiers: ['balanced', 'ultra'],
    }))
const output = resolve(outputDir)
await mkdir(output, { recursive: true })
const server = await preview({
  build: { outDir: resolve(buildDir) },
  preview: { host: '127.0.0.1', port: 0 },
})
const url = `http://127.0.0.1:${server.httpServer.address().port}/`
const headed = process.env.AETHER_BENCH_HEADED === '1'
let browser
try {
  browser = await chromium.launch({ channel: 'chrome', headless: !headed })
  if (sponza) {
    const startup = await browser.newPage({ viewport: defaultViewport, deviceScaleFactor: 1 })
    await startup.goto(url)
    await startup.waitForFunction(() => Boolean(window.aether))
    await startup.close()
  }
  const report = {
    harness_revision: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
    harness_sha256: createHash('sha256').update(await readFile(new URL(import.meta.url))).digest('hex'),
    build_dir: resolve(buildDir),
    build_index_sha256: createHash('sha256').update(await readFile(resolve(buildDir, 'index.html'))).digest('hex'),
    os: `${platform()} ${release()}`,
    browser: browser.version(),
    headed,
    ...(!studio && !sponza && { viewport: defaultViewport, device_scale_factor: 2 }),
    ...(sponza && {
      preflight_context: true,
      scene_sha256: createHash('sha256').update(sponzaScene).digest('hex'),
      asset_manifest_sha256: createHash('sha256').update(await readFile(resolve(buildDir, 'scenes/sponza/khronos-sponza-assets.json'))).digest('hex'),
      camera_traversal: traversal,
    }),
    warmup_frames: warmup,
    measured_frames: frames,
    scenarios: [],
  }

  for (const { scene, viewport, deviceScaleFactor, tiers } of cases) {
    for (const tier of tiers) {
      const context = await browser.newContext({ viewport, deviceScaleFactor })
      try {
        await context.route('**/*', (route) => {
          if (route.request().url().startsWith(url)) return route.continue()
          return route.abort()
        })
        const page = await context.newPage()
        const errors = []
        page.on('pageerror', (error) => errors.push(error.message))
        await page.addInitScript(() => {
          window.addEventListener('aether:ready', () => {
            const timing = { ready_ms: performance.now(), first_draw_ms: null }
            window.aetherBenchStartup = timing
            const firstDraw = () => {
              if (window.aether.renderer.drawCalls > 0) timing.first_draw_ms = performance.now()
              else requestAnimationFrame(firstDraw)
            }
            requestAnimationFrame(firstDraw)
          }, { once: true })
        })
        await page.goto(url, { waitUntil: 'domcontentloaded' })
        await page.waitForFunction(() => window.aetherBenchStartup?.first_draw_ms != null)
        await page.waitForFunction(() => window.aether.call('ping').data.scene === 'atrium')
        const result = await page.evaluate(async ({ scene, tier, frames, warmup, traversal }) => {
          const game = window.aether
          async function call(tool, args) {
            const start = performance.now()
            const result = await game.call(tool, args)
            if (!result.ok) throw new Error(`${tool}: ${result.error}`)
            return { data: result.data, ms: performance.now() - start }
          }

          const startup = window.aetherBenchStartup
          const loadStart = performance.now()
          const loaded = scene === 'orb-rush'
            ? await call('boot_playable', { goal: 'orb rush' })
            : await call('load_scene', { name: scene })
          let firstStudioFrame = null
          if (tier === 'authored') {
            const renderer = game.renderer
            const original = renderer.render
            firstStudioFrame = await new Promise((resolve, reject) => {
              const timeout = setTimeout(() => {
                renderer.render = original
                reject(new Error('First studio draw timed out'))
              }, 30_000)
              renderer.render = function (time) {
                renderer.render = original
                clearTimeout(timeout)
                try {
                  original.call(this, time)
                  const submitted = performance.now() - loadStart
                  const gl = this.renderer.getContext()
                  gl.finish()
                  if (gl.isContextLost()) throw new Error('Context lost during first studio draw')
                  resolve({ submit_ms: submitted, gpu_complete_ms: performance.now() - loadStart })
                } catch (error) { reject(error) }
              }
            })
          }
          const observed = await call('observe', {})
          const expectedScene = scene === 'orb-rush' ? 'agent_demo' : scene
          if (observed.data.scene !== expectedScene) throw new Error(`Expected scene ${expectedScene}`)
          if (tier === 'authored') {
            if (!game.scene.environment || !game.world.tagged('gltf').length) throw new Error('Missing studio model or HDR environment')
          } else {
            await call('set_quality', { tier })
          }
          const renderer = game.renderer
          const webgl = renderer.renderer.getContext()
          const adapter = webgl.getExtension('WEBGL_debug_renderer_info')
          const gpu = adapter ? webgl.getParameter(adapter.UNMASKED_RENDERER_WEBGL) : null
          const timer = webgl.getExtension('EXT_disjoint_timer_query_webgl2')
          const pending = []
          const gpuMs = []
          let disjoint = false
          const collectGpu = () => {
            if (!timer || !pending.length) return
            disjoint ||= webgl.getParameter(timer.GPU_DISJOINT_EXT)
            while (pending.length && webgl.getQueryParameter(pending[0], webgl.QUERY_RESULT_AVAILABLE)) {
              const query = pending.shift()
              gpuMs.push(webgl.getQueryParameter(query, webgl.QUERY_RESULT) / 1e6)
              webgl.deleteQuery(query)
            }
          }
          const frameMs = []
          const renderCpuMs = []
          const renderedTriangles = []
          const renderedDraws = []
          let modelStats
          if (traversal) {
            const model = game.world.tagged('gltf')[0]?.object
            if (!model) throw new Error('Missing Sponza glTF')
            const materials = new Set()
            modelStats = { primitives: 0, triangles: 0, tangent_primitives: 0 }
            model.traverse((object) => {
              if (!object.isMesh) return
              const geometry = object.geometry
              modelStats.primitives++
              modelStats.triangles += (geometry.index?.count ?? geometry.attributes.position.count) / 3
              modelStats.tangent_primitives += Number(Boolean(geometry.attributes.tangent))
              materials.add(object.material)
            })
            Object.assign(modelStats, {
              materials: materials.size,
              alpha_masked_materials: [...materials].filter(m => m.alphaTest > 0).length,
              base_color_maps: [...materials].filter(m => m.map).length,
              normal_maps: [...materials].filter(m => m.normalMap).length,
              metallic_roughness_maps: [...materials].filter(m => m.metalnessMap && m.roughnessMap).length,
            })
            window.aetherTraversalPose = ({ eye, aim }) => {
              const dx = eye[0] - aim[0]
              const dz = eye[2] - aim[2]
              game.fly.position.set(...eye)
              game.fly.yaw = Math.atan2(dx, dz)
              game.fly.pitch = Math.atan2(aim[1] - eye[1], Math.hypot(dx, dz))
              game.fly.camera.position.set(...eye)
              game.fly.camera.lookAt(...aim)
            }
            window.aetherTraversalPose(traversal[0])
          }
          const render = renderer.render
          let previous = performance.now()
          let count = 0
          try {
            await new Promise((done, fail) => {
              const timeout = setTimeout(() => fail(new Error('Frame sampling timed out')), 60_000)
              renderer.render = function (time) {
                const measuring = ++count > warmup
                if (traversal && measuring) {
                  const position = Math.min(1, (count - warmup - 1) / (frames - 1)) * (traversal.length - 1)
                  const segment = Math.min(Math.floor(position), traversal.length - 2)
                  const t = position - segment
                  const startPose = traversal[segment]
                  const endPose = traversal[segment + 1]
                  const interpolate = (a, b) => a.map((value, axis) => value + (b[axis] - value) * t)
                  window.aetherTraversalPose({
                    eye: interpolate(startPose.eye, endPose.eye),
                    aim: interpolate(startPose.aim, endPose.aim),
                  })
                }
                collectGpu()
                const query = measuring && timer && pending.length < 12 ? webgl.createQuery() : null
                if (query) webgl.beginQuery(timer.TIME_ELAPSED_EXT, query)
                const start = performance.now()
                try {
                  render.call(this, time)
                  if (measuring) {
                    frameMs.push(start - previous)
                    renderCpuMs.push(performance.now() - start)
                    if (traversal) {
                      const { triangles, calls } = renderer.renderer.info.render
                      renderedTriangles.push(triangles)
                      renderedDraws.push(calls)
                    }
                  }
                } finally {
                  if (query) {
                    webgl.endQuery(timer.TIME_ELAPSED_EXT)
                    pending.push(query)
                  }
                }
                previous = start
                if (frameMs.length === frames) {
                  clearTimeout(timeout)
                  done()
                }
              }
            })
          } finally {
            renderer.render = render
          }
          const until = performance.now() + 1000
          while (pending.length && performance.now() < until) {
            await new Promise(requestAnimationFrame)
            collectGpu()
          }
          for (const query of pending) webgl.deleteQuery(query)
          const observeMs = []
          for (let i = 0; i < 30; ++i) observeMs.push((await call('observe', { digest: true })).ms)
          const canvas = renderer.renderer.domElement
          const target = renderer.composer.renderTarget1
          return {
            scene, tier, startup, gpu, entities: observed.data.entities, scene_load_ms: loaded.ms,
            ...(firstStudioFrame && {
              first_studio_frame_from_request: firstStudioFrame,
              asset_requests: performance.getEntriesByType('resource')
                .filter(entry => entry.startTime >= loadStart && new URL(entry.name).pathname.startsWith('/scenes/photoreal-studio/'))
                .map(entry => ({ path: new URL(entry.name).pathname, start_ms: entry.startTime - loadStart,
                                 duration_ms: entry.duration, transfer_bytes: entry.transferSize })),
            }),
            draw_calls: renderer.drawCalls,
            ...(modelStats && { model: modelStats, rendered_triangles: renderedTriangles, rendered_draws: renderedDraws }),
            canvas_px: [canvas.width, canvas.height],
            composer_px: [target.width, target.height],
            frameMs, renderCpuMs, observeMs, gpuMs: disjoint ? [] : gpuMs,
            gpu_timer_status: !timer ? 'unavailable' : disjoint ? 'disjoint' : 'available',
          }
        }, { scene, tier, frames, warmup, traversal })
        assert.deepEqual(errors, [], `${scene}/${tier} had runtime errors`)
        assert(result.draw_calls > 0, `${scene}/${tier} produced no draw calls`)
        if (studio || sponza) {
          assert.deepEqual(result.canvas_px, [viewport.width, viewport.height], 'Canvas was resized')
          assert.deepEqual(result.composer_px, result.canvas_px, 'Composer did not render at the requested resolution')
        }
        if (sponza) {
          assert(result.gpu && !/software|swiftshader|microsoft basic/i.test(result.gpu), 'Sponza requires a hardware GPU')
          assert.equal(result.gpuMs.length, frames, 'Incomplete Sponza GPU timer samples')
          assert.equal(result.model.primitives, 103)
          assert.equal(result.model.triangles, 262267)
          assert.equal(result.model.tangent_primitives, 102)
          assert(result.model.alpha_masked_materials >= 3 && result.model.normal_maps > 0 && result.model.metallic_roughness_maps > 0)
          assert.equal(result.rendered_triangles.length, frames)
        }
        const capture = studio ? `${scene}-${viewport.height}p.png` : `${scene}-${tier}.png`
        await page.locator('#viewport').screenshot({
          path: resolve(output, capture),
          style: '.overlay { visibility: hidden !important }',
        })
        const traverseCaptures = []
        if (traversal) {
          for (let i = 0; i < traversal.length; i++) {
            const name = 'sponza-pose-' + (i + 1) + '.png'
            await page.evaluate(async (pose) => {
              window.aetherTraversalPose(pose)
              await new Promise(requestAnimationFrame)
            }, traversal[i])
            await page.locator('#viewport').screenshot({
              path: resolve(output, name), style: '.overlay { visibility: hidden !important }',
            })
            traverseCaptures.push(name)
          }
        }
        const agentWin = scene === 'orb-rush' ? await page.evaluate(async () => {
          const start = performance.now()
          const win = await window.aether.call('build_win', { g: 'orb rush' })
          const buildWinMs = performance.now() - start
          const goal = await window.aether.call('check_goal')
          if (!win.ok || win.data.w !== 1 || !goal.ok || !goal.data.won) {
            throw new Error(`Orb Rush agent did not win: ${JSON.stringify({ win, goal })}`)
          }
          return { won: true, build_win_ms: buildWinMs, verified_ms: performance.now() - start }
        }) : null
        let previewLaunch
        if (sponza) {
          const restored = await page.evaluate(async () => {
            const result = await aether.call('load_scene', { name: 'atrium' })
            const scenes = await aether.call('list_scenes')
            return {
              atrium: result.ok && aether.sceneName === 'atrium',
              ground_restored: aether.scene.getObjectByName('ground')?.visible,
              imported_model_removed: aether.world.tagged('gltf').length === 0,
              scene_listed: scenes.ok && scenes.data.scenes.includes('sponza'),
            }
          })
          assert.deepEqual(restored, {
            atrium: true, ground_restored: true, imported_model_removed: true, scene_listed: true,
          })
          await page.goto(url + '?scene=sponza', { waitUntil: 'domcontentloaded' })
          await page.waitForFunction(() => window.aether?.sceneName === 'sponza' && aether.renderer.drawCalls > 0)
          previewLaunch = { path: '/?scene=sponza', loaded: true, ...restored }
        }
        assert.deepEqual(errors, [], `${scene}/${tier} had capture errors`)
        const { frameMs, renderCpuMs, observeMs, gpuMs, ...metadata } = result
        report.scenarios.push({
          ...metadata, viewport, device_scale_factor: deviceScaleFactor,
          capture,
          ...(traversal && { traversal_captures: traverseCaptures, preview_launch: previewLaunch }),
          frame_interval_ms: timings(frameMs),
          render_cpu_ms: timings(renderCpuMs),
          render_gpu_ms: gpuMs.length ? timings(gpuMs) : null,
          gpu_samples: gpuMs.length,
          agent_observe_ms: timings(observeMs),
          agent_gameplay: agentWin,
        })
      } finally {
        await context.close()
      }
    }
  }
  await writeFile(resolve(output, 'browser-benchmark.json'), `${JSON.stringify(report, null, 2)}\n`)
  console.log(`Measured ${report.scenarios.length} scenarios in ${output}`)
} finally {
  await browser?.close()
  await new Promise((done) => server.httpServer.close(done))
}

function timings(samples) {
  const sorted = samples.toSorted((a, b) => a - b)
  const percentile = (p) => sorted[Math.ceil(sorted.length * p) - 1]
  return { p50: percentile(0.5), p95: percentile(0.95), p99: percentile(0.99), samples }
}
