import * as THREE from 'three'
import type { World } from '../ecs/World'
import type { TriXZ } from './TriangleRaster'

const _vA = new THREE.Vector3()
const _vB = new THREE.Vector3()
const _vC = new THREE.Vector3()
const _ab = new THREE.Vector3()
const _ac = new THREE.Vector3()
const _n = new THREE.Vector3()

/** Extract world-space triangles from prop meshes (skip tiny / drone / orb). */
export function collectWorldTriangles(world: World): TriXZ[] {
  const out: TriXZ[] = []
  for (const e of world.values()) {
    if (!e.tags.has('prop')) continue
    if (e.tags.has('drone') || e.tags.has('orb')) continue
    e.object.updateWorldMatrix(true, true)
    e.object.traverse((obj) => {
      const mesh = obj as THREE.Mesh
      if (!mesh.isMesh || !mesh.geometry) return
      const geo = mesh.geometry as THREE.BufferGeometry
      const pos = geo.attributes.position
      if (!pos) return
      const idx = geo.index
      const matrix = mesh.matrixWorld
      const push = (ia: number, ib: number, ic: number) => {
        _vA.fromBufferAttribute(pos, ia).applyMatrix4(matrix)
        _vB.fromBufferAttribute(pos, ib).applyMatrix4(matrix)
        _vC.fromBufferAttribute(pos, ic).applyMatrix4(matrix)
        _ab.subVectors(_vB, _vA)
        _ac.subVectors(_vC, _vA)
        _n.crossVectors(_ab, _ac)
        if (_n.lengthSq() < 1e-8) return
        out.push({
          ax: _vA.x,
          ay: _vA.y,
          az: _vA.z,
          bx: _vB.x,
          by: _vB.y,
          bz: _vB.z,
          cx: _vC.x,
          cy: _vC.y,
          cz: _vC.z,
        })
      }
      if (idx) {
        for (let i = 0; i < idx.count; i += 3) {
          push(idx.getX(i)!, idx.getX(i + 1)!, idx.getX(i + 2)!)
        }
      } else {
        for (let i = 0; i < pos.count; i += 3) push(i, i + 1, i + 2)
      }
    })
  }
  return out
}
