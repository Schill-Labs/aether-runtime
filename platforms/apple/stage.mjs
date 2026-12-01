import assert from 'node:assert/strict'
import { readFile, writeFile } from 'node:fs/promises'

const web = new URL('./www/', import.meta.url)
const index = new URL('index.html', web)
const html = await readFile(index, 'utf8')
assert.match(html, /<canvas\b[^>]*\bid="viewport"/)
assert.match(html, /<html /)
const wasm = await readFile(new URL('wasm/physics.wasm', web))
assert.equal(wasm.subarray(0, 4).toString('hex'), '0061736d')
const scene = JSON.parse(await readFile(new URL('scenes/agent_demo.json', web), 'utf8'))
assert.equal(scene.name, 'agent_demo')

await writeFile(index, html
  .replace(/<link\b[^>]*\bhref="https:\/\/fonts\.(?:googleapis|gstatic)\.com[^"]*"[^>]*>\s*/g, '')
  .replace('<html ', '<html data-aether-default-goal="orb rush" '))
