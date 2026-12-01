import assert from 'node:assert/strict'
import { readFile, writeFile } from 'node:fs/promises'

const web = new URL('./www/', import.meta.url)
const index = new URL('index.html', web)
const html = await readFile(index, 'utf8')
assert.match(html, /<canvas\b[^>]*\bid="viewport"/)
assert.ok(html.includes('</head>'))
const wasm = await readFile(new URL('wasm/physics.wasm', web))
assert.equal(wasm.subarray(0, 4).toString('hex'), '0061736d')
const scene = JSON.parse(await readFile(new URL('scenes/agent_demo.json', web), 'utf8'))
assert.equal(scene.name, 'agent_demo')

const launch = `<script>
  window.addEventListener('aether:ready', () => {
    const params = new URLSearchParams(location.search)
    if (params.has('first') || params.has('boot')) return
    void window.aether.call('boot_playable', { goal: params.get('goal') || 'orb rush' })
  }, { once: true })
</script>`

await writeFile(index, html
  .replace(/<link\b[^>]*\bhref="https:\/\/fonts\.(?:googleapis|gstatic)\.com[^"]*"[^>]*>\s*/g, '')
  .replace('</head>', `${launch}\n</head>`))
