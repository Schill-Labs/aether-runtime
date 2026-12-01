import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { preview } from 'vite'

const [outputDir, buildDir = 'dist'] = process.argv.slice(2)
assert(outputDir, 'Usage: node scripts/capture-photoreal-studio.mjs <output directory> [build directory]')
const viewport = { width: 1280, height: 720 }
const name = 'photoreal_studio'
const output = resolve(outputDir)
const built = resolve(buildDir)
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')
const scene = JSON.parse(await readFile(resolve(built, 'scenes/photoreal_studio.json'), 'utf8'))
const assetHashes = {}
for (const [url, expected] of [
  [scene.studio.model.url, 'a79458c4b02d695187a952f23a63b8bf278e7bc3d316a3c2a314f2d6974181f1'],
  [scene.studio.environment.hdri, '6e677b7421f4a14f0844dece04243c4ab3f4bf1a05bf4bb79e29368b3ecc7746'],
  [scene.studio.environment.ground.occlusion.url, scene.studio.environment.ground.occlusion.sha256],
]) {
  assetHashes[url] = sha256(await readFile(resolve(built, url.slice(1))))
  assert.equal(assetHashes[url], expected, url)
}

await mkdir(output, { recursive: true })
const server = await preview({
  build: { outDir: built },
  preview: { host: '127.0.0.1', port: 0 },
})
const url = 'http://127.0.0.1:' + server.httpServer.address().port + '/'
let browser
try {
  browser = await chromium.launch({
    channel: 'chrome',
    headless: process.env.AETHER_BENCH_HEADED !== '1',
  })
  const captures = []
  let linear
  for (const entry of ['button', 'url']) {
    const context = await browser.newContext({ viewport, deviceScaleFactor: 1 })
    try {
      await context.route('**/*', (route) => route.request().url().startsWith(url)
        ? route.continue()
        : route.abort())
      const page = await context.newPage()
      const errors = []
      page.on('pageerror', (error) => errors.push(error.message))
      await page.goto(entry === 'button' ? url : url + '?scene=' + name)
      await page.waitForFunction(() => Boolean(window.aether))
      if (entry === 'button') {
        await page.waitForFunction(() => aether.renderer.renderer.getContext().isContextLost()
          || (aether.activeScene === 'atrium' && aether.time.elapsed > 0 && aether.renderer.drawCalls > 0))
        assert.equal(await page.evaluate(() => aether.renderer.renderer.getContext().isContextLost()), false,
          'Graphics context was lost before any studio interaction')
        const result = await page.evaluate(() => aether.call('list_scenes'))
        assert(result.ok && result.data.scenes.includes(name), 'Scene missing from agent catalog')
        await page.getByRole('button', { name: 'Photoreal studio' }).click()
      }
      await page.waitForFunction((sceneName) => aether.activeScene === sceneName, name)
      const metadata = await page.evaluate(async () => {
        for (let i = 0; i < 12; i++) await new Promise(requestAnimationFrame)
        const model = aether.world.tagged('gltf')[0].object
        const visibleLights = []
        aether.scene.traverseVisible(object => { if (object.isLight) visibleLights.push(object.type) })
        const meshes = []
        model.traverse((object) => {
          if (!object.isMesh) return
          const m = object.material
          meshes.push({
            name: object.name, triangles: (object.geometry.index?.count ?? object.geometry.attributes.position.count) / 3,
            base_color: Boolean(m.map), normal: Boolean(m.normalMap), metalness: Boolean(m.metalnessMap),
            roughness: Boolean(m.roughnessMap), emissive: Boolean(m.emissiveMap),
          })
        })
        const { image: visibility } = aether.scene.getObjectByName('ground').material.aoMap
        const camera = aether.fly.camera
        const renderer = aether.renderer.renderer
        const gl = renderer.getContext()
        const debug = gl.getExtension('WEBGL_debug_renderer_info')
        return {
          gpu: debug ? gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) : null,
          canvas: [gl.drawingBufferWidth, gl.drawingBufferHeight], context_lost: gl.isContextLost(),
          eye: camera.position.toArray(), yaw: aether.fly.yaw, pitch: aether.fly.pitch,
          fov: camera.fov, near: camera.near, far: camera.far,
          exposure: renderer.toneMappingExposure, environment_intensity: aether.scene.environmentIntensity,
          visible_lights: visibleLights,
          hdr_loaded: Boolean(aether.scene.environment?.isDataTexture || aether.scene.environment?.isCubeTexture),
          studio_probe: aether.scene.environment?.isRenderTargetTexture && aether.scene.environment?.isCubeTexture,
          ground_visibility: {
            width: visibility.width, height: visibility.height,
            occluded_texels: visibility.data.reduce((count, value) => count + (value < 255), 0),
            minimum: visibility.data.reduce((min, value) => Math.min(value, min), 255) / 255,
            corner: visibility.data[0] / 255,
          },
          meshes,
        }
      })
      assert(!metadata.context_lost, 'Studio graphics context was lost after ' + entry + ' entry')
      assert.deepEqual(metadata.canvas, [viewport.width, viewport.height])
      assert.deepEqual(metadata.eye, scene.studio.camera.eye)
      assert.equal(metadata.fov, scene.studio.camera.fov)
      assert.equal(metadata.exposure, scene.studio.environment.exposure)
      assert(metadata.hdr_loaded)
      assert.deepEqual(metadata.visible_lights, [], 'The studio must use its HDR environment as its only light source')
      assert.equal(metadata.ground_visibility.corner, 1)
      assert(metadata.ground_visibility.minimum < 0.25)
      assert(metadata.ground_visibility.occluded_texels > 100)
      assert(metadata.meshes.length === 3 && metadata.meshes.every((mesh) =>
        mesh.base_color && mesh.normal && mesh.metalness && mesh.roughness && mesh.emissive))
      await page.addStyleTag({ content: '.overlay { display: none !important }' })
      const filename = 'aether-studio-' + entry + '.png'
      const screenshot = await page.locator('#viewport').screenshot({ path: resolve(output, filename) })
      captures.push({ ...metadata, entry, filename, sha256: sha256(screenshot) })

      if (entry === 'url') {
        const bytes = await page.evaluate(async ({ width, height }) => {
          const { renderer, composer } = aether.renderer
          const target = composer.renderTarget1.clone()
          target.setSize(width, height)
          const previousTarget = renderer.getRenderTarget()
          const pixels = new Uint16Array(width * height * 4)
          try {
            renderer.setRenderTarget(target)
            renderer.render(aether.scene, aether.fly.camera)
            renderer.setRenderTarget(previousTarget)
            await renderer.readRenderTargetPixelsAsync(target, 0, 0, width, height, pixels)
            for (let y = 0; y < height / 2; y++) {
              const widthRGBA = width * 4
              const top = y * widthRGBA
              const bottom = (height - y - 1) * widthRGBA
              const row = pixels.slice(top, top + widthRGBA)
              pixels.copyWithin(top, bottom, bottom + widthRGBA)
              pixels.set(row, bottom)
            }
            let seenFiniteLight = false
            for (let i = 0; i < pixels.length; i++) {
              if ((pixels[i] & 0x7c00) === 0x7c00) throw new Error('Nonfinite linear capture')
              if (i % 4 !== 3 && pixels[i] > 0) seenFiniteLight = true
            }
            if (!seenFiniteLight) throw new Error('Empty linear capture')
            return new Uint8Array(pixels.buffer).toBase64()
          } finally {
            renderer.setRenderTarget(previousTarget)
            target.dispose()
          }
        }, viewport)
        const raw = Buffer.from(bytes, 'base64')
        assert.equal(raw.length, viewport.width * viewport.height * 8)
        const filename = 'aether-studio-linear.rgba16f'
        await writeFile(resolve(output, filename), raw)
        linear = {
          filename, sha256: sha256(raw), format: 'RGBA16F little-endian top-left row-major',
          color_space: 'linear sRGB', exposure: 'no post-process exposure', postprocessing: false,
        }
      }

      const restored = await page.evaluate(async () => {
        const studioEnvironment = aether.scene.environment
        const result = await aether.call('load_scene', { name: 'atrium' })
        return {
          loaded: result.ok && result.data.loaded,
          fov: aether.fly.camera.fov,
          hdri_removed: aether.scene.environment !== studioEnvironment,
          default_lights: aether.scene.children.filter(object => object.isLight && object.visible).map(object => object.type).sort(),
          fog_restored: Boolean(aether.scene.fog),
          model_removed: aether.world.tagged('gltf').length === 0,
          ground_visibility_removed: aether.scene.getObjectByName('ground').material.aoMap === null,
        }
      })
      assert.deepEqual(restored, {
        loaded: true, fov: 65, hdri_removed: true, fog_restored: true, model_removed: true,
        default_lights: ['AmbientLight', 'DirectionalLight', 'DirectionalLight', 'HemisphereLight'],
        ground_visibility_removed: true,
      })
      assert.deepEqual(errors, [])
    } finally {
      await context.close()
    }
  }
  assert.equal(captures[0].sha256, captures[1].sha256, 'Studio entry points produced different frames')
  const gpuHardware = captures.every(({ gpu }) => gpu && !/swiftshader|software|microsoft basic/i.test(gpu))
  const receipt = {
    revision: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
    browser: browser.version(), viewport, asset_hashes: assetHashes,
    hardware_gpu: gpuHardware, deterministic_reproduction: true, captures, linear,
  }
  const report = JSON.stringify(receipt, null, 2) + '\n'
  await writeFile(resolve(output, 'receipt.json'), report)
  console.log(report)
  assert(gpuHardware, 'Browser did not report hardware GPU acceleration')
} finally {
  await browser?.close()
  await new Promise((resolve, reject) => server.httpServer.close((error) =>
    error ? reject(error) : resolve()))
}
