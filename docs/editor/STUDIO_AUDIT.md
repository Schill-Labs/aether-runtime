# Aether Studio audit, 2026-12-04

State of `aether-studio` at the start of the editor stream (commit `1505c8f`), before any editor
change. Later commits change many of these rows; this file is the "before".

## How it was checked

| method | covers | evidence |
|---|---|---|
| Release build and `--smoke-test` on the original binaries | start-up, scene, one GPU frame: passed, 13 entities, 326.9 ms for that frame at 1920x1080 | `evidence/editor/2026-12-04/audit/smoke_test_original.json` |
| `--capture-png` at 1600x900 | what the window looks like; took 67 s end to end | `evidence/editor/2026-12-04/audit/studio_default_original.png` |
| `--headless-ui-test` | layout rectangles and hit regions only; it does not sync the GPU, so it proves no control works | none kept |
| Source reading of every panel | every class below | file references in the rows |

Nobody clicked through the window by hand: this PC is shared and its mouse and screen were not
taken over. Every row marked from source is a reading of the code path, not an observed click.
Timings were taken while other builds ran on the same machine, so treat them as upper bounds.

No `.aether` scene ships under `public/`, so there is no "shipped scene" to open; the default
scene the program builds itself was used.

Classes: **works** (does what the label says), **partial**, **hollow** (changes only panel
state or draws a stand-in), **broken** (wrong or destructive).

## Panels and tools

| area | works | partial | hollow | broken |
|---|---|---|---|---|
| Toolbar | Open, Import, move/rotate/scale mode, snap toggle, tab switches, sky toggle, DoF/exposure/motion blur | Save (always Save As, errors swallowed), Undo/Redo (snapshot undo that wipes untracked edits), PT preset | | TearOff (window only clears to a colour) |
| Viewport input | orbit, pan, zoom, W/E/R, F, Ctrl+Z/Y | | | clicks over tool panels pick objects behind them; Escape quits the program; no Delete, Ctrl+S or fly keys |
| Outliner | add cube/sphere/light, delete (children are orphaned), duplicate (children not copied), make prefab, visibility, multi-select rows | | | collapse and scrolling never wired; the filter has no input; no reparent or group |
| Inspector | ±0.25 position nudges, metal toggle, roughness cycle, spawn first prefab | light intensity (increase only) | shader model cycle | no way to type a value or edit most components |
| Asset browser | rescan, import a mesh or open a scene | cook `.apak` (title key shown truncated) | texture and other tiles only set the status text | `.aetherport` drop reports success and does nothing; no thumbnails, no search, lists repository files |
| Play in editor | play (limited), pause, step, stop restores | | | |
| Material editor | | swatches (replace the material, losing textures) | node graph wiring, compile | sliders create a new material every frame the mouse is held, with no undo |
| Animation | | play, scrub, drag keys (moves only Y of one object, no undo) | +Key, IK and facial flags, several tracks | |
| Terrain | brush radius | | raise, lower, smooth, flatten, foliage, generate (cube stand-ins; a "1024 verts" status for four cubes) | splat |
| Ship | export companion scripts, plugin scan, external pipeline actions | standalone export (can report success with no executable) | multiplayer PIE | genre templates delete the whole scene with no undo |
| World / VFX | Niagara-labelled presets (session only) | | ocean, river, PCG, partition, HLOD, substrate, fluid | debug view modes |
| Physics / characters | | | every control; spawns static cubes or readouts | |
| Cinema / audio | | | cameras, render queue (image unrelated to the scene), audio render, gameplay counters | |
| Vault / insights | | stage export | dock presets, vault meshes, genre templates | profiler capture shows invented FPS, CPU, GPU and memory figures |
| Blueprints | compile and reload | graph-to-code, event editing | BeginPlay test | |
| Game UI | mode preview | add widget, step, select | | |
| AI chat | new, clear, providers, rollback, sign in | send (blocks the UI; silently uses the built-in planner), asset generation | abort | balance check |

Status bar text claims "DLSS 3.10 + TSR" and "hardware path tracer" without checking the hardware.

## Data loss found

- The network component was not written when a scene was saved.
- Imported meshes and textures were not saved with a scene, so a reopened scene lost them.
- The cooker replaced every imported mesh with a box of its size and packed synthesized textures,
  so an exported game did not contain the imported art.
- Genre templates wipe the scene; Undo cannot restore it. Opening another scene never asks.
- Edits made by the animation, terrain, template, ship, world, physics, vault and material panels
  bypass undo, and a later Undo of something else erases them.

## Panel state that is never saved

Blueprints, game UI documents and AI chat sessions live in memory only.

## Violations of the Laws to clear

Law 3 (honest names) and law 8 (delete what is fake): the invented profiler figures, the render
queue image, the stand-in terrain, groom, MetaHuman and vault meshes, and the success messages
for actions that did nothing (multiplayer PIE, `.aetherport`, balance check, debug views).

## Twenty standard editor tasks: what the original Studio could do

| # | task | original Studio | why |
|---|---|---|---|
| 1 | Create a new empty level | no | no New command; a genre template deletes the scene |
| 2 | Place 50 props with grid snapping | partial | one primitive per click, then drag; each new one becomes a child of the selection |
| 3 | Transform a multi-selection | partial | position nudges only |
| 4 | Group and reparent objects | no | no control |
| 5 | Box-select objects | no | not implemented |
| 6 | Edit a material and see it live | partial | two buttons; sliders broken |
| 7 | Import a textured glTF | partial | lost on reopen |
| 8 | Import an FBX | partial | lost on reopen; binary FBX needs Blender installed |
| 9 | Import PNG and EXR, assign as texture and environment | no | tiles do nothing |
| 10 | Place an imported asset where wanted | partial | placed once on import, then moved by hand |
| 11 | Lay out lights | partial | point lights only, intensity can only rise |
| 12 | Set up a camera shot | no | no way to create or aim a camera |
| 13 | Sculpt and paint terrain | no | stand-in cubes |
| 14 | Scatter foliage | no | a stand-in cube |
| 15 | Undo twenty steps | partial | untracked edits are destroyed |
| 16 | Save and reopen without loss | partial | losses listed above |
| 17 | Play in the editor | yes | capsule controller, simplified world |
| 18 | Stop and get the scene back | yes | snapshot restore |
| 19 | Find an asset by name | no | no search |
| 20 | Duplicate a prefab and override one instance | partial | can make and spawn one prefab; no override editing |

Yes: 2. Partial: 10. No: 8.
