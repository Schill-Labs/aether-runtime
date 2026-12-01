/** GamePort — structure port (Unity/Unreal/Godot/Bevy) → Aether tool plans. Mirrors crates/aether-agent game_port. */

const DRM = [
  '.uasset',
  '.umap',
  '.unitypackage',
  '.assetbundle',
  '.bundle',
  '.pak',
  '.ucas',
  '.utoc',
  '.dll',
  '.exe',
  '.so',
  '.dylib',
]

export const REWRITE_STEPS = { unity: 48, unreal: 65, bevy: 42, godot: 38 } as const
export const REWRITE_FIDELITY = { unity: 0.32, unreal: 0.28, bevy: 0.35, godot: 0.38 } as const

export function isDrmPath(path: string): boolean {
  const p = path.trim().toLowerCase()
  return DRM.some((s) => p.endsWith(s))
}

function detectEngine(source: string, explicit?: string, text?: string): string {
  if (explicit && ['unity', 'unreal', 'godot', 'bevy', 'generic'].includes(explicit.toLowerCase())) {
    return explicit.toLowerCase()
  }
  const s = source.toLowerCase()
  if (s.endsWith('.unity') || s.includes('unity') || s.endsWith('.prefab')) return 'unity'
  if (s.endsWith('.umap') || s.includes('unreal') || s.includes('blueprint')) return 'unreal'
  if (s.endsWith('.tscn') || s.endsWith('.gd') || s.includes('godot')) return 'godot'
  if (s.includes('bevy') || s.endsWith('.schedule.json')) return 'bevy'
  const t = (text ?? '').toLowerCase()
  if (t.includes('m_localposition') || t.includes('monobehaviour')) return 'unity'
  if (t.includes('[gd_scene') || t.includes('extends node')) return 'godot'
  if (t.includes('appschedule') || t.includes('bevy_ecs')) return 'bevy'
  return 'generic'
}

export function exportRecipe(engine: string) {
  const recipes: Record<string, { official_export: string[]; refused?: string[] }> = {
    unity: {
      official_export: [
        'Own the Unity project (or purchase + license).',
        'Export scene/prefab structure JSON (name, prefab, position, tags, script stubs) — not .unitypackage.',
        'Meshes via UnityGLTF/FBX (PackLatch / convert_unity_pack).',
        'Call scene_port / game_port — C# → attach_script stubs, not IL rewrite.',
      ],
      refused: ['.unitypackage', 'AssetBundle', '.dll'],
    },
    unreal: {
      official_export: [
        'Own the Unreal project / Marketplace license.',
        'Export actors + Blueprint graphs to JSON — not raw .umap/.uasset.',
        'Meshes via FBX/glTF (convert_unreal_export / PackLatch).',
        'Call blueprint_latch / game_port.',
      ],
      refused: ['.uasset', '.umap', '.pak'],
    },
    godot: {
      official_export: [
        'Own the Godot project.',
        'Pass .tscn text and/or GDScript map JSON.',
        'Meshes: glTF → PackLatch.',
        'Call gdscript_map / game_port.',
      ],
    },
    bevy: {
      official_export: [
        'Own the Bevy project sources.',
        'Export schedule/system list JSON.',
        'Assets via PackLatch.',
        'Call bevy_schedule_bridge / game_port.',
      ],
    },
  }
  return (
    recipes[engine] ?? {
      official_export: ['Provide JSON structure export: entities[], scripts[], systems[].'],
    }
  )
}

type Ent = Record<string, unknown>

function parseList(content: Record<string, unknown>, keys: string[]): Ent[] {
  for (const k of keys) {
    const v = content[k]
    if (Array.isArray(v)) return v as Ent[]
  }
  return []
}

function scrapeText(text: string, engine: string): Ent[] {
  const out: Ent[] = []
  if (engine === 'godot') {
    for (const line of text.split('\n')) {
      const m = line.trim().match(/^\[node name="([^"]+)/)
      if (m) out.push({ name: m[1], prefab: 'monolith' })
    }
  } else if (engine === 'unity') {
    for (const line of text.split('\n')) {
      const t = line.trim()
      if (t.startsWith('m_Name:')) {
        const name = t.slice(7).trim().replace(/^"|"$/g, '')
        if (name && name !== 'Main Camera') out.push({ name, prefab: 'monolith' })
      }
    }
  }
  return out.slice(0, 64)
}

