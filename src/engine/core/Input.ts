import type { GamepadInput } from './GamepadInput'

type ButtonPress = {
  code: string
  observed: boolean
  released: boolean
}

export class Input {
  readonly keys = new Set<string>()
  gamepad?: GamepadInput
  readonly mouse = { x: 0, y: 0, dx: 0, dy: 0, down: false, locked: false }
  private lookPointer?: { id: number; x: number; y: number }
  private readonly presses = new Map<number, ButtonPress>()
  private readonly activations = new Set<string>()

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly touchControls?: HTMLElement | null,
  ) {
    window.addEventListener('keydown', this.onKeyDown)
    window.addEventListener('keyup', this.onKeyUp)
    canvas.addEventListener('pointerdown', this.onPointerDown)
    touchControls?.addEventListener('pointerdown', this.onControlDown)
    touchControls?.addEventListener('click', this.onControlClick)
    window.addEventListener('pointerup', this.onPointerUp)
    window.addEventListener('pointercancel', this.onPointerCancel)
    window.addEventListener('lostpointercapture', this.onPointerCancel)
    window.addEventListener('pointermove', this.onPointerMove)
    window.addEventListener('blur', this.resetTouch)
    document.addEventListener('visibilitychange', this.onVisibilityChange)
    document.addEventListener('pointerlockchange', this.onLockChange)
  }

  dispose(): void {
    window.removeEventListener('keydown', this.onKeyDown)
    window.removeEventListener('keyup', this.onKeyUp)
    this.canvas.removeEventListener('pointerdown', this.onPointerDown)
    this.touchControls?.removeEventListener('pointerdown', this.onControlDown)
    this.touchControls?.removeEventListener('click', this.onControlClick)
    window.removeEventListener('pointerup', this.onPointerUp)
    window.removeEventListener('pointercancel', this.onPointerCancel)
    window.removeEventListener('lostpointercapture', this.onPointerCancel)
    window.removeEventListener('pointermove', this.onPointerMove)
    window.removeEventListener('blur', this.resetTouch)
    document.removeEventListener('visibilitychange', this.onVisibilityChange)
    document.removeEventListener('pointerlockchange', this.onLockChange)
    this.resetTouch()
  }

  endFrame(): void {
    this.mouse.dx = 0
    this.mouse.dy = 0
    for (const [id, press] of this.presses) {
      if (press.released) this.presses.delete(id)
      else press.observed = true
    }
    this.activations.clear()
  }

  pressed(code: string): boolean {
    if (this.keys.has(code) || this.activations.has(code)) return true
    if (
      (code === 'Space' && this.gamepad?.jump) ||
      (code === 'ShiftLeft' && this.gamepad?.sprint) ||
      (code === 'ControlLeft' && this.gamepad?.descend)
    ) return true
    for (const press of this.presses.values()) {
      if (press.code === code) return true
    }
    return false
  }

  /** Agent/playtest: hold a key code for N frames (or until release). */
  injectKey(code: string, down = true): void {
    if (down) this.keys.add(code)
    else this.keys.delete(code)
  }

  injectLook(dx: number, dy: number): void {
    this.mouse.dx += dx
    this.mouse.dy += dy
  }

  private onKeyDown = (e: KeyboardEvent): void => {
    if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return
    this.keys.add(e.code)
  }

  private onKeyUp = (e: KeyboardEvent): void => {
    this.keys.delete(e.code)
  }

  private onPointerDown = (e: PointerEvent): void => {
    if (e.button !== 0) return
    if (e.pointerType === 'touch' || e.pointerType === 'pen') {
      if (!this.lookPointer) {
        this.canvas.setPointerCapture(e.pointerId)
        this.lookPointer = { id: e.pointerId, x: e.clientX, y: e.clientY }
      }
      return
    }
    this.mouse.down = true
    if (document.pointerLockElement !== this.canvas) {
      void this.canvas.requestPointerLock?.()?.catch(() => {})
    }
  }

  private onControlDown = (e: PointerEvent): void => {
    if (e.button !== 0 || !(e.target instanceof HTMLButtonElement)) return
    const code = e.target.dataset.key
    if (!code) return
    e.target.setPointerCapture(e.pointerId)
    this.presses.set(e.pointerId, { code, observed: false, released: false })
  }

  private onControlClick = (e: MouseEvent): void => {
    if (e.detail !== 0 || !(e.target instanceof HTMLButtonElement)) return
    const code = e.target.dataset.key
    if (code) this.activations.add(code)
  }

  private onPointerUp = (e: PointerEvent): void => {
    if (e.pointerType === 'mouse') this.mouse.down = false
    if (this.lookPointer?.id === e.pointerId) this.lookPointer = undefined
    const press = this.presses.get(e.pointerId)
    if (press?.observed) this.presses.delete(e.pointerId)
    // Keep a tap shorter than a frame long enough for the controller to read it.
    else if (press) press.released = true
  }

  private onPointerCancel = (e: PointerEvent): void => {
    if (e.pointerType === 'mouse') this.mouse.down = false
    if (this.lookPointer?.id === e.pointerId) this.lookPointer = undefined
    if (e.type === 'pointercancel' || !this.presses.get(e.pointerId)?.released) {
      this.presses.delete(e.pointerId)
    }
  }

  private onPointerMove = (e: PointerEvent): void => {
    if (this.lookPointer?.id === e.pointerId) {
      const look = this.lookPointer
      this.injectLook(e.clientX - look.x, e.clientY - look.y)
      look.x = e.clientX
      look.y = e.clientY
    } else if (e.pointerType === 'mouse') {
      this.mouse.x = e.clientX
      this.mouse.y = e.clientY
      if (this.mouse.locked) this.injectLook(e.movementX, e.movementY)
    }
  }

  private resetTouch = (): void => {
    this.lookPointer = undefined
    this.presses.clear()
    this.activations.clear()
  }

  private onVisibilityChange = (): void => {
    if (document.hidden) this.resetTouch()
  }

  private onLockChange = (): void => {
    this.mouse.locked = document.pointerLockElement === this.canvas
  }
}
