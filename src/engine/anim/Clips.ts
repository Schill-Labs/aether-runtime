export type AnimSample = {
  yaw?: number
  y?: number
  scale?: number
}

export type AnimClip = {
  name: string
  duration: number
  samples: (t: number) => AnimSample
}

function wrap01(t: number, dur: number, looping: boolean): number {
  if (dur <= 0) return 0
  if (looping) return ((t % dur) + dur) % dur / dur
  return Math.min(1, Math.max(0, t / dur))
}

export const CLIPS: Record<string, AnimClip> = {
  idle_bob: {
    name: 'idle_bob',
    duration: 2,
    samples: (t) => ({ y: Math.sin(t * Math.PI * 2) * 0.2 }),
  },
  spin: {
    name: 'spin',
    duration: 4,
    samples: (t) => ({ yaw: t * Math.PI * 2 }),
  },
  pulse: {
    name: 'pulse',
    duration: 1.5,
    samples: (t) => {
      const s = 1 + Math.sin(t * Math.PI * 2) * 0.12
      return { scale: s }
    },
  },
  orbit_yaw: {
    name: 'orbit_yaw',
    duration: 8,
    samples: (t) => ({ yaw: t * Math.PI * 2 }),
  },
}

export function sampleClip(
  name: string,
  time: number,
  looping: boolean,
): AnimSample | null {
  const clip = CLIPS[name]
  if (!clip) return null
  const u = wrap01(time, clip.duration, looping)
  return clip.samples(u)
}

export function listClips(): string[] {
  return Object.keys(CLIPS)
}
