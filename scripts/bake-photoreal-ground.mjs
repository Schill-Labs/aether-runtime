import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFile, writeFile } from 'node:fs/promises'
import * as THREE from 'three'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'
import { HDRLoader } from 'three/addons/loaders/HDRLoader.js'
import { bakeGroundEnvironmentOcclusion, groundOcclusionSamples } from '../src/engine/render/GroundEnvironmentOcclusion.ts'
import { createGround } from '../src/engine/render/Environment.ts'

const scenePath = 'public/scenes/photoreal_studio.json'
const scene = JSON.parse(await readFile(scenePath, 'utf8'))
const { model, environment } = scene.studio
const glb = new Uint8Array(await readFile('public' + model.url))
const rgbe = new Uint8Array(await readFile('public' + environment.hdri))
const file = '/scenes/photoreal-studio/ground-visibility.r8'
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex')

// Static occlusion only uses mesh topology and material opacity. The normal
// glTF loader still parses both without decoding the embedded color images.
globalThis.self = globalThis
globalThis.createImageBitmap = async () => ({ width: 1, height: 1 })
const asset = await new GLTFLoader().parseAsync(glb.buffer, '')
asset.scene.position.set(...model.translation)
asset.scene.scale.setScalar(model.scale)
const ground = createGround(environment.ground.color)
const image = new HDRLoader().parse(rgbe.buffer)
const hdr = new THREE.DataTexture(image.data, image.width, image.height, THREE.RGBAFormat, image.type)
hdr.flipY = image.flipY

const start = performance.now()
const texture = bakeGroundEnvironmentOcclusion(asset.scene, ground, hdr)
assert(texture, 'Studio occlusion bake is empty')
const elapsed = performance.now() - start
const { data, width } = texture.image
const settings = {
  method: 'hdr-importance-sampling-v1',
  transform: { translation: model.translation, scale: model.scale },
  floor_radius: ground.geometry.parameters.radius,
  environment_rotation: [0, 0, 0],
  resolution: width,
  samples: groundOcclusionSamples,
}
const doc = {
  url: file, sha256: hash(data), resolution: width,
  repeat: texture.repeat.x, offset: texture.offset.toArray(),
  provenance: {
    model_sha256: hash(glb),
    hdri_sha256: hash(rgbe),
    settings_sha256: hash(JSON.stringify(settings)),
  },
}
if (process.argv.includes('--check')) {
  assert.deepEqual(environment.ground.occlusion, doc)
  assert.equal(hash(await readFile('public' + file)), doc.sha256)
} else {
  environment.ground.occlusion = doc
  await writeFile('public' + file, data)
  await writeFile(scenePath, JSON.stringify(scene, null, 2) + '\n')
}
console.log(JSON.stringify({
  settings, bake_ms: elapsed, result: doc,
}, null, 2))