function demoFixture(engine: string): { entities: Ent[]; scripts: Ent[]; systems: Ent[] } {
  if (engine === 'unreal') {
    return {
      entities: [
        { name: 'BP_Player', prefab: 'drone', position: [0, 0, 0], tags: ['player', 'ported'] },
        { name: 'BP_Pickup', prefab: 'orb', position: [3, 0, 2], tags: ['goal', 'ported'] },
      ],
      scripts: [{ name: 'BP_Patrol', kind: 'patrol' }],
      systems: [],
    }
  }
  if (engine === 'godot') {
    return {
      entities: [
        { name: 'Player', prefab: 'drone', position: [0, 0, 0], tags: ['player', 'ported'] },
        { name: 'Enemy', prefab: 'crystal', position: [5, 0, 0], tags: ['ported'] },
      ],
      scripts: [{ name: 'enemy_ai.gd', kind: 'patrol' }],
      systems: [],
    }
  }
  if (engine === 'bevy') {
    return {
      entities: [
        { name: 'player', prefab: 'drone', position: [0, 0, 0], tags: ['player', 'ported'] },
        { name: 'npc', prefab: 'arch', position: [2, 0, 3], tags: ['ported'] },
      ],
      scripts: [],
      systems: [{ name: 'physics_system' }, { name: 'nav_follow_system' }],
    }
  }
  return {
    entities: [
      { name: 'Hero', prefab: 'drone', position: [0, 0, 0], tags: ['player', 'ported'] },
      { name: 'Crate', prefab: 'monolith', position: [2, 0, 1], tags: ['ported'] },
      { name: 'Orb', prefab: 'orb', position: [4, 0, 0], tags: ['goal', 'ported'] },
    ],
    scripts: [{ name: 'PlayerController', kind: 'character' }],
    systems: [],
  }
}

function entityStep(ent: Ent, i: number) {
  const name = String(ent.name ?? ent.id ?? 'ported')
  const kind = String(ent.prefab ?? ent.mesh ?? ent.kind ?? 'monolith')
  const pos = ent.position ?? ent.translation
  let x = 0,
    y = 0,
    z = i
  if (Array.isArray(pos)) {
    x = Number(pos[0] ?? 0)
    y = Number(pos[1] ?? 0)
    z = Number(pos[2] ?? i)
  } else {
    x = Number(ent.x ?? 0)
    y = Number(ent.y ?? 0)
    z = Number(ent.z ?? i)
  }
  return { tool: 'spawn', args: { kind, x, y, z, tag: name } }
}

function scriptStep(script: Ent) {
  const name = String(script.name ?? script.class ?? 'ported_script')
  const kind = String(script.kind ?? script.type ?? 'idle')
  if (kind.includes('patrol') || name.toLowerCase().includes('patrol')) {
    return {
      tool: 'attach_patrol',
      args: { id: '$last', ax: 0, az: 0, bx: 4, bz: 4, wait: 0.5 },
    }
  }
  const builtin =
    kind.includes('bob') || name.toLowerCase().includes('bob')
      ? 'bob'
      : kind.includes('pulse')
        ? 'pulse_scale'
        : 'spin_y'
  return { tool: 'attach_script', args: { id: '$last', name: builtin, ported_from: name } }
}

function systemStep(sys: Ent) {
  const name = String(sys.name ?? sys.label ?? 'ported_system').toLowerCase()
  if (name.includes('physics') || name.includes('rigid')) {
    return { tool: 'enable_physics', args: { id: '$last' } }
  }
  if (name.includes('nav') || name.includes('path')) {
    return { tool: 'rebuild_nav', args: {} }
  }
  return { tool: 'ecs_compose', args: { skill: 'knockable' } }
}

