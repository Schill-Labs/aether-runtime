# Aether Studio: the editor core

How the editing loop works after the `ag/editor` stream, and what it does not do. The state before
is in [STUDIO_AUDIT.md](STUDIO_AUDIT.md).

## One command system

Every edit is a named command in `aether-editor` (core) or `aether-host` (files, content, export).
Each has typed arguments, range checks and one undo step. The same commands serve:

- the Studio's keys, buttons, details panel, gizmos and content browser,
- the command palette (Ctrl+P),
- agents, as the tools `ed_<name>`.

Older panels (material, animation, terrain, world, physics, cinema, vault, ship) still write to the
scene directly. Those writes are noticed and put into the same undo history as a "panel edit", so
Undo no longer destroys them, but they are not named commands and agents cannot call them.

## Using it

| to | do |
|---|---|
| select | click; Ctrl or Shift click in the outliner; drag from empty space for a box |
| move, rotate, scale | W, E, R and drag; X switches world and local; Snap button |
| fly | hold the right button, W A S D Q E, Shift for speed; F frames the selection |
| edit | Ctrl+D, Delete, Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+G, Ctrl+Shift+G, Ctrl+Z, Ctrl+Y |
| change any field | Details panel; type and press Enter; applies to the whole selection |
| anything else | Ctrl+P |
| use art | Content tab, Project..., Import... or drop files; drag tiles into the viewport |

The "Game" view uses the same renderer, assets and settings as `aether-player`. Graphics presets in
the toolbar leave that view and the status bar says so.

## Measurements

Reproduce:

```
cargo run --release --locked -p aether-studio --example editor_bench -- evidence/editor/<date>/speed
```

```
AETHER_EVIDENCE_DIR=<repo>/evidence/editor/<date>/tasks cargo test --release --locked -p aether-studio --test editor_tasks
```

Results of 2026-12-04 are in `evidence/editor/2026-12-04/`. They were taken offscreen on a shared
16-thread PC while other builds could be running.

## Not done

- Play in editor is still the older preview in `pie.rs`, not the shipped runtime.
- No terrain sculpting or painting; foliage scatter is a flat disc.
- No outliner drag and drop, light or camera gizmos, sequencer, or node graph editing by command.
- Binary FBX needs Blender installed. Skinned meshes import as static.
- A reimport replaces geometry and textures, not the material values already in a scene.
- Opening a project decodes the assets the scene uses on the interface thread.
- The renderer draws at most 16,384 objects.
- The hollow panels listed in the audit are still there.
- Nobody has used the window by hand in this stream; all checks drive the input layer offscreen.
