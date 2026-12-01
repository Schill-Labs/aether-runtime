# GamePort — port Unity / Unreal / Godot / Bevy *games* structure

Assets alone are PackLatch / paid_pack. **GamePort** maps scenes, prefabs, Blueprints, GDScript, and Bevy schedules into Aether agent tools.

## Tools

| Tool | Source | Maps to |
|------|--------|---------|
| `scene_port` | Unity scene/prefab JSON (or Godot `.tscn` text) | `spawn` + `attach_script` / `attach_patrol` |
| `blueprint_latch` | Unreal Blueprint/level JSON export | spawn + plan steps |
| `gdscript_map` | Godot `.tscn` / script stubs | attach_script / patrol |
| `bevy_schedule_bridge` | Bevy schedule/system JSON | `ecs_compose` / `enable_physics` / `rebuild_nav` |
| `game_port` | One-shot router (`engine` + optional `apply`) | picks technique above |

```js
await aether.call('game_port', { engine: 'unity', apply: true })
// or structure export:
await aether.call('scene_port', {
  engine: 'unity',
  content: { entities: [{ name: 'Hero', prefab: 'drone', position: [0,0,0] }], scripts: [{ name: 'AI', kind: 'patrol' }] },
  apply: true,
})
```

## Honesty

| Input | Behavior |
|-------|----------|
| Structure JSON / `.tscn` text / schedule export | Map → tool plan (+ optional apply) |
| `.unitypackage` / `.uasset` / `.umap` / `.pak` / `.dll` | **Refuse** + official export recipe — no DRM crack / binary decompile |
| Full C# / C++ / GDScript / Bevy Rust bodies | Stub to Aether tools only — **not** a language VM |

Meshes/textures still use PackLatch or `convert_*`.

## Measured steps-to-port vs rewrite

| Path | Outer agent steps | Structure fidelity |
|------|-------------------|--------------------|
| **GamePort** (`apply:true` + verify) | **2** | **~0.88** (honest <1.0) |
| Unity rewrite (literature) | ~48 | ~0.32 mid-rewrite |
| Unreal rewrite | ~65 | ~0.28 |
| Bevy rewrite | ~42 | ~0.35 |
| Godot rewrite | ~38 | ~0.38 |

Scorecard: `agent_port_steps` + `port_fidelity` (`cargo bench-game-port` / `npm run bench:game-port`). Catalog `wins_at`: `agent_game_port`, `scene_port`. `LOSES_AT` stays `[]`.

## Migration map (quick)

| Engine piece | Export (legal) | Aether |
|--------------|----------------|--------|
| Unity scene / prefab / C# | Editor JSON dump of entities + script stubs | `scene_port` → spawn / attach_* |
| Unreal level / Blueprint / C++ | Editor Utility / Python → JSON actors+graph | `blueprint_latch` |
| Godot `.tscn` / GDScript | Pass `.tscn` text + script map | `gdscript_map` |
| Bevy ECS schedule | Systems/schedule JSON from sources | `bevy_schedule_bridge` → `ecs_compose` |
