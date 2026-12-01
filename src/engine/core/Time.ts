export class Time {
  elapsed = 0
  delta = 0
  fixedDelta = 1 / 60
  alpha = 0
  fps = 0
  /** When true, wall clock does not advance sim — agents step explicitly. */
  paused = false

  private acc = 0
  private frames = 0
  private fpsTimer = 0
  private last = performance.now()

  tick(now = performance.now()): number {
    const wall = Math.min(0.05, (now - this.last) / 1000)
    this.last = now
    this.frames++
    this.fpsTimer += wall
    if (this.fpsTimer >= 0.5) {
      this.fps = Math.round(this.frames / this.fpsTimer)
      this.frames = 0
      this.fpsTimer = 0
    }
    if (this.paused) {
      this.delta = 0
      return 0
    }
    this.delta = wall
    this.elapsed += this.delta
    this.acc += this.delta
    return this.delta
  }

  /** Advance exactly `seconds` of sim time (for deterministic agent tests). */
  stepSeconds(seconds: number): number {
    const s = Math.max(0, Math.min(2, seconds))
    this.delta = s
    this.elapsed += s
    this.acc += s
    return s
  }

  consumeFixedSteps(max = 5): number {
    let steps = 0
    while (this.acc >= this.fixedDelta && steps < max) {
      this.acc -= this.fixedDelta
      steps++
    }
    this.alpha = this.acc / this.fixedDelta
    return steps
  }
}
