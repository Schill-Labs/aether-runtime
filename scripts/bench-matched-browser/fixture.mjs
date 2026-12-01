import { BoxGeometry, PlaneGeometry, Quaternion, SphereGeometry, Vector3 } from 'three'

export const fixtureName = 'pbr-diffuse-calibrated.gltf'
// The PlayCanvas direct Lambert diffuse omits Three's reciprocal-pi normalization.
export const playcanvasLightScale = 1 / Math.PI
export const viewport = { width: 1280, height: 720 }
export const camera = { fov: 45, near: 0.1, far: 80, target: [0, 0.8, 0] }

export function cameraPosition(frame, cycle) {
  const yaw = Math.PI / 4 + 0.2 * Math.sin(2 * Math.PI * frame / cycle)
  return [16 * Math.cos(yaw), 8, 16 * Math.sin(yaw)]
}

export function fixture() {
  const material = (name, color, roughnessFactor) => ({
    name,
    pbrMetallicRoughness: { baseColorFactor: [...color, 1], metallicFactor: 0, roughnessFactor },
    extensions: { KHR_materials_specular: { specularFactor: 0 } },
  })
  const doc = {
    asset: { version: '2.0', generator: 'Aether matched browser fixture' },
    extensionsUsed: ['KHR_lights_punctual', 'KHR_materials_specular'],
    extensions: { KHR_lights_punctual: { lights: [{ type: 'directional', color: [1, 1, 1], intensity: 1.7 }] } },
    scene: 0,
    scenes: [{ nodes: [] }],
    nodes: [],
    meshes: [],
    materials: [
      material('terracotta', [0.83, 0.31, 0.14], 0.28),
      material('slate', [0.10, 0.22, 0.45], 0.44),
      material('sand', [0.59, 0.45, 0.26], 0.78),
      material('chalk', [0.55, 0.64, 0.71], 0.34),
      material('floor', [0.16, 0.17, 0.18], 0.85),
    ],
    accessors: [],
    bufferViews: [],
  }
  const chunks = []
  let byteLength = 0
  function accessor(array, componentType, type, count, target, bounds = {}) {
    const padding = (4 - byteLength % 4) % 4
    const data = Buffer.from(array.buffer, array.byteOffset, array.byteLength)
    chunks.push(Buffer.alloc(padding), data)
    byteLength += padding
    const view = doc.bufferViews.push({ buffer: 0, byteOffset: byteLength, byteLength: data.length, target }) - 1
    byteLength += data.length
    return doc.accessors.push({ bufferView: view, componentType, count, type, ...bounds }) - 1
  }
  const attributes = [new BoxGeometry(1, 1, 1), new SphereGeometry(0.5, 24, 16), new PlaneGeometry(16, 16)]
    .map((geometry) => {
      geometry.computeBoundingBox()
      const { position, normal } = geometry.attributes
      const { min, max } = geometry.boundingBox
      return {
        attributes: {
          POSITION: accessor(position.array, 5126, 'VEC3', position.count, 34962, { min: min.toArray(), max: max.toArray() }),
          NORMAL: accessor(normal.array, 5126, 'VEC3', normal.count, 34962),
        },
        indices: accessor(geometry.index.array, 5123, 'SCALAR', geometry.index.count, 34963),
      }
    })
  for (const shape of attributes.slice(0, 2)) {
    for (let material = 0; material < 4; material++) {
      doc.meshes.push({ primitives: [{ ...shape, material }] })
    }
  }
  const node = (value) => doc.scenes[0].nodes.push(doc.nodes.push(value) - 1)
  for (let z = 0; z < 10; z++) {
    for (let x = 0; x < 10; x++) {
      const height = 0.8 + (x * 3 + z * 5) % 7 * 0.12
      const yaw = (x * 7 + z * 3) * 0.31
      node({
        mesh: (x + z) % 2 * 4 + (x + z * 3) % 4,
        translation: [(x - 4.5) * 1.25, height / 2, (z - 4.5) * 1.25],
        rotation: [0, Math.sin(yaw / 2), 0, Math.cos(yaw / 2)],
        scale: [1, height, 1],
      })
    }
  }
  doc.meshes.push({ primitives: [{ ...attributes[2], material: 4 }] })
  node({ mesh: 8, rotation: [-Math.SQRT1_2, 0, 0, Math.SQRT1_2] })
  const lightRotation = new Quaternion()
    .setFromUnitVectors(new Vector3(0, 0, -1), new Vector3(-5, -8, -6).normalize())
  node({ rotation: lightRotation.toArray(), extensions: { KHR_lights_punctual: { light: 0 } } })
  doc.buffers = [{ byteLength, uri: 'data:application/octet-stream;base64,' + Buffer.concat(chunks, byteLength).toString('base64') }]
  return doc
}
