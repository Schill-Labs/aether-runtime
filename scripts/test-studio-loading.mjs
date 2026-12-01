import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { chromium } from 'playwright-core'
import { preview } from 'vite'

// Hold both inputs to prove the level can be superseded while its assets are in flight.
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } })
let browser
let release
try {
  browser = await chromium.launch({ channel: 'chrome', args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] })
  const page = await browser.newPage()
  const pending = new Promise(resolve => { release = resolve })
  let modelRequests = 0
  let environmentRequests = 0
  let failModel = true
  await page.route('**/scenes/photoreal-studio/*', async route => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('.glb')) modelRequests++
    if (path.endsWith('.hdr')) environmentRequests++
    await pending
    if (path.endsWith('.glb') && failModel) return route.abort('failed')
    return route.continue()
  })
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`)
  await page.waitForFunction(() => window.aether?.activeScene === 'atrium')
  await page.evaluate(() => { window.obsoleteLoad = aether.loadScene('photoreal_studio') })
  const deadline = Date.now() + 10_000
  while ((!environmentRequests || !modelRequests) && Date.now() < deadline) await delay(20)
  assert(modelRequests === 1 && environmentRequests === 1, 'model and environment downloads must overlap')
  assert((await page.evaluate(() => aether.loadScene('atrium'))).loaded)
  release()
  assert.equal((await page.evaluate(() => window.obsoleteLoad)).loaded, false)
  assert.equal(await page.evaluate(() => aether.activeScene), 'atrium')
  const retry = () => page.evaluate(() => aether.loadScene('photoreal_studio'))
  await assert.rejects(retry)
  assert.equal(await page.evaluate(() => aether.activeScene), 'atrium')
  failModel = false
  assert((await retry()).loaded)
  assert.equal(await page.evaluate(() => aether.world.tagged('gltf').length), 1)
  console.log('Concurrent downloads, superseded scene, failed load and retry passed')
} finally {
  release?.()
  await browser?.close()
  await server.close()
}
