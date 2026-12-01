import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { cp, mkdir, readFile, writeFile } from 'node:fs/promises'
import { basename, resolve } from 'node:path'

const [cache] = process.argv.slice(2)
const dist = resolve('dist')
const preview = resolve('target/sponza-preview')
const assets = resolve(preview, 'scenes/sponza')
const manifest = JSON.parse(await readFile('scripts/sponza-assets.json', 'utf8'))
const scene = await readFile('scripts/sponza-preview-scene.json', 'utf8')
const entries = Object.entries(manifest.files)
const digest = (bytes) => createHash('sha256').update(bytes).digest('hex')

async function readIfPresent(file) {
  try {
    return await readFile(file)
  } catch (error) {
    if (error.code !== 'ENOENT') throw error
  }
}

assert(await readIfPresent(resolve(dist, 'index.html')), 'Run npm run build first')
await mkdir(assets, { recursive: true })
for (let i = 0; i < entries.length; i += 8) {
  await Promise.all(entries.slice(i, i + 8).map(async ([name, expected]) => {
    assert.equal(name, basename(name), 'Sponza manifest files must be basenames')
    const target = resolve(assets, name)
    const existing = await readIfPresent(target)
    if (existing?.length === expected.bytes && digest(existing) === expected.sha256) return
    let bytes = cache && await readIfPresent(resolve(cache, name))
    if (!bytes) {
      const response = await fetch(new URL(expected.path, manifest.source))
      if (!response.ok) throw new Error('Could not download ' + name + ': HTTP ' + response.status)
      bytes = Buffer.from(await response.arrayBuffer())
    }
    assert.equal(bytes.length, expected.bytes, name)
    assert.equal(digest(bytes), expected.sha256, name)
    await writeFile(target, bytes)
  }))
}

await cp(dist, preview, { recursive: true })
const indexPath = resolve(preview, 'scenes/index.json')
const list = JSON.parse(await readFile(indexPath, 'utf8'))
await writeFile(indexPath, JSON.stringify([...new Set([...list, 'sponza'])]) + '\n')
await writeFile(resolve(preview, 'scenes/sponza.json'), scene)
await cp('scripts/sponza-assets.json', resolve(assets, 'khronos-sponza-assets.json'))
console.log('Prepared ' + entries.length + ' verified file(s) in ' + preview)
console.log('Serve with npm run preview -- --host 127.0.0.1 --outDir target/sponza-preview')
console.log('Open http://127.0.0.1:3847/?scene=sponza')
