import { Synth } from './Synth'

export type BusChannel = 'master' | 'sfx' | 'ui' | 'music' | 'ambience'

/** Gain graph + spatial one-shots via PannerNode. */
export class AudioBus {
  readonly synth = new Synth()
  private readonly gains: Record<BusChannel, number> = {
    master: 1,
    sfx: 1,
    ui: 0.8,
    music: 0.6,
    ambience: 0.5,
  }
  private listenerPos = { x: 0, y: 0, z: 0 }

  setGain(channel: BusChannel, value: number): void {
    this.gains[channel] = Math.max(0, Math.min(1, value))
  }

  getGain(channel: BusChannel): number {
    return this.gains[channel]
  }

  /** Keep listener at camera for distance attenuation. */
  setListener(x: number, y: number, z: number): void {
    this.listenerPos = { x, y, z }
    const ctx = this.synth.context
    if (!ctx) return
    const l = ctx.listener
    if ('positionX' in l) {
      l.positionX.value = x
      l.positionY.value = y
      l.positionZ.value = z
    }
  }

  play(name: 'blip' | 'thump' | 'chime', channel: BusChannel = 'sfx'): boolean {
    const g = this.gains.master * this.gains[channel]
    if (g <= 0.001) return true
    if (name === 'blip') this.synth.blip()
    else if (name === 'thump') this.synth.thump()
    else if (name === 'chime') this.synth.chime()
    else return false
    return true
  }

  /** Distance-attenuated one-shot at world position. */
  playAt(
    name: 'blip' | 'thump' | 'chime',
    x: number,
    y: number,
    z: number,
    channel: BusChannel = 'sfx',
  ): boolean {
    const g = this.gains.master * this.gains[channel]
    if (g <= 0.001) return true
    const ctx = this.synth.ensureContext()
    if (!ctx) return true

    const dist = Math.hypot(x - this.listenerPos.x, y - this.listenerPos.y, z - this.listenerPos.z)
    // Soft gate far sounds
    if (dist > 60) return true

    const osc = ctx.createOscillator()
    const gain = ctx.createGain()
    const panner = ctx.createPanner()
    panner.panningModel = 'HRTF'
    panner.distanceModel = 'inverse'
    panner.refDistance = 2
    panner.maxDistance = 48
    panner.rolloffFactor = 1.2
    if ('positionX' in panner) {
      panner.positionX.value = x
      panner.positionY.value = y
      panner.positionZ.value = z
    }

    const now = ctx.currentTime
    const freq = name === 'chime' ? 880 : name === 'blip' ? 660 : 120
    osc.type = name === 'thump' ? 'sine' : 'triangle'
    osc.frequency.setValueAtTime(freq, now)
    gain.gain.setValueAtTime(0.0001, now)
    gain.gain.exponentialRampToValueAtTime(0.18 * g, now + 0.02)
    gain.gain.exponentialRampToValueAtTime(0.0001, now + (name === 'thump' ? 0.35 : 0.18))
    osc.connect(gain)
    gain.connect(panner)
    panner.connect(ctx.destination)
    osc.start(now)
    osc.stop(now + 0.4)
    return true
  }

  snapshot() {
    return { ...this.gains, listener: { ...this.listenerPos } }
  }
}
