import * as THREE from 'three'
import type { Input } from './Input'
import type { FlyCamera } from './FlyCamera'

/** Grounded FPS-style mover — optional mode vs free fly. */
export class CharacterController {
  enabled = false
  readonly position = new THREE.Vector3(0, 1.7, 10)
  velocityY = 0
  speed = 8
  sprintMul = 1.8
  jumpSpeed = 7
  gravity = -22
  eyeHeight = 1.7
  radius = 0.35

  private readonly wish = new THREE.Vector3()
  private readonly forward = new THREE.Vector3()
  private readonly right = new THREE.Vector3()

  bindToFly(fly: FlyCamera): void {
    this.position.copy(fly.position)
    this.position.y = Math.max(this.eyeHeight, this.position.y)
  }

  syncCamera(fly: FlyCamera): void {
    fly.position.copy(this.position)
  }

  update(dt: number, input: Input, fly: FlyCamera): void {
    if (!this.enabled) {
      fly.update(dt, input)
      return
    }

    if (input.mouse.dx || input.mouse.dy) {
      fly.yaw -= input.mouse.dx * fly.lookSensitivity
      fly.pitch -= input.mouse.dy * fly.lookSensitivity
      fly.pitch = Math.max(-1.45, Math.min(1.45, fly.pitch))
    }

    this.forward.set(-Math.sin(fly.yaw), 0, -Math.cos(fly.yaw))
    this.right.set(Math.cos(fly.yaw), 0, -Math.sin(fly.yaw))
    this.wish.set(0, 0, 0)
    if (input.pressed('KeyW')) this.wish.add(this.forward)
    if (input.pressed('KeyS')) this.wish.sub(this.forward)
    if (input.pressed('KeyD')) this.wish.add(this.right)
    if (input.pressed('KeyA')) this.wish.sub(this.right)
    const pad = input.gamepad
    if (pad) {
      this.wish.addScaledVector(this.forward, pad.forward)
      this.wish.addScaledVector(this.right, pad.strafe)
    }
    if (this.wish.lengthSq() > 1) this.wish.normalize()

    const sprint = input.pressed('ShiftLeft') || input.pressed('ShiftRight') ? this.sprintMul : 1
    this.position.addScaledVector(this.wish, this.speed * sprint * dt)

    const grounded = this.position.y <= this.eyeHeight + 0.001
    if (grounded) {
      this.position.y = this.eyeHeight
      this.velocityY = input.pressed('Space') ? this.jumpSpeed : 0
    } else {
      this.velocityY += this.gravity * dt
    }
    this.position.y = Math.max(this.eyeHeight, this.position.y + this.velocityY * dt)
    if (this.position.y === this.eyeHeight) this.velocityY = 0

    this.syncCamera(fly)
    fly.camera.position.copy(fly.position)
    fly.camera.rotation.order = 'YXZ'
    fly.camera.rotation.y = fly.yaw
    fly.camera.rotation.x = fly.pitch
  }
}
