/** Agent-consumable SoA component catalog + skill snippets.
 * Wedge vs Bevy plugin hunting — not Bevy ECS parity.
 * Status: shipping_not_winning until measured agent-compose win.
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
    need: ['transform', 'renderable'],
    steps: [
      { tool: 'spawn', args: { kind: 'drone', y: 1 } },
      { tool: 'rebuild_nav', args: {} },
      { tool: 'path_follow', args: { id: '$last', fx: 0, fz: 0, tx: 6, tz: 6, speed: 4 } },
    ],
    why: 'LaneBake MIT nav follow via tools — beats Recast/Detour lit. without GPL vendor',
  },
  {
    id: 'verify_mutate',
    need: ['transform'],
    steps: [
      { tool: 'undo_checkpoint', args: {} },
      { tool: 'spawn', args: { kind: 'monolith' } },
      { tool: 'world_hash', args: {} },
      { tool: 'undo', args: {} },
      { tool: 'world_hash', args: {} },
    ],
    why: 'closed-loop agent verify; engines lack this as one recipe',
  },
]

export function ecsCatalogSummary() {
  return {
    wedge: 'agent_soa_catalog',
    not: 'bevy_plugin_parity',
    status: 'shipping_not_winning',
    components: ECS_COMPONENTS.map((c) => c.id),
    skills: ECS_SKILLS.map((s) => s.id),
    tool: 'ecs_catalog',
    note: 'SoA schemas + skill snippets for agent compose; Bevy still wins ECS culture',
  }
}

export function ecsCatalog(
  section: string = 'all',
  id?: string,
  compact = true,
): Record<string, unknown> {
  const wantC = section === 'all' || section === 'components' || section === 'c'
  const wantS = section === 'all' || section === 'skills' || section === 's'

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
              hint: 'feed steps to run_plan; replace $last with prior spawn id',
            },
      )
    : []

  if (id && components.length === 0 && skills.length === 0) {
    return {
      ok: false,
      error: 'unknown id',
      ids: {
        components: ECS_COMPONENTS.map((c) => c.id),
        skills: ECS_SKILLS.map((s) => s.id),
      },
    }
  }

  return {
    ok: true,
    wedge: 'agent_soa_catalog',
    not: 'bevy_plugin_parity',
    status: 'shipping_not_winning',
    compact,
    components,
    skills,
    tokens_hint: 'prefer compact=true; use id= for one recipe',
  }
}
