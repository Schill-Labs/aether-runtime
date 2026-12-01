import * as THREE from 'three'
import type { Input } from './Input'

export class FlyCamera {
  readonly camera: THREE.PerspectiveCamera
  readonly position = new THREE.Vector3(0, 4.5, 14)
  yaw = 0.15
  pitch = -0.18
  speed = 10
  lookSensitivity = 0.0022

  private readonly forward = new THREE.Vector3()
  private readonly right = new THREE.Vector3()
  private readonly wish = new THREE.Vector3()

  constructor(aspect = 1) {
    this.camera = new THREE.PerspectiveCamera(65, aspect, 0.1, 400)
    this.sync()
  }

  setAspect(aspect: number): void {
    this.camera.aspect = aspect
    this.camera.updateProjectionMatrix()
  }

  update(dt: number, input: Input): void {
    if (input.mouse.dx || input.mouse.dy) {
      this.yaw -= input.mouse.dx * this.lookSensitivity
      this.pitch -= input.mouse.dy * this.lookSensitivity
      this.pitch = Math.max(-1.45, Math.min(1.45, this.pitch))
    }

    this.forward.set(-Math.sin(this.yaw), 0, -Math.cos(this.yaw))
    this.right.set(Math.cos(this.yaw), 0, -Math.sin(this.yaw))
    this.wish.set(0, 0, 0)

    if (input.pressed('KeyW')) this.wish.add(this.forward)
    if (input.pressed('KeyS')) this.wish.sub(this.forward)
    if (input.pressed('KeyD')) this.wish.add(this.right)
    if (input.pressed('KeyA')) this.wish.sub(this.right)
    if (input.pressed('Space')) this.wish.y += 1
    if (input.pressed('ControlLeft') || input.pressed('KeyC')) this.wish.y -= 1

    const pad = input.gamepad
    if (pad) {
      this.wish.addScaledVector(this.forward, pad.forward)
      this.wish.addScaledVector(this.right, pad.strafe)
    }
    if (this.wish.lengthSq() > 1) this.wish.normalize()
    const sprint = input.pressed('ShiftLeft') || input.pressed('ShiftRight') ? 2.2 : 1
    this.position.addScaledVector(this.wish, this.speed * sprint * dt)
    this.position.y = Math.max(0.6, this.position.y)
    this.sync()
  }

  private sync(): void {
    this.camera.position.copy(this.position)
    this.camera.rotation.order = 'YXZ'
    this.camera.rotation.y = this.yaw
    this.camera.rotation.x = this.pitch
  }
}
