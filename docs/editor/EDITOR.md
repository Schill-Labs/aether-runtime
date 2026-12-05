# Aether Studio: the editor core

How the editing loop works after the `ag/editor` stream, and what it does not do. The state before
is in [STUDIO_AUDIT.md](STUDIO_AUDIT.md).

## One command system

Every edit is a named command in `aether-editor` (core) or `aether-host` (files, content, export).
Each has typed arguments, range checks and one undo step. The same commands serve:

- the Studio's keys, buttons, details panel, gizmos and content browser,
- the command palette (Ctrl+P or Ctrl+K),
- agents, as the tools `ed_<name>`.

The material graph panel's apply button and scripted inspector edits go through the same commands.
Other older panels (animation, terrain, world, physics, cinema, vault, ship, templates) still write
to the scene directly. Those writes are noticed and put into the same undo history as a "panel edit", so
Undo no longer destroys them, but they are not named commands and agents cannot call them.

## Using it

| to | do |
|---|---|
| select | click; Ctrl or Shift click in the outliner; drag from empty space for a box |
| move, rotate, scale | W, E, R and drag; X switches world and local; Snap button |
| fly | hold the right button, W A S D Q E, Shift for speed; F frames the selection |
| edit | Ctrl+D, Delete, Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+G, Ctrl+Shift+G, Ctrl+Z, Ctrl+Y |
| change any field | Details panel; type and press Enter; applies to the whole selection |
| anything else | Ctrl+P or Ctrl+K: fuzzy search of every command, panel, tool and tab |
| open a panel | the Outliner, Details and Content buttons on the bottom strip (or the palette); Mat, Anim, Terr and the other tools sit beside them; the x in a panel's corner closes it |
| hide everything | F11 (Esc leaves it): the viewport takes the whole window |
| reset the panels | palette: Reset Layout |
| use art | Content tab, Project..., Import... or drop files; drag tiles into the viewport |

The "Game" view uses the same renderer, assets and settings as `aether-player`. Graphics presets in
the toolbar leave that view and the status bar says so.

## Layout

The default window is a slim toolbar, one thin strip along the bottom and the 3D viewport in
between: 95% of a 1920x1080 window and 92% of 1280x720 (the old fixed layout gave 42%). The
Outliner (left), Details (right) and Content browser (bottom) are drawers that open from the
strip, push the viewport aside while open, can be resized by dragging their inner edge, and close
with the x in their corner. Selecting an object shows a small card in the viewport corner (name,
position, Details, Frame, Duplicate) so common edits need no panel. Which drawers are open and how
big they are is saved to `%LOCALAPPDATA%\AetherStudio\layout.json` (or the `--layout-file`
path) and restored at the next start. Focus mode is not saved. `--open-panel <name|all>` and
`--focus-mode` start with drawers open or hidden, which the `--capture-png` screenshots use.
Layout code: `crates/aether-studio/src/chrome.rs` (state, sizes, command list) and `chrome_ui.rs`
(drawing); the test is `tests/chrome_layout.rs`.

There is no console or log panel yet; the status line on the strip shows the last message.

## Measurements

Reproduce:

```
cargo run --release --locked -p aether-studio --example editor_bench -- evidence/editor/<date>/speed
```

```
AETHER_TASK_RUNS=5 AETHER_EVIDENCE_DIR=<repo>/evidence/editor/<date>/tasks cargo test --release --locked -p aether-studio --test editor_tasks
python docs/editor/compare_tasks.py evidence/editor/<date>/tasks
```

The first writes every run and the median to `tasks.json` and `tasks.md`. The second joins them with
the Unreal runs in `tasks/unreal/` into `comparison.json` and `comparison.md`.

Results of 2026-12-04 are in `evidence/editor/2026-12-04/`. They were taken offscreen on a shared
16-thread PC while other builds could be running.

## Compared with the Unreal Editor

`docs/editor/unreal_tasks.py` times the tasks Unreal 5.8 can run headless. The table is in
`evidence/editor/<date>/tasks/comparison.md`. It is not like for like: Unreal drew no frames there
and several tasks differ in scope. It does not show that Aether is faster on each task, and nobody
was timed by hand in either editor.

## Swapping the play-in-editor runtime

Entering, stepping and leaving play mode go through the `PlaySession` trait in `pie.rs`. Another
runtime implements it, advances itself from its own subsystem hook, and is returned by
`StudioApp::play_session`. The preview runtime's tick writes only through the `PlayWorld` trait;
`HostPlayWorld` is its implementation over the editor scene.

## Limits

The renderer draws at most 16,384 objects; its per-object buffers start at 1,024 and grow. Undo
keeps at most 1,000 steps and about 256 MB, always including the newest step. Texture compression
uses at most one thread per logical processor. File paths given by agents must lie inside the
project.

## Look and feel

- `theme.rs` is the design system: a 4/8 px spacing scale, a type scale, one accent colour,
  hover, pressed, disabled and focus states, rounded corners, and vector icons drawn in code.
  Every control has a tooltip with its name and shortcut after a short hover.
- The toolbar is grouped (file, edit, transform tools, view modes, play) with Play as the
  primary action.
- Details has collapsible sections, two aligned columns, checkboxes, drag-number fields with
  units, dropdowns for enums, a search box and a reset-to-default button per changed property.
- The content browser shows project content by default, with a folder tree, a breadcrumb, type
  chips, search, a size slider and folder captions on duplicate names.
- The outliner has type icons, eye toggles, expand arrows, a search box and multi-select.
- The Console tab of the bottom drawer shows an in-memory log (2,000 lines) with level filters,
  search, and a command line that runs what the palette runs.
- First run shows a welcome screen (templates, recent projects), then five hints. "Don't show
  again" is kept in the layout file; Reset layout does not bring them back.

## Not done

- Play in editor is still the older preview in `pie.rs`, not the shipped runtime.
- The first mesh or material kind of its type in a viewport causes a rebuild hitch of about 65 ms,
  and new textures are compressed the first time on the interface thread.
- A cooked export made by the older `native_cook_and_package` tool still uses its own cook path.
- A custom sky loaded through the older session tool does not show in the Game view.
- 20 tasks are timed as scripts only. No human timings exist.
- No terrain sculpting or painting; foliage scatter is a flat disc.
- No outliner drag and drop, light or camera gizmos, sequencer, or node graph editing by command.
- Binary FBX needs Blender installed. Skinned meshes import as static.
- A reimport replaces geometry and textures, not the material values already in a scene.
- Opening a project decodes the assets the scene uses on the interface thread.
- The hollow panels listed in the audit are still there.
- Nobody has used the window by hand in this stream; all checks drive the input layer offscreen.
