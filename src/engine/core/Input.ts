export class Input {
  readonly keys = new Set<string>()
  readonly mouse = { x: 0, y: 0, dx: 0, dy: 0, down: false, locked: false }
  private readonly canvas: HTMLCanvasElement

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas
    window.addEventListener('keydown', this.onKeyDown)
    window.addEventListener('keyup', this.onKeyUp)
    canvas.addEventListener('pointerdown', this.onPointerDown)
    window.addEventListener('pointerup', this.onPointerUp)
    window.addEventListener('pointermove', this.onPointerMove)
    document.addEventListener('pointerlockchange', this.onLockChange)
  }

  dispose(): void {
    window.removeEventListener('keydown', this.onKeyDown)
    window.removeEventListener('keyup', this.onKeyUp)
    this.canvas.removeEventListener('pointerdown', this.onPointerDown)
    window.removeEventListener('pointerup', this.onPointerUp)
    window.removeEventListener('pointermove', this.onPointerMove)
    document.removeEventListener('pointerlockchange', this.onLockChange)
  }

  endFrame(): void {
    this.mouse.dx = 0
    this.mouse.dy = 0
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
    if (e.code === 'Tab') e.preventDefault()
  }

  private onKeyUp = (e: KeyboardEvent): void => {
    this.keys.delete(e.code)
  }

  private onPointerDown = (e: PointerEvent): void => {
    if (e.button !== 0) return
    this.mouse.down = true
    if (document.pointerLockElement !== this.canvas) {
      void this.canvas.requestPointerLock()
    }
  }

  private onPointerUp = (): void => {
    this.mouse.down = false
  }

  private onPointerMove = (e: PointerEvent): void => {
    this.mouse.x = e.clientX
    this.mouse.y = e.clientY
    if (this.mouse.locked) {
      this.mouse.dx += e.movementX
      this.mouse.dy += e.movementY
    }
  }

  private onLockChange = (): void => {
    this.mouse.locked = document.pointerLockElement === this.canvas
  }
}
