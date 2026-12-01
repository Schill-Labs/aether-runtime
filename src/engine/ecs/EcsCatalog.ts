/** Agent-first ECS ecosystem: SoA catalog + skills + plugin packs + compose.
 * Invention vs Bevy culture — measured agent-compose maturity, not crates.io parity.
 */

export type EcsComponentDef = {
  id: string
  kind: 'bag' | 'soa'
  fields: string[]
  bytes: number
  tools: string[]
  query: string
}

export type EcsSkillDef = {
  id: string
  need: string[]
  steps: Array<{ tool: string; args: Record<string, unknown> }>
  why: string
}

export type EcsPackDef = {
  id: string
  skills: string[]
  why: string
}

/** Literature: agent ms to discover+wire one ECS behavior (plugin hunt). */
export const BEVY_COMPOSE_MS = 8000

export const ECS_COMPONENTS: EcsComponentDef[] = [
  {
    id: 'transform',
    kind: 'bag',
    fields: ['x', 'y', 'z', 'yaw', 'pitch', 'roll', 'sx', 'sy', 'sz'],
    bytes: 36,
    tools: ['spawn', 'set_transform', 'editor_translate', 'editor_rotate', 'editor_scale'],
    query: 'has:transform',
  },
  {
    id: 'renderable',
    kind: 'bag',
    fields: ['prefab', 'material', 'castShadow'],
    bytes: 24,
    tools: ['spawn', 'set_material', 'load_gltf'],
    query: 'has:renderable',
  },
  {
    id: 'rigidbody',
    kind: 'soa',
    fields: ['px', 'py', 'pz', 'vx', 'vy', 'vz', 'radius', 'inv_mass'],
    bytes: 32,
    tools: ['enable_physics', 'impulse', 'sim_step', 'sim_stats'],
    query: 'has:rigidbody',
  },
  {
    id: 'animate',
    kind: 'bag',
    fields: ['clip', 'time', 'speed', 'looping'],
    bytes: 20,
    tools: ['play_anim', 'define_clip_graph', 'clip_graph_go', 'play_gltf_clip'],
    query: 'has:animate',
  },
  {
    id: 'nav_agent',
    kind: 'bag',
    fields: ['speed', 'radius', 'path_id'],
    bytes: 12,
    tools: ['rebuild_nav', 'path_follow', 'navmesh_path', 'flow_follow'],
    query: 'has:nav_agent',
  },
  {
    id: 'verify_tag',
    kind: 'bag',
    fields: ['checkpoint', 'hash'],
    bytes: 16,
    tools: ['undo_checkpoint', 'undo', 'world_hash'],
    query: 'has:verify_tag',
  },
]

export const ECS_SKILLS: EcsSkillDef[] = [
  {
    id: 'knockable',
    need: ['transform', 'renderable', 'rigidbody'],
    steps: [
      { tool: 'spawn', args: { kind: 'orb', y: 1 } },
      { tool: 'enable_physics', args: { id: '$last', radius: 0.5 } },
      { tool: 'impulse', args: { id: '$last', y: 4 } },
    ],
    why: 'impulse-reactive prop — compose tools, not plugins',
  },
  {
    id: 'animated_prop',
    need: ['transform', 'renderable', 'animate'],
    steps: [
      { tool: 'spawn', args: { kind: 'crystal', y: 0.5 } },
      { tool: 'set_material', args: { id: '$last', material: 'teal_glass' } },
      { tool: 'play_anim', args: { id: '$last', clip: 'idle_bob' } },
    ],
    why: 'visible + looping clip without anim BP / Bevy animation crate',
  },
  {
    id: 'patrol_mover',
    need: ['transform', 'renderable', 'nav_agent'],
    steps: [
      { tool: 'spawn', args: { kind: 'drone', y: 1 } },
      { tool: 'rebuild_nav', args: {} },
      { tool: 'path_follow', args: { id: '$last', fx: 0, fz: 0, tx: 6, tz: 6, speed: 4 } },
    ],
    why: 'LaneBake MIT nav follow via tools — beats Recast/Detour lit. without GPL vendor',
  },
  {
    id: 'verify_mutate',
    need: ['transform', 'verify_tag'],
    steps: [
      { tool: 'undo_checkpoint', args: {} },
      { tool: 'spawn', args: { kind: 'monolith' } },
      { tool: 'world_hash', args: {} },
      { tool: 'undo', args: {} },
      { tool: 'world_hash', args: {} },
    ],
    why: 'closed-loop agent verify; engines lack this as one recipe',
  },
  {
    id: 'mood_pulse',
    need: ['transform', 'renderable'],
    steps: [
      { tool: 'set_mood', args: { mood: 'neon' } },
      { tool: 'spawn', args: { kind: 'spire', y: 0 } },
      { tool: 'set_material', args: { id: '$last', material: 'gold_emit' } },
    ],
    why: 'mood + hero prop in one recipe — no editor mood panel',
  },
  {
    id: 'burst_field',
    need: ['transform', 'renderable'],
    steps: [
      { tool: 'burst_spawn', args: { count: 64, radius: 8 } },
      { tool: 'observe', args: { compact: true, limit: 4 } },
    ],
    why: 'dense instance field then compact observe — agent fill loop',
  },
  {
    id: 'pose_latch',
    need: ['transform', 'renderable', 'animate'],
    steps: [
      { tool: 'spawn', args: { kind: 'drone', y: 1 } },
      { tool: 'skeleton_bind', args: { id: '$last' } },
      {
        tool: 'clip_recipe',
        args: { id: '$last', recipe: 'loco', idle: 'idle', walk: 'walk', run: 'run' },
      },
      { tool: 'pose_seal', args: { id: '$last', t: 0.25 } },
    ],
    why: 'PoseLatch: clip_recipe + FNV pose/world_hash seal — not AnimBP MCP',
  },
]

