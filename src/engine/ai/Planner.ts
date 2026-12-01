import type { AgentEnvelope } from '../agent/tools'
import { DEMO_SCENES } from '../world/SceneDoc'

export type Plan = {
  goal: string
  rationale: string[]
  steps: Extract<AgentEnvelope, { tool: string }>[]
  efficiency_notes: string[]
}

const HOT_SCENES = ['arena', 'vault', 'agent_demo', 'photoreal_studio'] as const

/** An explicit scene-opening prompt keeps the packaged camera and lighting. */
export function requestedScene(goal: string): string | undefined {
  const command = /^(?:open|load)\s+(?:the\s+)?(?:scene\s+)?(.+?)\.?$/i.exec(goal.trim())
  if (!command) return
  const name = command[1]!.toLowerCase().replace(/[\s-]+/g, '_')
  return Object.hasOwn(DEMO_SCENES, name) || HOT_SCENES.some(scene => scene === name)
    ? name : undefined
}

/** Offline planner — turns goals into ordered tool batches (smarter than freeform spam). */
export function planGoal(goal: string): Plan {
  const g = goal.trim().toLowerCase()
  const rationale: string[] = []
  const steps: Plan['steps'] = []
  const efficiency_notes: string[] = []

  if (!g) {
    return {
      goal,
      rationale: ['Empty goal — observe only.'],
      steps: [{ tool: 'observe', args: { limit: 16, digest: true } }],
      efficiency_notes: [
        'Always observe before mutating.',
        'digest observe (schema-min + world_hash) for token-light loops.',
      ],
    }
  }

  const scene = requestedScene(goal)
  if (scene) {
    return {
      goal, rationale: ['Open the authored scene with its packaged camera and lighting.'],
      steps: [{ tool: 'load_scene', args: { name: scene } }], efficiency_notes: [],
    }
  }

  if (g.startsWith('lane win')) {
    return {
      goal,
      rationale: ['Play to the goal and report where the player stopped.'],
      steps: [{ tool: 'lane_win', args: { g: 'win' } }],
      efficiency_notes: ['The {w,x} receipt contains the win bit and stopped x in tenths.'],
    }
  }

  if (g.startsWith('build win')) {
    return {
      goal,
      rationale: ['Compose, drive, and verify the win.'],
      steps: [{ tool: 'build_win', args: { g: 'yard' } }],
      efficiency_notes: ['One call returns the spawned count and win bit.'],
    }
  }

  steps.push({ tool: 'observe', args: { limit: 16, digest: true } })
  rationale.push('Sense world before acting (digest).')

  // One-shot playable (Agent Ease Kit) — collapses steps_to_playable outer calls.
  if (/^(playable|boot playable|easy playable|one.?shot playable)\b/.test(g) || /boot_playable/.test(g)) {
    steps.length = 0
    steps.push({ tool: 'boot_playable', args: { goal } })
    rationale.push('boot_playable one-shot — load + character + camera + digest.')
    efficiency_notes.push('Outer steps_to_playable=1; prefer over MCP/PIE babysitting.')
    return { goal, rationale, steps, efficiency_notes }
  }

  if (/ship_playable|ship playable|aaa slice|aaa-slice|play publish/.test(g)) {
    steps.length = 0
    steps.push({ tool: 'ship_playable', args: { goal } })
    rationale.push('ship_playable one-shot — boot, play, publish.')
    efficiency_notes.push('Outer steps_to_playable=1 for the full loop.')
    return { goal, rationale, steps, efficiency_notes }
  }

  // Aether-native playable loop — tags + inject + check_goal (not editor babysitting).
  if (/orb rush|playable|reach the goal|win the game|full game|agent demo play/.test(g)) {
    steps.push({ tool: 'list_scenes', args: {} })
    steps.push({ tool: 'load_scene', args: { name: 'agent_demo' } })
    steps.push({ tool: 'set_control_mode', args: { mode: 'character' } })
    steps.push({ tool: 'query', args: { tag: 'player', limit: 4 } })
    steps.push({ tool: 'query', args: { tag: 'goal', limit: 4 } })
    steps.push({ tool: 'set_camera', args: { yaw: 0, pitch: -0.2 } })
    steps.push({ tool: 'inject_key', args: { code: 'KeyW', down: true } })
    steps.push({ tool: 'sim_step', args: { seconds: 2.0 } })
    steps.push({ tool: 'sim_step', args: { seconds: 0.35 } })
    steps.push({
      tool: 'check_goal',
      args: { player_tag: 'player', goal_tag: 'goal', radius: 2.5 },
    })
    steps.push({ tool: 'command_log', args: { limit: 32 } })
    steps.push({ tool: 'observe', args: { limit: 16, compact: true } })
    rationale.push('Playable orb-rush: agent_demo → character → KeyW → check_goal.')
    efficiency_notes.push('Invented Aether loop: tags + inject_key + sim_step + check_goal.')
    return { goal, rationale, steps, efficiency_notes }
  }

  const builtinHit = Object.keys(DEMO_SCENES).find(
    (s) => g.includes(s.replace('_', ' ')) || g.includes(s),
  )
  const hotHit = HOT_SCENES.find((s) => g.includes(s) || g.includes(s.replaceAll('_', ' ')))

  if (
    builtinHit ||
    hotHit ||
    /atrium|neon yard|ember field|showcase|demo scene|arena|vault/.test(g)
  ) {
    const name =
      hotHit ??
      builtinHit ??
      (/neon/.test(g)
        ? 'neon_yard'
        : /ember/.test(g)
          ? 'ember_field'
          : /vault/.test(g)
            ? 'vault'
            : /arena/.test(g)
              ? 'arena'
              : 'atrium')
    if (hotHit || name === 'arena' || name === 'vault') {
      steps.push({ tool: 'list_scenes', args: {} })
    }
    steps.push({ tool: 'load_scene', args: { name } })
    rationale.push(`Packaged scene "${name}" is cheaper than compose-from-scratch.`)
    efficiency_notes.push('Prefer load_scene /scenes JSON over N× spawn.')
  } else if (/clear|reset|empty|wipe/.test(g)) {
    steps.push({ tool: 'save_world', args: {} })
    steps.push({ tool: 'clear', args: { all: true } })
    rationale.push('Snapshot before destructive clear.')
  } else if (/crowd|army|swarm|thousand|field of|many units|\b\d{3,5}\b/.test(g)) {
    const m = g.match(/\b(\d{3,5})\b/)
    const count = Math.min(20000, Math.max(200, m ? Number(m[1]) : 2000))
    if (/neon|cyber/.test(g)) steps.push({ tool: 'set_mood', args: { mood: 'neon' } })
    else if (/ember|fire|lava/.test(g)) steps.push({ tool: 'set_mood', args: { mood: 'ember' } })
    else if (/storm|rain/.test(g)) steps.push({ tool: 'set_mood', args: { mood: 'storm' } })
    steps.push({ tool: 'burst_spawn', args: { count, radius: 22 } })
    rationale.push(`Crowd scale → burst_spawn(${count}) single draw call.`)
    efficiency_notes.push('Never spawn() in a loop for crowds.')
  } else if (/benchmark|perf|profile|speed test/.test(g)) {
    steps.push({ tool: 'set_quality', args: { tier: 'fast' } })
    steps.push({ tool: 'benchmark', args: { instances: 5000 } })
    steps.push({ tool: 'optimize', args: {} })
    steps.push({ tool: 'scorecard', args: {} })
    rationale.push('Perf path: drop quality, microbench, optimize, scorecard.')
  } else if (/flow field|flow_build|herd|swarm to|rally/.test(g)) {
    steps.push({ tool: 'rebuild_nav', args: {} })
    steps.push({ tool: 'flow_build', args: { x: 0, z: -8 } })
    steps.push({ tool: 'query', args: { tag: 'drone', limit: 16 } })
    rationale.push('Bake flow toward a rally point; bind flow_follow ids from query.')
    efficiency_notes.push('Flow fields beat N× pathfind for crowds.')
  } else if (/patrol|guard route|walk between/.test(g)) {
    steps.push({ tool: 'rebuild_nav', args: {} })
    steps.push({ tool: 'query', args: { tag: 'drone', limit: 4 } })
    rationale.push('Query mobiles then attach_patrol with two waypoints (agent fills id).')
    efficiency_notes.push('BT patrol + path_follow > per-frame pathfind spam.')
  } else if (/navmesh|bake nav|rebuild nav/.test(g)) {
    steps.push({ tool: 'rebuild_nav', args: {} })
    steps.push({ tool: 'navmesh_path', args: { fx: -10, fz: -10, tx: 10, tz: 10 } })
    rationale.push('Heightfield bake then verify portal path corner-to-corner.')
  } else if (/path|navigate|walk to|route/.test(g)) {
    steps.push({ tool: 'rebuild_nav', args: {} })
    steps.push({ tool: 'pathfind', args: { fx: 0, fz: 10, tx: 0, tz: -8 } })
    rationale.push('Rebuild nav then pathfind; prefers navmesh when available.')
  } else if (/editor|select|export scene|gizmo|editor material|editor_apply/.test(g)) {
    steps.push({ tool: 'undo_checkpoint', args: { label: 'editor_loop' } })
    steps.push({ tool: 'editor_enable', args: { enabled: true } })
    steps.push({ tool: 'query', args: { tag: 'prop', limit: 8 } })
    steps.push({ tool: 'world_hash', args: {} })
    steps.push({ tool: 'editor_export', args: { name: 'agent_export' } })
    rationale.push(
      'Agent editor: checkpoint → enable → query → editor_apply (bind id) → export; apply returns world_hash in one RTT.',
    )
    efficiency_notes.push(
      'Prefer editor_apply({id, dx, material, export}) over multi-tool MCP/DCC script loops.',
    )
  } else if (/replica|multiplayer|network|delta/.test(g)) {
    steps.push({ tool: 'publish_replica', args: { radius: 40 } })
    steps.push({ tool: 'lockstep_tick', args: { actions: { kind: 'heartbeat' } } })
    rationale.push('Interest-filtered delta + lockstep checksum tick.')
  } else if (/physics|knock|kick|impulse|fall/.test(g)) {
    steps.push({ tool: 'query', args: { tag: 'prop', limit: 5 } })
    rationale.push('Query targets, then enable_physics + impulse on chosen ids.')
    efficiency_notes.push('Plan returns query first — bind impulse ids from query results.')
  } else if (
    /unity pack|unity asset|asset store|unreal market|marketplace pack|paid pack|import paid|convert unity|convert unreal/.test(
      g,
    )
  ) {
    const unreal = /unreal|marketplace|uasset/.test(g)
    if (unreal) {
      steps.push({
        tool: 'convert_unreal_export',
        args: { prefab: 'paid_unreal', mesh: 'stub://idle,walk', textures: [] },
      })
    } else {
      steps.push({
        tool: 'convert_unity_pack',
        args: { prefab: 'paid_unity', mesh: 'stub://idle,walk', textures: [] },
      })
    }
    steps.push({ tool: 'list_catalog', args: {} })
    steps.push({ tool: 'scorecard', args: {} })
    rationale.push(
      'Paid store recipe: legal export (glTF/FBX) → convert_*/import_paid_pack → catalog. Never crack .uasset/.unitypackage.',
    )
    efficiency_notes.push(
      'User must export via Unity/Unreal editors first; agents only register exports.',
    )
  } else if (/scorecard|compare|vs unreal|vs bevy/.test(g)) {
    steps.push({ tool: 'benchmark', args: { instances: 2000 } })
    steps.push({ tool: 'scorecard', args: {} })
    steps.push({ tool: 'list_catalog', args: {} })
    rationale.push('Evidence path: measure then scorecard + catalog honesty.')
  } else if (/verify|checkpoint|world.?hash|closed.?loop|undo\b/.test(g)) {
    steps.push({ tool: 'undo_checkpoint', args: { label: 'agent_verify' } })
    steps.push({ tool: 'world_hash', args: {} })
    steps.push({ tool: 'undo_status', args: {} })
    rationale.push('Closed-loop verify: checkpoint + world_hash (prefer over capture_frame).')
    efficiency_notes.push('undo_checkpoint/world_hash beat screenshot loops for agent self-check.')
  } else {
    if (/neon|storm|ember|crystal|dusk/.test(g)) {
      const mood = /neon/.test(g)
        ? 'neon'
        : /storm/.test(g)
          ? 'storm'
          : /ember|fire/.test(g)
            ? 'ember'
            : /crystal|ice/.test(g)
              ? 'crystal'
              : 'dusk'
      steps.push({ tool: 'set_mood', args: { mood } })
      rationale.push(`Mood cue → set_mood(${mood}).`)
    }
    steps.push({ tool: 'compose', args: { prompt: goal.slice(0, 240) } })
    rationale.push('Fuzzy authoring → single compose call.')
    efficiency_notes.push('One compose per intent; refine with set_transform/set_material.')
  }

  if (/cinematic|look|camera|view/.test(g)) {
    steps.push({ tool: 'set_camera', args: { x: 0, y: 7, z: 16, yaw: 0.1, pitch: -0.28 } })
    rationale.push('Camera framing pass.')
  }

  steps.push({ tool: 'observe', args: { limit: 16, digest: true, delta: true } })
  rationale.push('Re-observe digest delta (hash-coupled) to verify.')
  efficiency_notes.push(
    'digest+delta observe for tool-loop tokens; h carries world_hash.',
    'Unreal/Bevy win native sim; Aether wins agent tool-loop latency + zero-install.',
  )

  return { goal, rationale, steps, efficiency_notes }
}
