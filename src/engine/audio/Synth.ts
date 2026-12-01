/** Tiny WebAudio synth — no assets required. */

export class Synth {
  private ctx: AudioContext | null = null

  get context(): AudioContext | null {
    return this.ctx
  }

  /** Create/resume AudioContext (call from user gesture or intentional SFX). */
  ensureContext(): AudioContext {
    return this.ensure()
  }

  private ensure(): AudioContext {
    if (!this.ctx) this.ctx = new AudioContext()
    if (this.ctx.state === 'suspended') void this.ctx.resume()
    return this.ctx
  }

  tone(freq: number, dur = 0.08, type: OscillatorType = 'sine', gain = 0.04): void {
    const ctx = this.ensure()
    const osc = ctx.createOscillator()
    const g = ctx.createGain()
    osc.type = type
    osc.frequency.value = freq
    g.gain.value = gain
    g.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + dur)
    osc.connect(g)
    g.connect(ctx.destination)
    osc.start()
    osc.stop(ctx.currentTime + dur)
  }

  blip(): void {
    this.tone(880, 0.05, 'triangle', 0.03)
  }

  thump(): void {
    this.tone(90, 0.12, 'sine', 0.06)
  }

  chime(): void {
    this.tone(660, 0.1, 'sine', 0.035)
    setTimeout(() => this.tone(990, 0.1, 'sine', 0.025), 40)
  }
}
