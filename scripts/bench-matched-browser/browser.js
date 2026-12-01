import * as THREE from 'three'
import * as pc from 'playcanvas'
import { loadGltf } from '../../src/engine/assets/Gltf.ts'
import { Renderer } from '../../src/engine/render/Renderer.ts'
import { camera, cameraPosition, fixtureName, playcanvasLightScale, viewport } from './fixture.mjs'

const canvas = document.querySelector('canvas')
const fixtureUrl = new URL(fixtureName, location.href).href

async function aether() {
  const renderer = new Renderer(canvas)
  renderer.applyQuality({ pixelRatioCap: 1, bloom: false, smaa: false, grain: false, shadows: false, gtao: false, ssr: false })
  renderer.setExposure(1, false)
  renderer.renderer.toneMapping = THREE.NoToneMapping
  renderer.resize(viewport.width, viewport.height)
  const view = new THREE.PerspectiveCamera(camera.fov, viewport.width / viewport.height, camera.near, camera.far)
  const scene = new THREE.Scene()
  scene.background = new THREE.Color(0)
  scene.add((await loadGltf(fixtureUrl)).root)
  renderer.attach(scene, view)
  return {
    gl: renderer.renderer.getContext(),
    version: 'Three r' + THREE.REVISION,
    position(eye) {
      view.position.set(...eye)
      view.lookAt(...camera.target)
    },
    render() { renderer.render(0) },
    draws: () => renderer.drawCalls,
    triangles: () => renderer.renderer.info.render.triangles,
  }
}

async function playcanvas() {
  const app = new pc.Application(canvas, {
    graphicsDeviceOptions: { alpha: true, antialias: false, stencil: false, powerPreference: 'high-performance' },
  })
  app.setCanvasFillMode(pc.FILLMODE_NONE, viewport.width, viewport.height)
  app.setCanvasResolution(pc.RESOLUTION_FIXED, viewport.width, viewport.height)
  app.scene.ambientLight = pc.Color.BLACK
  const view = new pc.Entity('fixture camera')
  view.addComponent('camera', {
    fov: camera.fov, nearClip: camera.near, farClip: camera.far,
    gammaCorrection: pc.GAMMA_SRGB, toneMapping: pc.TONEMAP_LINEAR, clearColor: pc.Color.BLACK,
  })
  app.root.addChild(view)
  const asset = await new Promise((resolve, reject) => {
    app.assets.loadFromUrl(fixtureUrl, 'container', (error, asset) => error ? reject(error) : resolve(asset))
  })
  const root = asset.resource.instantiateRenderEntity()
  const lights = root.findComponents('light')
  if (lights.length !== 1) throw new Error('Expected one imported directional light')
  const linearIntensity = lights[0].intensity * playcanvasLightScale
  // PlayCanvas raises intensity below 1 to 2.2 before passing it to the shader.
  lights[0].intensity = linearIntensity < 1 ? linearIntensity ** (1 / 2.2) : linearIntensity
  lights[0].enabled = true
  app.root.addChild(root)
  const device = app.graphicsDevice
  let drawnTriangles = 0
  return {
    gl: device.gl,
    version: pc.version,
    lighting: { linear_intensity: linearIntensity, intensity_parameter: lights[0].intensity },
    position(eye) {
      view.setPosition(...eye)
      view.lookAt(...camera.target)
    },
    render(capture = false) {
      device._drawCallsPerFrame = 0
      if (!capture) return app.render()
      drawnTriangles = 0
      const draw = device.draw
      device.draw = function (primitive, indexBuffer, instances, ...rest) {
        if (primitive.type === pc.PRIMITIVE_TRIANGLES) drawnTriangles += primitive.count * (instances || 1) / 3
        return draw.call(this, primitive, indexBuffer, instances, ...rest)
      }
      try {
        app.render()
      } finally {
        device.draw = draw
      }
    },
    draws: () => device._drawCallsPerFrame,
    triangles: () => drawnTriangles,
  }
}

const engines = { aether, playcanvas }
const nextFrame = () => new Promise(requestAnimationFrame)

window.createMatchedRenderer = async (name) => {
  const { gl, version, lighting, position, render, draws, triangles } = await engines[name]()
  const adapter = gl.getExtension('WEBGL_debug_renderer_info')
  const timer = gl.getExtension('EXT_disjoint_timer_query_webgl2')
  const width = gl.drawingBufferWidth
  const height = gl.drawingBufferHeight
  const metadata = {
    version,
    lighting,
    width, height,
    renderer: adapter ? gl.getParameter(adapter.UNMASKED_RENDERER_WEBGL) : null,
    vendor: adapter ? gl.getParameter(adapter.UNMASKED_VENDOR_WEBGL) : null,
    webgl: gl.getParameter(gl.VERSION),
    context_attributes: gl.getContextAttributes(),
  }
  window.runMatchedFrames = async ({ frames, warmup }) => {
    const rafIntervalMs = []
    const submitMs = []
    const gpuMs = []
    const queries = []
    let disjoint = false
    let previous
    function collect() {
      if (!timer) return
      disjoint ||= gl.getParameter(timer.GPU_DISJOINT_EXT)
      while (queries.length && gl.getQueryParameter(queries[0], gl.QUERY_RESULT_AVAILABLE)) {
        const query = queries.shift()
        gpuMs.push(gl.getQueryParameter(query, gl.QUERY_RESULT) / 1e6)
        gl.deleteQuery(query)
      }
    }
    for (let i = 0; i < frames + warmup; i++) {
      const time = await nextFrame()
      const measure = i >= warmup
      const query = measure && timer && gl.createQuery()
      position(cameraPosition(i - warmup, frames))
      if (query) gl.beginQuery(timer.TIME_ELAPSED_EXT, query)
      const start = performance.now()
      render()
      if (measure) {
        rafIntervalMs.push(time - previous)
        submitMs.push(performance.now() - start)
      }
      if (query) {
        gl.endQuery(timer.TIME_ELAPSED_EXT)
        queries.push(query)
      }
      collect()
      previous = time
    }
    for (let i = 0; queries.length && i < 30; i++) {
      await nextFrame()
      collect()
    }
    for (const query of queries) gl.deleteQuery(query)
    return {
      raf_interval_ms: rafIntervalMs,
      cpu_submit_ms: submitMs,
      gpu_ms: disjoint ? [] : gpuMs,
      gpu_timer_status: !timer ? 'unsupported' : disjoint ? 'disjoint' : queries.length || gpuMs.length !== frames ? 'partial' : 'complete',
    }
  }
  window.captureMatchedFrame = async (frame, cycle, withPixels = false) => {
    await nextFrame()
    position(cameraPosition(frame, cycle))
    render(true)
    const pixels = new Uint8Array(width * height * 4)
    gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels)
    let visible = 0
    for (let i = 0; i < pixels.length; i += 4) {
      if (Math.max(pixels[i], pixels[i + 1], pixels[i + 2]) > 1) visible++
    }
    // Return pixels in the same top-to-bottom order as the saved PNG.
    if (withPixels) {
      const stride = width * 4
      const row = new Uint8Array(stride)
      for (let y = 0; y < height / 2; y++) {
        const top = y * stride
        const bottom = (height - y - 1) * stride
        row.set(pixels.subarray(top, top + stride))
        pixels.copyWithin(top, bottom, bottom + stride)
        pixels.set(row, bottom)
      }
    }
    return {
      non_black_pixels: visible,
      rgba: withPixels ? pixels.toBase64() : undefined,
      png: canvas.toDataURL('image/png').split(',')[1],
      draw_calls: draws(),
      triangles: triangles(),
    }
  }
  return metadata
}
