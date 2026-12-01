import * as THREE from 'three'

export class ParticleField {
  readonly points: THREE.Points
  private readonly velocities: Float32Array
  private readonly positions: Float32Array

  constructor(count = 500, color: THREE.ColorRepresentation = '#3de0c5') {
    this.positions = new Float32Array(count * 3)
    this.velocities = new Float32Array(count * 3)
    for (let i = 0; i < count; i++) {
      this.positions[i * 3] = (Math.random() - 0.5) * 70
      this.positions[i * 3 + 1] = Math.random() * 28
      this.positions[i * 3 + 2] = (Math.random() - 0.5) * 70
      this.velocities[i * 3] = (Math.random() - 0.5) * 0.4
      this.velocities[i * 3 + 1] = 0.2 + Math.random() * 0.8
      this.velocities[i * 3 + 2] = (Math.random() - 0.5) * 0.4
    }
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(this.positions, 3))
    const mat = new THREE.PointsMaterial({
      color,
      size: 0.08,
      transparent: true,
      opacity: 0.75,
      depthWrite: false,
      blending: THREE.AdditiveBlending,
      sizeAttenuation: true,
    })
    this.points = new THREE.Points(geo, mat)
    this.points.name = 'particles'
    this.points.frustumCulled = false
  }

  setColor(color: THREE.ColorRepresentation): void {
    ;(this.points.material as THREE.PointsMaterial).color.set(color)
  }

  update(dt: number): void {
    const pos = this.positions
    const vel = this.velocities
    for (let i = 0; i < pos.length; i += 3) {
      pos[i]! += vel[i]! * dt
      pos[i + 1]! += vel[i + 1]! * dt
      pos[i + 2]! += vel[i + 2]! * dt
      if (pos[i + 1]! > 30) {
        pos[i]! = (Math.random() - 0.5) * 70
        pos[i + 1]! = 0
        pos[i + 2]! = (Math.random() - 0.5) * 70
      }
    }
    ;(this.points.geometry.attributes.position as THREE.BufferAttribute).needsUpdate = true
  }
}
