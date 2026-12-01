import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { Color, Matrix3, Mesh, Vector3 } from 'three'
import { createPrefab } from '../../../../src/engine/ai/Prefabs.ts'
import { createGround, MOODS } from '../../../../src/engine/render/Environment.ts'
import { applyNamedMaterial } from '../../../../src/engine/render/Materials.ts'

const source = readFileSync(new URL('../../../../public/scenes/agent_demo.json', import.meta.url), 'utf8')
  .replace(/\r\n/g, '\n')
const scene = JSON.parse(source)
const mood = MOODS[scene.mood]
const localTransforms = process.argv.includes('--local-transforms')
assert.equal(scene.version, 1)
assert.equal(scene.name, 'agent_demo')
assert.ok(mood && scene.camera)

function exportObject(root, name, position, tags) {
  root.updateMatrixWorld(true)
  const meshes = []
  root.traverse((mesh) => {
    if (!(mesh instanceof Mesh)) return
    const { position: points, normal: normals } = mesh.geometry.attributes
    const matrix = mesh.matrixWorld
    const basis = new Matrix3().getNormalMatrix(matrix)
    const point = new Vector3()
    const normal = new Vector3()
    const vertices = []
    for (let i = 0; i < points.count; i++) {
      point.fromBufferAttribute(points, i).applyMatrix4(matrix)
      normal.fromBufferAttribute(normals, i).applyNormalMatrix(basis)
      vertices.push(point.x, point.y, point.z, normal.x, normal.y, normal.z)
    }
    const indices = mesh.geometry.index?.array ?? Array.from({ length: points.count }, (_, i) => i)
    const { color, emissive, emissiveIntensity, roughness, metalness } = mesh.material
    meshes.push({
      vertices,
      indices: Array.from(indices),
      color: [...color.toArray(), roughness],
      emission: [...emissive.toArray().map((value) => value * emissiveIntensity), metalness],
    })
  })
  return { name, position, tags, meshes }
}

const objects = scene.entities.map((entity) => {
  const prefab = createPrefab(entity.prefab, mood.accent, localTransforms ? 1 : entity.scale ?? 1)
  if (!localTransforms) prefab.rotation.y = entity.yaw ?? 0
  if (entity.material) applyNamedMaterial(prefab, entity.material)
  return exportObject(prefab, entity.name, entity.position, entity.tags ?? [])
})
objects.push(exportObject(createGround(mood.ground), 'ground', [0, 0, 0], []))

const output = process.argv[2]
assert.ok(output, 'Usage: node --experimental-strip-types export-scene.mjs <output.json> [--local-transforms]')
const sha256 = createHash('sha256').update(source).digest('hex')
writeFileSync(output, JSON.stringify({
  name: scene.name,
  sha256,
  ...(localTransforms ? { localTransforms: true } : {}),
  camera: scene.camera,
  background: new Color(mood.fog).lerp(new Color(mood.hemiSky), 0.25).toArray(),
  sun: [...new Color(mood.sun).toArray(), mood.sunIntensity],
  accent: new Color(mood.accent).toArray(),
  objects,
}))
console.log(`${scene.name}: ${scene.entities.length} entities plus ground, ${sha256}`)