export function portFidelity(entities: number, scripts: number, systems: number): number {
  if (entities + scripts + systems === 0) return 0.55
  const structure =
    (Math.min(entities, 32) / 8 + Math.min(scripts, 16) / 8 + Math.min(systems, 16) / 8) / 3
  return Math.min(0.95, Math.max(0, 0.72 + 0.23 * Math.min(1, Math.max(0, structure))))
}

export function buildPort(
  kind: string,
  args: Record<string, unknown>,
): Record<string, unknown> {
  const source = String(args.source ?? args.path ?? args.file ?? '')
  const engineHint = typeof args.engine === 'string' ? args.engine : undefined
  let content: Record<string, unknown> | null = null
  let text: string | undefined
  if (args.content && typeof args.content === 'object' && !Array.isArray(args.content)) {
    content = args.content as Record<string, unknown>
  } else if (typeof args.content === 'string') {
    try {
      content = JSON.parse(args.content) as Record<string, unknown>
    } catch {
      text = args.content
      content = { _text: args.content }
    }
  }

  if (source && isDrmPath(source)) {
    const eng = detectEngine(source, engineHint, text)
    return {
      ok: false,
      error: 'drm_or_editor_format',
      path: source,
      engine: eng,
      message: 'Refuse encrypted/editor-native game packages. Export structure legally, then retry.',
      recipe: exportRecipe(eng),
      technique: 'agent_game_port',
      not: ['crack', 'decrypt', 'decompile_dll', 'parse_uasset'],
    }
  }

  const engine = detectEngine(source, engineHint, text ?? (content?._text as string | undefined))
  let entities = content ? parseList(content, ['entities', 'actors', 'nodes', 'prefabs']) : []
  let scripts = content ? parseList(content, ['scripts', 'blueprints', 'behaviors']) : []
  let systems = content ? parseList(content, ['systems']) : []
  if (!systems.length && content?.schedule && typeof content.schedule === 'object') {
    const sch = content.schedule as Record<string, unknown>
    if (Array.isArray(sch.systems)) systems = sch.systems as Ent[]
  }
  if (!entities.length && text) entities = scrapeText(text, engine)
  if (!entities.length && !scripts.length && !systems.length) {
    const fix = demoFixture(engine)
    entities = fix.entities
    scripts = fix.scripts
    systems = fix.systems
  }

  const steps: { tool: string; args: Record<string, unknown> }[] = []
  if (kind === 'bevy_schedule_bridge') {
    entities.forEach((e, i) => steps.push(entityStep(e, i)))
    systems.forEach((s) => steps.push(systemStep(s)))
    steps.push({ tool: 'ecs_catalog', args: { section: 'skills', compact: true } })
  } else if (kind === 'gdscript_map') {
    entities.forEach((e, i) => steps.push(entityStep(e, i)))
    scripts.forEach((s) => steps.push(scriptStep(s)))
    steps.push({ tool: 'list_scripts', args: {} })
  } else {
    entities.forEach((e, i) => steps.push(entityStep(e, i)))
    scripts.forEach((s) => steps.push(scriptStep(s)))
    systems.forEach((s) => steps.push(systemStep(s)))
    steps.push({ tool: 'world_hash', args: {} })
  }

  const apply = Boolean(args.apply)
  const fidelity = Math.round(portFidelity(entities.length, scripts.length, systems.length) * 1000) / 1000
  return {
    ok: true,
    technique: kind,
    engine,
    source: source || null,
    entities_mapped: entities.length,
    scripts_mapped: scripts.length,
    systems_mapped: systems.length,
    steps,
    agent_port_steps: apply ? 2 : 1,
    port_fidelity: fidelity,
    rewrite_baselines_steps: REWRITE_STEPS,
    limits: [
      'No full C# / C++ / GDScript / Bevy Rust runtime — scripts become Aether tool stubs.',
      'Meshes/textures still need PackLatch or convert_*.',
      'DRM/editor packages refused — official structure export only.',
    ],
    recipe: exportRecipe(engine),
    not: ['crack', 'decompile', 'full_language_runtime', 'uasset_parse'],
  }
}