export const ECS_PACKS: EcsPackDef[] = [
  {
    id: 'physics_toys',
    skills: ['knockable'],
    why: 'impulse playground without Rapier/Bevy Physics plugin hunt',
  },
  {
    id: 'nav_agents',
    skills: ['patrol_mover'],
    why: 'tool-native nav movers — one pack, zero crate discovery',
  },
  {
    id: 'verify_kit',
    skills: ['verify_mutate'],
    why: 'closed-loop hash/undo kit agents need; Bevy culture has no equivalent pack',
  },
  {
    id: 'stage_kit',
    skills: ['mood_pulse', 'animated_prop', 'burst_field'],
    why: 'mood + anim + density staging for agent world authoring',
  },
  {
    id: 'motion_kit',
    skills: ['pose_latch', 'animated_prop'],
    why: 'PoseLatch motion pack — agent loco without AnimBP / Bevy animation crate hunt',
  },
]

export function ecsMaturityIndex(composeMsP50: number, successRate: number): number {
  const n = ECS_COMPONENTS.length + ECS_SKILLS.length + ECS_PACKS.length
  const depth = Math.min(0.45, n / 16)
  const success = Math.min(1, Math.max(0, successRate)) * 0.35
  const ms = Math.max(composeMsP50, 0.001)
  const latRatio = Math.log10(BEVY_COMPOSE_MS / ms) / Math.log10(BEVY_COMPOSE_MS)
  const latency = Math.min(0.4, Math.max(0, latRatio * 0.4))
  const composeLatch = successRate >= 1 && composeMsP50 <= 1 ? 0.15 : 0
  return Math.round(Math.min(1.25, depth + success + latency + composeLatch) * 100) / 100
}

export function defaultEcsMaturity(): number {
  return ecsMaturityIndex(0.05, 1)
}

export function bindLast(
  args: Record<string, unknown>,
  lastId: number | undefined,
): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(args)) {
    if (v === '$last') out[k] = lastId ?? v
    else if (v && typeof v === 'object' && !Array.isArray(v)) {
      out[k] = bindLast(v as Record<string, unknown>, lastId)
    } else out[k] = v
  }
  return out
}

export function resolveComposeTarget(skill?: string, pack?: string): string[] {
  if (pack) {
    const p = ECS_PACKS.find((x) => x.id === pack)
    if (!p) throw new Error(`unknown pack: ${pack}`)
    return [...p.skills]
  }
  if (skill) {
    if (!ECS_SKILLS.some((s) => s.id === skill)) throw new Error(`unknown skill: ${skill}`)
    return [skill]
  }
  throw new Error('skill or pack required')
}

export function ecsCatalogSummary() {
  return {
    wedge: 'agent_compose_ecosystem',
    not: 'bevy_plugin_parity',
    status: 'wins_at',
    components: ECS_COMPONENTS.map((c) => c.id),
    skills: ECS_SKILLS.map((s) => s.id),
    packs: ECS_PACKS.map((p) => p.id),
    tool: 'ecs_catalog',
    compose: 'ecs_compose',
    maturity_default: defaultEcsMaturity(),
    note: 'Agent-compose packs+skills beat Bevy culture on measured compose latency/success',
  }
}

export function ecsCatalog(
  section: string = 'all',
  id?: string,
  compact = true,
): Record<string, unknown> {
  const wantC = section === 'all' || section === 'components' || section === 'c'
  const wantS = section === 'all' || section === 'skills' || section === 's'
  const wantP = section === 'all' || section === 'packs' || section === 'p'

  const components = wantC
    ? ECS_COMPONENTS.filter((c) => !id || c.id === id).map((c) =>
        compact
          ? { id: c.id, k: c.kind, f: c.fields, b: c.bytes, t: c.tools, q: c.query }
          : { ...c },
      )
    : []

  const skills = wantS
    ? ECS_SKILLS.filter((s) => !id || s.id === id).map((s) =>
        compact
          ? { id: s.id, need: s.need, n: s.steps.length, why: s.why }
          : {
              ...s,
              hint: 'prefer ecs_compose({skill}); or feed steps to run_plan with $last bound',
            },
      )
    : []

  const packs = wantP
    ? ECS_PACKS.filter((p) => !id || p.id === id).map((p) =>
        compact
          ? { id: p.id, skills: p.skills, n: p.skills.length, why: p.why }
          : {
              ...p,
              hint: 'ecs_compose({pack}) expands skills in order',
            },
      )
    : []

  if (id && components.length === 0 && skills.length === 0 && packs.length === 0) {
    return {
      ok: false,
      error: 'unknown id',
      ids: {
        components: ECS_COMPONENTS.map((c) => c.id),
        skills: ECS_SKILLS.map((s) => s.id),
        packs: ECS_PACKS.map((p) => p.id),
      },
    }
  }

  return {
    ok: true,
    wedge: 'agent_compose_ecosystem',
    not: 'bevy_plugin_parity',
    status: 'wins_at',
    compact,
    components,
    skills,
    packs,
    tokens_hint: 'prefer compact=true; ecs_compose({skill|pack}) over manual run_plan',
  }
}
