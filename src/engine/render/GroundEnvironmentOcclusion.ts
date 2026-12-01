import * as THREE from 'three'

const size = 256
const sampleCount = 128
const goldenAngle = Math.PI * (3 - Math.sqrt(5))

type Occluder = { positions: Float64Array; indices: THREE.BufferAttribute | null }

// The receiver is the XY plane of a CircleGeometry. Project each static opaque
// triangle onto it from the sampled sky direction and mark the union of shadows.
function rasterize(
  vertices: Float64Array, a: number, b: number, c: number,
  visited: Uint8Array, occluded: Float32Array, sample: number, weight: number,
): void {
  const ax = vertices[a * 2]!, ay = vertices[a * 2 + 1]!
  const bx = vertices[b * 2]!, by = vertices[b * 2 + 1]!
  const cx = vertices[c * 2]!, cy = vertices[c * 2 + 1]!
  const area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
  if (Math.abs(area) < 1e-8) return

  const minX = Math.max(0, Math.ceil(Math.min(ax, bx, cx)))
  const maxX = Math.min(size - 1, Math.floor(Math.max(ax, bx, cx)))
  const minY = Math.max(0, Math.ceil(Math.min(ay, by, cy)))
  const maxY = Math.min(size - 1, Math.floor(Math.max(ay, by, cy)))
  const sign = Math.sign(area)
  for (let y = minY; y <= maxY; y++) {
    for (let x = minX; x <= maxX; x++) {
      const i = y * size + x
      if (visited[i] === sample) continue
      if (sign * ((bx - ax) * (y - ay) - (by - ay) * (x - ax)) < 0) continue
      if (sign * ((cx - bx) * (y - by) - (cy - by) * (x - bx)) < 0) continue
      if (sign * ((ax - cx) * (y - cy) - (ay - cy) * (x - cx)) < 0) continue
      visited[i] = sample
      occluded[i] = occluded[i]! + weight
    }
  }
}

function environmentLuminance(environment: THREE.DataTexture, direction: THREE.Vector3): number {
  const { data, width, height } = environment.image
  if (!data) return 0
  const u = Math.atan2(direction.z, direction.x) / (2 * Math.PI) + 0.5
  const v = Math.asin(THREE.MathUtils.clamp(direction.y, -1, 1)) / Math.PI + 0.5
  const x = Math.floor(u * width) % width
  const y = Math.min(height - 1, Math.floor((environment.flipY ? 1 - v : v) * height))
  const base = (y * width + x) * 4
  const channel = (i: number) => environment.type === THREE.HalfFloatType
    ? THREE.DataUtils.fromHalfFloat(data[base + i]!)
    : data[base + i]!
  return Math.max(0, 0.2126 * channel(0) + 0.7152 * channel(1) + 0.0722 * channel(2))
}

/**
 * A static ground AO texture for a diffuse circular receiver and an unrotated
 * equirectangular HDR environment. Cosine-weighted directions and HDR luminance
 * approximate the fraction of indirect irradiance that reaches the receiver.
 */
export function bakeGroundEnvironmentOcclusion(
  object: THREE.Object3D,
  receiver: THREE.Mesh<THREE.CircleGeometry>,
  environment: THREE.DataTexture,
): THREE.DataTexture | undefined {
  receiver.updateWorldMatrix(true, false)
  object.updateWorldMatrix(true, true)
  const worldToReceiver = receiver.matrixWorld.clone().invert()
  const transform = new THREE.Matrix4()
  const point = new THREE.Vector3()
  const bounds = new THREE.Box3()
  const meshes: Occluder[] = []

  object.traverseVisible((mesh) => {
    if (!(mesh instanceof THREE.Mesh) || mesh instanceof THREE.InstancedMesh || mesh instanceof THREE.SkinnedMesh) return
    const materials = Array.isArray(mesh.material) ? mesh.material : [mesh.material]
    if (materials.some((m: THREE.Material) => !m.visible || m.transparent || m.alphaTest > 0)) return
    const positions = mesh.geometry.getAttribute('position')
    if (!positions) return
    transform.multiplyMatrices(worldToReceiver, mesh.matrixWorld)
    const transformed = new Float64Array(positions.count * 3)
    for (let i = 0; i < positions.count; i++) {
      point.fromBufferAttribute(positions, i).applyMatrix4(transform)
      bounds.expandByPoint(point)
      transformed[i * 3] = point.x
      transformed[i * 3 + 1] = point.y
      transformed[i * 3 + 2] = Math.max(0, point.z)
    }
    meshes.push({ positions: transformed, indices: mesh.geometry.getIndex() })
  })
  if (bounds.isEmpty() || bounds.max.z <= 0) return

  const center = bounds.getCenter(new THREE.Vector3())
  const extent = Math.max(bounds.max.x - bounds.min.x, bounds.max.y - bounds.min.y, 1) + 4 * bounds.max.z
  const minX = center.x - extent / 2
  const minY = center.y - extent / 2
  const pixelsPerUnit = size / extent
  const visited = new Uint8Array(size * size)
  const occluded = new Float32Array(size * size)
  const direction = new THREE.Vector3()
  const projected = meshes.map(({ positions }) => new Float64Array(positions.length / 3 * 2))
  let totalWeight = 0
  for (let i = 0; i < sampleCount; i++) {
    const fraction = (i + 0.5) / sampleCount
    const r = Math.sqrt(fraction)
    const x = r * Math.cos(i * goldenAngle)
    const y = r * Math.sin(i * goldenAngle)
    const z = Math.sqrt(1 - fraction)
    const weight = environmentLuminance(environment, direction.set(x, y, z).transformDirection(receiver.matrixWorld))
    if (weight === 0) continue
    totalWeight += weight

    for (let j = 0; j < meshes.length; j++) {
      const { positions, indices } = meshes[j]!
      const vertices = projected[j]!
      const vertexCount = positions.length / 3
      for (let n = 0; n < vertexCount; n++) {
        const height = positions[n * 3 + 2]!
        vertices[n * 2] = (positions[n * 3]! - height * x / z - minX) * pixelsPerUnit - 0.5
        vertices[n * 2 + 1] = (positions[n * 3 + 1]! - height * y / z - minY) * pixelsPerUnit - 0.5
      }
      const count = indices?.count ?? vertexCount
      for (let n = 0; n + 2 < count; n += 3) {
        rasterize(vertices, indices?.getX(n) ?? n, indices?.getX(n + 1) ?? n + 1,
          indices?.getX(n + 2) ?? n + 2, visited, occluded, i + 1, weight)
      }
    }
  }
  if (totalWeight === 0) return

  const visibility = new Uint8Array(size * size)
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      // Blend to full visibility at the edge of the finite bake region.
      const edge = Math.min(x, y, size - 1 - x, size - 1 - y)
      const fade = THREE.MathUtils.smoothstep(edge, 0, size / 8)
      const i = y * size + x
      visibility[i] = Math.round(255 * (1 - fade * Math.min(1, occluded[i]! / totalWeight)))
    }
  }

  const radius = receiver.geometry.parameters.radius
  const texture = new THREE.DataTexture(visibility, size, size, THREE.RedFormat)
  texture.minFilter = THREE.LinearFilter
  texture.magFilter = THREE.LinearFilter
  texture.repeat.setScalar(2 * radius / extent)
  texture.offset.set((-radius - minX) / extent, (-radius - minY) / extent)
  texture.needsUpdate = true
  return texture
}
