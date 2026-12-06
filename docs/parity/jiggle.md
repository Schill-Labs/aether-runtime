# Jiggle physics in the running engine

Branch `wp/jiggle`. The `aether.jiggle.v1` core (`crates/aether-core/src/jiggle.rs`: chains, presets,
colliders, cross links, wind, LOD) already existed. This package puts it in the engine: a scene
component, a step between the animation pose and skinning in the player, wind from the weather
system, editor controls and a live viewport overlay, agent tools, a demo on a skinned character and
tests with numbers.

## What exists

| piece | where | what it does |
|---|---|---|
| Scene component | `jiggle_runtime.rs` `JiggleComponent`, `world_doc.rs` `UnifiedEntity.jiggle` | `enabled`, an inline `document` (the jiggle JSON) or an `asset` name, `time_scale`, `wind_scale`. Saved in the `.aether` text (`jiggle { ... }` block) and in the world document JSON. Asset documents are cooked with the animation assets (`collect_anim_assets`). |
| Load-time validation | `JiggleComponent::resolve_for_skeleton`, `scene_jiggle_diagnostics` | Runs `validate`, `validate_bone_count` and `validate_hierarchy` against the entity's skeleton. Errors come back as coded diagnostics (`AE-JIG-....`), never a panic; the player keeps them in `SceneAnimatedCharacterSystem::jiggle_diagnostics`. |
| Runtime rig | `jiggle_runtime.rs` `JiggleRig` | Builds the world-space bones the sim needs, steps `JiggleSim`, writes the simulated local rotations back. All buffers are sized once at construction; a frame allocates nothing (test `rig_never_grows_its_buffers`). |
| Where it runs | `anim_graph_rt.rs` `AnimGraphInstance::finish`, `smart_anim.rs` `SmartAnimController::step`, `anim_editor.rs` `evaluate_gpu_pose` / `evaluate_motion_matched`, `character_system.rs` | After the animation pose, before skinning, in every pose path the player uses. The graph path restores the animated rotations after skinning so the next frame blends from the animation, not from last frame's sim. |
| Teleport | `JiggleRig::teleport`, `teleport_distance` | An explicit call or a root jump past the document's distance snaps the chains to the pose, so nothing whips across the map. |
| LOD | `JiggleEnv::viewer_distance` against each chain's `lod_distance` | A culled rig leaves the pose untouched and does no per-bone work (`StepStatus::LodDisabled`). |
| Pause and time dilation | dt passed by the caller, `time_scale` (component and `SceneAnimatedCharacterSystem::set_time_scale`) | dt 0 freezes the chains; scales slow or speed them. |
| Wind | `character_system.rs` `set_jiggle_world`, `weather_hook.rs` `PlayerWeatherHook::wind_at` | Every frame the weather system's wind at the character's position (`RegionalWeatherSim::weather_at`) drives `set_wind`. With no weather (calm) the document wind is used. `wind_scale` scales what the character feels. |
| Headless run | `jiggle_runtime.rs` `simulate_headless` | Walk then stop (optional wind) on a skeleton; reports peak lag, overshoot, settle frame, segment error and a determinism hash. |
| Cross constraints | `jiggle.rs` `JiggleCrossLink` | Springs between neighbouring chains for cloth strips; validated (`AE-JIG-0016`). |
| Own colliders | document `colliders` | Sphere, capsule and plane colliders ride the character's own bones (`ponytail_document` uses chest, spine and head). |

## Editor

* Details panel (`details_panel.rs`, fields in `aether-editor/src/jiggle_fields.rs`): a `jiggle`
  section for any entity with the component. Rows per chain: name, preset picker (enum dropdown),
  stiffness, damping, drag, inertia, gravity scale, angle limit, distance slack, rest length, weight,
  LOD distance, with the ranges from `EDITOR_PARAMS`. Picking a preset replaces the chain's explicit
  numbers so the preset takes over. Wind, collider bone and radius rows. "remove chain" and
  "remove collider" buttons. Two text boxes add things by joint name or number: `Head, Pony_0, ...`
  adds a chain (root first), `Head capsule 0.07` adds a collider. Every edit parses the document,
  changes it, re-validates against the skeleton and only then stores it; a rejected edit shows the
  diagnostic and leaves the component alone.
* Commands (`aether-editor` registry): `set` with `jiggle.*` paths, `add_component` /
  `remove_component` with `jiggle`, `jiggle_add_chain`, `jiggle_remove_chain`,
  `jiggle_add_collider`, `jiggle_remove_collider`. Each is one undo entry (covered by
  `every_edit_command_undoes_and_redoes_exactly`).
