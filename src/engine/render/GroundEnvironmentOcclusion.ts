import * as THREE from 'three'

const size = 256
export const groundOcclusionSamples = 1024

export type GroundEnvironmentOcclusionDoc = {
  url: string
  sha256: string
  resolution: number
  repeat: number
  offset: [number, number]
}

type Occluder = { positions: Float64Array; indices: THREE.BufferAttribute | null }

// The receiver is the XY plane of a CircleGeometry. Project each static opaque
// triangle onto it from the sampled sky direction and mark the union of shadows.
function rasterize(
  vertices: Float64Array, a: number, b: number, c: number,
  visited: Uint16Array, occluded: Uint16Array, sample: number,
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
      occluded[i] = occluded[i]! + 1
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

function skyDirections(
  environment: THREE.DataTexture,
  receiverToWorld: THREE.Matrix4,
  count: number,
): THREE.Vector3[] {
  const radialSteps = 64
  const azimuthSteps = 256
  const cumulative = new Float64Array(radialSteps * azimuthSteps)
  const direction = new THREE.Vector3()
  const directionAt = (radial: number, azimuth: number) => {
    const fraction = radial / radialSteps
    const radius = Math.sqrt(fraction)
    const angle = azimuth / azimuthSteps * (2 * Math.PI)
    return direction.set(radius * Math.cos(angle), radius * Math.sin(angle), Math.sqrt(1 - fraction))
  }

  // The square-to-hemisphere warp already accounts for the Lambert cosine.
  // Build an importance CDF so small bright emitter regions get enough rays.
  let integral = 0
  for (let y = 0; y < radialSteps; y++) {
    for (let x = 0; x < azimuthSteps; x++) {
      for (const [dy, dx] of [[0.25, 0.25], [0.25, 0.75], [0.75, 0.25], [0.75, 0.75]] as const) {
        integral += environmentLuminance(environment,
          directionAt(y + dy, x + dx).transformDirection(receiverToWorld))
      }
      cumulative[y * azimuthSteps + x] = integral
    }
  }
  if (integral === 0) return []

  const directions: THREE.Vector3[] = []
  let bucket = 0
  for (let i = 0; i < count; i++) {
    const threshold = (i + 0.5) * integral / count
    while (cumulative[bucket]! < threshold) bucket++
    const radial = Math.floor(bucket / azimuthSteps) + ((i + 0.5) * 0.7548776662466927) % 1
    const azimuth = bucket % azimuthSteps + ((i + 0.5) * 0.5698402909980532) % 1
    directions.push(directionAt(radial, azimuth).clone())
  }
  return directions
}

/**
 * A static ground AO texture for a diffuse circular receiver and an unrotated
 * equirectangular HDR environment. Importance-sampled Lambert directions
 * approximate the fraction of indirect irradiance that reaches the receiver.
 */
export function bakeGroundEnvironmentOcclusion(
  object: THREE.Object3D,
  receiver: THREE.Mesh<THREE.CircleGeometry>,
  environment: THREE.DataTexture,
  samples = groundOcclusionSamples,
): THREE.DataTexture | undefined {
  if (!Number.isInteger(samples) || samples <= 0 || samples > 65535) throw new RangeError("Invalid occlusion sample count")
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
  const directions = skyDirections(environment, receiver.matrixWorld, samples)
  if (!directions.length) return
  const visited = new Uint16Array(size * size)
  const occluded = new Uint16Array(size * size)
  const projected = meshes.map(({ positions }) => new Float64Array(positions.length / 3 * 2))
  for (let i = 0; i < directions.length; i++) {
    const { x, y, z } = directions[i]!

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
          indices?.getX(n + 2) ?? n + 2, visited, occluded, i + 1)
      }
    }
  }
  const visibility = new Uint8Array(size * size)
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      // Blend to full visibility at the edge of the finite bake region.
      const edge = Math.min(x, y, size - 1 - x, size - 1 - y)
      const fade = THREE.MathUtils.smoothstep(edge, 0, size / 8)
      const i = y * size + x
      visibility[i] = Math.round(255 * (1 - fade * occluded[i]! / directions.length))
    }
  }

  const radius = receiver.geometry.parameters.radius
  return makeTexture(visibility, size, 2 * radius / extent, [(-radius - minX) / extent, (-radius - minY) / extent])
}

function makeTexture(
  visibility: Uint8Array, resolution: number, repeat: number, offset: [number, number],
): THREE.DataTexture {
  const texture = new THREE.DataTexture(visibility, resolution, resolution, THREE.RedFormat)
  texture.minFilter = THREE.LinearFilter
  texture.magFilter = THREE.LinearFilter
  texture.repeat.setScalar(repeat)
  texture.offset.set(...offset)
  texture.needsUpdate = true
  return texture
}

export async function loadGroundEnvironmentOcclusion(
  document: GroundEnvironmentOcclusionDoc,
): Promise<THREE.DataTexture> {
  if (!/^[0-9a-f]{64}$/i.test(document.sha256)) throw new Error('Invalid ground occlusion digest')
  const bytes = document.sha256.match(/../g)!.map(pair => Number.parseInt(pair, 16))
  const integrity = 'sha256-' + btoa(String.fromCharCode(...bytes))
  const response = await fetch(document.url, { integrity })
  const { resolution, repeat, offset } = document
  if (!response.ok) throw new Error('Ground occlusion asset could not be loaded')
  const visibility = new Uint8Array(await response.arrayBuffer())
  if (!Number.isInteger(resolution) || resolution < 1 || visibility.length !== resolution * resolution) {
    throw new Error('Invalid ground occlusion asset size')
  }
  return makeTexture(visibility, resolution, repeat, offset)
}
