import * as THREE from 'three'

const _obj = new THREE.Object3D()
const _color = new THREE.Color()
const _m = new THREE.Matrix4()
const _p = new THREE.Vector3()
const _q = new THREE.Quaternion()
const _s = new THREE.Vector3()

/** Single-draw-call crowd — Bevy-style batching for agent burst spawns. */
export class InstancedField {
  readonly mesh: THREE.InstancedMesh
  readonly capacity: number
  count = 0
  private readonly phases: Float32Array
  private readonly speeds: Float32Array
  private readonly baseY: Float32Array
  private readonly baseX: Float32Array
  private readonly baseZ: Float32Array
  private readonly baseS: Float32Array
  private readonly baseYaw: Float32Array
  private frame = 0

  constructor(capacity: number, accent: THREE.ColorRepresentation) {
    this.capacity = capacity
    const geo = new THREE.IcosahedronGeometry(0.45, 1)
    const mat = new THREE.MeshStandardMaterial({
      color: '#1a2430',
      metalness: 0.85,
      roughness: 0.22,
      emissive: accent,
      emissiveIntensity: 0.55,
    })
    this.mesh = new THREE.InstancedMesh(geo, mat, capacity)
    this.mesh.castShadow = true
    this.mesh.receiveShadow = true
    this.mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage)
    this.mesh.count = 0
    this.mesh.frustumCulled = true
    this.mesh.name = 'instanced-field'
    this.phases = new Float32Array(capacity)
    this.speeds = new Float32Array(capacity)
    this.baseY = new Float32Array(capacity)
    this.baseX = new Float32Array(capacity)
    this.baseZ = new Float32Array(capacity)
    this.baseS = new Float32Array(capacity)
    this.baseYaw = new Float32Array(capacity)
  }

  setAccent(color: THREE.ColorRepresentation): void {
    const mat = this.mesh.material as THREE.MeshStandardMaterial
    mat.emissive.set(color)
  }

  /** Pack N instances in a ring. Returns how many were written. */
  fill(n: number, radius = 16, accent?: THREE.ColorRepresentation): number {
    const count = Math.min(n, this.capacity)
    this.count = count
    this.mesh.count = count
    if (accent) this.setAccent(accent)
    for (let i = 0; i < count; i++) {
      const a = (i / count) * Math.PI * 2
      const r = radius * (0.35 + ((i * 417) % 100) / 100)
      const x = Math.cos(a) * r
      const z = Math.sin(a) * r
      const y = 0.6 + ((i * 91) % 40) / 20
      const s = 0.55 + ((i * 53) % 50) / 80
      this.phases[i] = ((i * 19) % 100) / 16
      this.speeds[i] = 0.6 + ((i * 7) % 40) / 40
      this.baseY[i] = y
      this.baseX[i] = x
      this.baseZ[i] = z
      this.baseS[i] = s
      this.baseYaw[i] = a
      _obj.position.set(x, y, z)
      _obj.scale.setScalar(s)
      _obj.rotation.set(0, a, 0)
      _obj.updateMatrix()
      this.mesh.setMatrixAt(i, _obj.matrix)
      _color.setHSL((i / count) * 0.08 + 0.08, 0.7, 0.55)
      this.mesh.setColorAt(i, _color)
    }
    this.mesh.instanceMatrix.needsUpdate = true
    if (this.mesh.instanceColor) this.mesh.instanceColor.needsUpdate = true
    return count
  }

  clear(): void {
    this.count = 0
    this.mesh.count = 0
  }

  /** Cheap undo: re-show previously filled instances without rebuilding matrices. */
  restoreCount(n: number): number {
    const count = Math.min(Math.max(0, n | 0), this.capacity)
    this.count = count
    this.mesh.count = count
    return count
  }

  /**
   * Animate instances. Crowds (>2k) update every other frame and skip getMatrixAt
   * by reconstructing from SoA bases (agent burst path must stay cheap).
   */
  update(t: number): void {
    if (this.count === 0) return
    this.frame++
    const stride = this.count > 8000 ? 3 : this.count > 2000 ? 2 : 1
    if (this.frame % stride !== 0) return

    const n = this.count
    for (let i = 0; i < n; i++) {
      const yaw = this.baseYaw[i]! + t * 0.35 * this.speeds[i]!
      _p.set(
        this.baseX[i]!,
        this.baseY[i]! + Math.sin(t * this.speeds[i]! + this.phases[i]!) * 0.22,
        this.baseZ[i]!,
      )
      _q.setFromAxisAngle(_up, yaw)
      _s.setScalar(this.baseS[i]!)
      _m.compose(_p, _q, _s)
      this.mesh.setMatrixAt(i, _m)
    }
    this.mesh.instanceMatrix.needsUpdate = true
  }
}

const _up = new THREE.Vector3(0, 1, 0)
