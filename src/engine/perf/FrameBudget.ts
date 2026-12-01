export type QualityTier = 'ultra' | 'high' | 'balanced' | 'fast'

export type QualitySettings = {
  tier: QualityTier
  pixelRatioCap: number
  bloom: boolean
  smaa: boolean
  grain: boolean
  shadows: boolean
  particles: boolean
  gtao: boolean
  ssr: boolean
  targetFps: number
}

const TIERS: Record<QualityTier, Omit<QualitySettings, 'tier'>> = {
  ultra: {
    pixelRatioCap: 2,
    bloom: true,
    smaa: true,
    grain: true,
    shadows: true,
    particles: true,
    gtao: true,
    ssr: true,
    targetFps: 60,
  },
  high: {
    pixelRatioCap: 1.75,
    bloom: true,
    smaa: true,
    grain: true,
    shadows: true,
    particles: true,
    gtao: false,
    ssr: true,
    targetFps: 60,
  },
  balanced: {
    pixelRatioCap: 1.25,
    bloom: true,
    smaa: true,
    grain: false,
    shadows: true,
    particles: true,
    gtao: false,
    ssr: false,
    targetFps: 60,
  },
  fast: {
    pixelRatioCap: 1,
    bloom: false,
    smaa: false,
    grain: false,
    shadows: false,
    particles: false,
    gtao: false,
    ssr: false,
    targetFps: 90,
  },
}

/** Keeps frame time under budget — drops post/DPR before gameplay stalls. */
export class FrameBudget {
  /** Default balanced — agent demos stay fast; ultra via set_quality. */
  settings: QualitySettings = { tier: 'balanced', ...TIERS.balanced }
  auto = true
  private lowFrames = 0
  private highFrames = 0
  private readonly order: QualityTier[] = ['ultra', 'high', 'balanced', 'fast']

  setTier(tier: QualityTier, auto = false): QualitySettings {
    this.auto = auto
    this.settings = { tier, ...TIERS[tier] }
    this.lowFrames = 0
    this.highFrames = 0
    return this.settings
  }

  /** Call each frame with current fps. Returns settings if tier changed. */
  sample(fps: number): QualitySettings | null {
    if (!this.auto || fps <= 0) return null
    const target = this.settings.targetFps
    if (fps < target * 0.72) {
      this.lowFrames++
      this.highFrames = 0
      if (this.lowFrames > 45) {
        this.lowFrames = 0
        const i = this.order.indexOf(this.settings.tier)
        if (i < this.order.length - 1) return this.setTier(this.order[i + 1]!, true)
      }
    } else if (fps > target * 0.95) {
      this.highFrames++
      this.lowFrames = 0
      if (this.highFrames > 120) {
        this.highFrames = 0
        const i = this.order.indexOf(this.settings.tier)
        if (i > 0) return this.setTier(this.order[i - 1]!, true)
      }
    } else {
      this.lowFrames = 0
      this.highFrames = 0
    }
    return null
  }
}
