import * as THREE from 'three'
import type { World } from '../ecs/World'
import { createPrefab, pickPrefab, type PrefabKind } from './Prefabs'
import { MOODS, type Mood } from '../render/Environment'

export type ComposeResult = {
  message: string
  mood?: Mood
  spawned: number
}

export type ComposeContext = {
  scene: THREE.Scene
  world: World
  accent: THREE.Color
  onMood?: (mood: Mood) => void
}

function countFromPrompt(p: string, fallback = 5): number {
  const m = p.match(/\b(\d{1,2})\b/)
  if (m) return Math.max(1, Math.min(24, Number(m[1])))
  if (/few|some/.test(p)) return 3
  if (/many|field|garden|city|crowd/.test(p)) return 12
  if (/one|single|a |an /.test(p)) return 1
  return fallback
}

function ringPositions(n: number, radius: number): THREE.Vector3[] {
  const out: THREE.Vector3[] = []
  for (let i = 0; i < n; i++) {
    const a = (i / n) * Math.PI * 2 + Math.random() * 0.2
    const r = radius * (0.55 + Math.random() * 0.55)
    out.push(new THREE.Vector3(Math.cos(a) * r, 0, Math.sin(a) * r))
  }
  return out
}

function detectMood(p: string): Mood | undefined {
  if (/neon|cyber|rain city|night city/.test(p)) return MOODS.neon
  if (/storm|thunder|rain|bleak/.test(p)) return MOODS.storm
  if (/ember|lava|fire|volcan|molten/.test(p)) return MOODS.ember
  if (/crystal|ice|aurora|frost/.test(p)) return MOODS.crystal
  if (/dusk|sunset|golden|twilight/.test(p)) return MOODS.dusk
  return undefined
}

function accentFromPrompt(p: string, fallback: THREE.Color): THREE.Color {
  if (/gold|amber|sunset/.test(p)) return new THREE.Color('#f4c95f')
  if (/teal|cyan|neon|aqua/.test(p)) return new THREE.Color('#3de0c5')
  if (/crimson|red|ember|fire/.test(p)) return new THREE.Color('#ff6b4a')
  if (/blue|ice|storm/.test(p)) return new THREE.Color('#9ec9ff')
  if (/violet|purple|magenta/.test(p)) return new THREE.Color('#d08cff')
  return fallback.clone()
}

function spawnKind(
  ctx: ComposeContext,
  kind: PrefabKind,
  accent: THREE.ColorRepresentation,
  pos: THREE.Vector3,
  scale: number,
  spin = true,
): void {
  const object = createPrefab(kind, accent, scale)
  object.position.copy(pos)
  object.rotation.y = Math.random() * Math.PI * 2
  ctx.scene.add(object)
  const phase = Math.random() * Math.PI * 2
  ctx.world.add({
    name: kind,
    tags: new Set(['prop', 'ai', kind]),
    object,
    update: spin
      ? (dt, _w) => {
          object.rotation.y += dt * 0.35
          object.position.y = pos.y + Math.sin(performance.now() * 0.001 + phase) * 0.15
        }
      : undefined,
  })
}

/**
 * Offline AI composer — deterministic intent parsing with rich prefab generation.
 * Swap `compose` body for an LLM call later; keep this as the zero-key fallback.
 */
export function compose(prompt: string, ctx: ComposeContext): ComposeResult {
  const p = prompt.trim().toLowerCase()
  if (!p) return { message: 'Describe a scene — materials, mood, and forms.', spawned: 0 }

  if (/^(help|\?|commands)$/.test(p)) {
    return {
      message:
        'Try moods (neon / storm / ember / crystal / dusk), forms (monoliths, crystals, orbs, towers, arches, drones), or “clear”.',
      spawned: 0,
    }
  }

  if (/clear|reset|empty/.test(p)) {
    ctx.world.clear((e) => e.tags.has('ai') || e.tags.has('prop'))
    return { message: 'Cleared AI-authored props. Environment kept.', spawned: 0 }
  }

  const mood = detectMood(p)
  if (mood) ctx.onMood?.(mood)

  const accent = accentFromPrompt(p, ctx.accent)
  ctx.accent.copy(accent)

  if (/only mood|just (the )?lighting|atmosphere only|recolor/.test(p) && mood) {
    return { message: `Mood set to ${mood.name}.`, mood, spawned: 0 }
  }

  const kind = pickPrefab(p)
  const n = countFromPrompt(p, /garden|city|field/.test(p) ? 10 : 5)
  const radius = /city|garden|field/.test(p) ? 18 : 10
  const positions = ringPositions(n, radius)
  const baseScale = /giant|huge|massive/.test(p) ? 1.8 : /tiny|mini|small/.test(p) ? 0.55 : 1

  for (const pos of positions) {
    const scale = baseScale * (0.75 + Math.random() * 0.6)
    spawnKind(ctx, kind, accent, pos, scale, kind !== 'arch' && kind !== 'monolith')
  }

  // Ambient drones for "city" / "alive" prompts
  let extra = 0
  if (/city|alive|busy|patrol/.test(p)) {
    for (let i = 0; i < 4; i++) {
      const pos = new THREE.Vector3((Math.random() - 0.5) * 24, 2 + Math.random() * 3, (Math.random() - 0.5) * 24)
      spawnKind(ctx, 'drone', accent, pos, 0.8 + Math.random() * 0.4, true)
      extra++
    }
  }

  const moodBit = mood ? ` · mood ${mood.name}` : ''
  return {
    message: `Composed ${n + extra}× ${kind}${moodBit}.`,
    mood,
    spawned: n + extra,
  }
}
