/** Playable one-shot vs literature multi-step loops. Tokens = ceil(JSON chars / 4). */

export function estimateTokens(v: unknown): number {
  return Math.ceil(JSON.stringify(v).length / 4)
}

type Step = [tool: string, scene: string]

function call(tool: string, scene: string) {
  return { tool, args: { scene } }
}

function loopTokens(steps: Step[]): number {
  return steps.reduce((n, [tool, scene]) => n + estimateTokens(call(tool, scene)), 0)
}

/** Canonical agent call. Inner load/camera/observe stay inside the runtime. */
export const PLAYABLE_ONE_SHOT = {
  tool: 'boot_playable',
  args: { goal: 'neon yard with cinematic camera' },
}

/** Step counts match `steps_to_playable` literature (14/16/12/10). Not an editor bench. */
const UNITY: Step[] = [
  ['create_scene', 'Assets/Scenes/NeonYard.unity'],
  ['add_ground', 'Assets/Scenes/NeonYard.unity'],
  ['add_player', 'Assets/Scenes/NeonYard.unity'],
  ['add_camera', 'Assets/Scenes/NeonYard.unity'],
  ['add_light', 'Assets/Scenes/NeonYard.unity'],
  ['set_sky', 'Assets/Scenes/NeonYard.unity'],
  ['place_prop', 'Assets/Prefabs/Monolith.prefab'],
  ['place_orb', 'Assets/Prefabs/Orb.prefab'],
  ['set_input', 'Assets/Input/Player.inputactions'],
  ['save_scene', 'Assets/Scenes/NeonYard.unity'],
  ['refresh', 'Assets/Scenes/NeonYard.unity'],
  ['compile', 'Assets/Scenes/NeonYard.unity'],
  ['enter_playmode', 'Assets/Scenes/NeonYard.unity'],
  ['screenshot', 'Temp/neon_yard.png'],
]

const UNREAL: Step[] = [
  ['create_level', '/Game/Maps/NeonYard'],
  ['add_floor', '/Game/Maps/NeonYard'],
  ['add_pawn', '/Game/Blueprints/Player'],
  ['add_camera', '/Game/Maps/NeonYard'],
  ['add_light', '/Game/Maps/NeonYard'],
  ['set_sky', '/Game/Maps/NeonYard'],
  ['place_prop', '/Game/Props/Monolith'],
  ['place_orb', '/Game/Props/Orb'],
  ['add_input', '/Game/Input/Player'],
  ['save_level', '/Game/Maps/NeonYard'],
  ['compile', '/Game/Maps/NeonYard'],
  ['pie', '/Game/Maps/NeonYard'],
  ['wait_pie', '/Game/Maps/NeonYard'],
  ['screenshot', '/Game/Saved/neon_yard.png'],
  ['stop_pie', '/Game/Maps/NeonYard'],
  ['log_capture', '/Game/Saved/neon_yard.log'],
]

const BEVY: Step[] = [
  ['add_plugin', 'crates/game/src/main.rs'],
  ['spawn_ground', 'crates/game/src/yard.rs'],
  ['spawn_player', 'crates/game/src/yard.rs'],
  ['spawn_camera', 'crates/game/src/yard.rs'],
  ['spawn_light', 'crates/game/src/yard.rs'],
  ['set_clear', 'crates/game/src/yard.rs'],
  ['spawn_prop', 'crates/game/src/yard.rs'],
  ['spawn_orb', 'crates/game/src/yard.rs'],
  ['add_input', 'crates/game/src/yard.rs'],
  ['cargo_check', 'crates/game'],
  ['cargo_run', 'crates/game'],
  ['screenshot', 'target/neon_yard.png'],
]

const GODOT: Step[] = [
  ['create_scene', 'res://neon_yard.tscn'],
  ['add_ground', 'res://neon_yard.tscn'],
  ['add_player', 'res://neon_yard.tscn'],
  ['add_camera', 'res://neon_yard.tscn'],
  ['add_light', 'res://neon_yard.tscn'],
  ['set_env', 'res://neon_yard.tscn'],
  ['instance_prop', 'res://props/monolith.tscn'],
  ['save_scene', 'res://neon_yard.tscn'],
  ['play_scene', 'res://neon_yard.tscn'],
  ['screenshot', 'user://neon_yard.png'],
]

export function measureTokenSpend() {
  const aether = estimateTokens(PLAYABLE_ONE_SHOT)
  const unity = loopTokens(UNITY)
  const unreal = loopTokens(UNREAL)
  const bevy = loopTokens(BEVY)
  const godot = loopTokens(GODOT)
  const best = Math.min(unity, unreal, bevy, godot)
  return {
    aether,
    unity,
    unreal,
    bevy,
    godot,
    margin: best / aether,
    unit: 'tokens' as const,
    lower_is_better: true,
    source: 'literature_agent_workflow_v1',
  }
}
