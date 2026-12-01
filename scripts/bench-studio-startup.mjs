import assert from 'node:assert/strict'
import {writeFile} from 'node:fs/promises'
import {resolve} from 'node:path'
import {chromium} from 'playwright-core'
import {preview} from 'vite'

const [output, ...entries] = process.argv.slice(2)
assert(output && entries.length > 1, 'Pass an output JSON file and at least two built directories')
const servers = []
let browser
try {
  for (const entry of entries) servers.push(await preview({
    build: { outDir: resolve(entry) },
    preview: { host: '127.0.0.1', port: 0 },
  }))
  browser = await chromium.launch({channel: 'chrome'})
  const cases = entries.map((entry, index) => ({
    build: entry, url: 'http://127.0.0.1:' + servers[index].httpServer.address().port + '/', samples: [],
  }))
  for (let repetition = 0; repetition < 4; repetition++) {
    for (const candidate of (repetition % 2 === 0 ? cases : cases.toReversed())) {
      const context = await browser.newContext({viewport: {width: 1280, height: 720}})
      try {
        const page = await context.newPage()
        if (process.env.AETHER_STUDY_40_MBPS) {
          const cdp = await context.newCDPSession(page)
          await cdp.send('Network.enable')
          await cdp.send('Network.emulateNetworkConditions', {
            offline: false, latency: 20, downloadThroughput: 5_000_000, uploadThroughput: 5_000_000,
          })
        }
        const errors = []
        page.on('pageerror', error => errors.push(error.message))
        await page.goto(candidate.url)
        await page.waitForFunction(() => window.aether?.sceneName === 'atrium' && aether.renderer.drawCalls > 0)
        const measurement = await page.evaluate(async () => {
          const gl = aether.renderer.renderer.getContext()
          const debug = gl.getExtension('WEBGL_debug_renderer_info')
          const gpu = debug ? gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) : null
          gl.finish()
          const start = performance.now()
          const result = await aether.loadScene('photoreal_studio')
          const loaded = performance.now()
          aether.renderer.render(aether.time.elapsed)
          gl.finish()
          return {loaded: result.loaded, gpu, context_lost: gl.isContextLost(),
            scene_load_ms: loaded - start, complete_first_frame_ms: performance.now() - start}
        })
        assert(!measurement.context_lost && measurement.loaded)
        assert(measurement.gpu && !/software|swiftshader|microsoft basic/i.test(measurement.gpu))
        assert.deepEqual(errors, [])
        candidate.samples.push(measurement)
      } finally {
        await context.close()
      }
    }
  }
  await writeFile(output, JSON.stringify(cases, null, 2) + '\n')
} finally {
  await browser?.close()
  for (const server of servers) await server.close()
}