* "Show jiggle" (Preferences, `prefs.show_jiggle`): `view_tools.rs` `draw_jiggle` draws chain lines
  (orange), cross links, colliders (cyan rings and capsule sides) and a wind arrow over the viewport,
  also while playing in the editor. `jiggle_overlay.rs` keeps one rig per jiggling entity, driven
  from the entity's world transform, and rebuilds it the moment the component changes, so edits show
  live.

Limit: Studio's viewport has no per-frame character animation of its own (it draws what the player
runtime draws, without stepping characters), so the overlay simulates over the rest pose and the
entity's motion. In the player the same rig runs on the animated pose.

## Agent tools (`aether-host/src/jiggle_tools.rs`, strict schemas in `mcp_schemas.rs`)

| tool | does |
|---|---|
| `jiggle_schema` | the `aether.jiggle.v1` JSON schema |
| `jiggle_presets` | preset parameters and editor ranges |
| `jiggle_validate` | a document and/or an entity's component, against the entity's skeleton; coded diagnostics |
| `jiggle_get` | an entity's component with validity and chain summary |
| `jiggle_set` | add or change the component; validated first; one undo step; scene untouched on error |
| `jiggle_remove` | remove the component; one undo step |
| `jiggle_simulate` | headless N frames (walk, stop, wind): lag, overshoot, settle frame, segment error, hash |

Registered in `docs/agent/tool_inventory.json` and `docs/agent/TOOL_INVENTORY.md`.

## Demo

`aether-player --jiggle-demo <dir> [--width W --height H] [--scene <file.aether>]` loads
`scenes/jiggle_demo.aether` (or the built-in `demo_scene()`), a 28-joint skinned humanoid with a
six-bone ponytail (`jiggle_demo_rig.rs`), walks it, stops it and blows a gust at it, and writes
`frames/frame_NNNN.png` plus `jiggle_demo_metrics.json`. The frames were read: the tail hangs behind
the head standing, streams out behind while walking, swings forward past the body on the stop,
settles, and streams out horizontally and bends in the gust.

Measured (dev build, 1280x720, 612 ticks at 60 Hz): the tail trails the walk by 0.240 m, swings
0.056 m past its resting hang on the stop, is within 0.010 m of rest by 6.4 s, and bends 0.318 m
back in a 9 m/s gust.

## Measured numbers

1,000 characters x one 6-bone chain, 240 measured frames after 60 warm-up, fixed step 1/60.
Sequential: mean 2.45-2.47 ms, median 2.46-2.49 ms. Parallel (rayon, chunks of 32): median 0.665 ms on a quiet run (target under 1.0 ms met), but 1.07 and 1.39 ms on two later runs while other workers loaded the machine, so the test's 1.0 ms assert is not reliable on a shared box. Parallel and sequential results are bit-identical in every run.
Reproduce: `cargo test --offline --locked -p aether-core --test jiggle_bench --config "profile.test.package.aether-core.opt-level=3" -- --ignored --nocapture`

## Tests

aether-core lib 661 passed, 7 ignored (26 jiggle); aether-editor 7 + 14; aether-host 7 jiggle tool tests; aether-studio 47; aether-player 7.
Clippy `-D warnings --all-targets` is clean for the workspace except two failures that are not from this package: aether-player bin tests (`LoadedPak` missing `anim_assets`/`audio` in server.rs, from the integration merge) and aether-render `tests/shadow_maps_gpu.rs` (chunks_exact lint). Player and render lib/bins are clean.

## Not done

- The Studio viewport has no per-frame character animation, so the overlay simulates over the rest pose driven by entity motion, not the animated pose.
- The editor `AnimEditorState` jiggle fields exist but the host does not install a rig into it.
- The 1.0 ms benchmark is met only on an unloaded machine (see above).

## Changes outside the files this package owns

`world_doc.rs` (entity field, text block, hash), `anim_graph_rt.rs`, `smart_anim.rs`,
`anim_editor.rs`, `anim_runtime.rs`, `lib.rs` (aether-core, aether-host, aether-editor,
aether-studio), player `main.rs`, `cli.rs`, `character_system.rs`, `weather_hook.rs`, editor
`fields.rs`, `commands.rs`, `tests/editor.rs`, studio `app.rs`, `details_panel.rs`,
`prefs_panel.rs`, `view_tools.rs`, host `app.rs`, `mcp_schemas.rs`.
