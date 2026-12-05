# Checks after the lead review, 2026-12-05

Run on the final code of the review fixes. Cargo ran with `-j 2 --offline`.

| check | result |
|---|---|
| `cargo clippy --workspace --locked --all-targets -- -D warnings -A clippy::needless_range_loop` | clean |
| `cargo test --locked -p aether-core -p aether-agent -p aether-editor -p aether-player --no-fail-fast` | 567 passed, 0 failed |
| `cargo test --locked -p aether-host --no-fail-fast` | 208 passed, 0 failed |
| `cargo test --locked -p aether-studio --no-fail-fast` (the whole suite in one run) | 57 passed, 0 failed |
| `cargo test --locked -p aether-render --no-fail-fast` | 183 passed, 0 failed, 2 ignored |
| `node saas/self-check.mjs` | ok |

An earlier overnight run of the renderer unit tests stopped making progress with its tests waiting
and was ended after more than eight hours. Another build tree's GPU test on the same machine had
stalled in the same period. The rerun finished in 79 s with no failure. The cause was not found.

# Checks before the lead review, 2026-12-04

| check | result |
|---|---|
| `cargo clippy --workspace --locked --all-targets -- -D warnings -A clippy::needless_range_loop` | clean |
| `cargo test --locked -p aether-core -p aether-agent -p aether-host` | 744 passed, 0 failed |
| `cargo test --locked -p aether-editor` | 12 passed |
| `cargo test --locked -p aether-player` | 12 passed |
| `cargo test --locked -p aether-studio` | 55 passed and 1 failed; the failure was an older test that dropped a scene file over unsaved work. It now expects the question, and its file passes 4 of 4 |
| `cargo test --locked -p aether-render` | 182 passed, 2 ignored |
| `node saas/self-check.mjs` | ok |

The allowed lint is for `crates/aether-core/src/playtest.rs`, which belongs to another stream.
Cargo ran with `-j 2 --offline`.

# Challenger pass

A separate read-only reviewer tried to break the result. All findings were fixed.

| finding | test that fails without the fix |
|---|---|
| a discard request stayed armed; scene files dropped or browsed replaced unsaved work | `discard_must_be_asked_again_after_more_work` |
| huge numbers saved as `null` and the scene would not reopen | `numbers_that_would_overflow_are_refused` |
| scatter and batch could create entities without bound | `creation_is_capped_per_step` |
| runtime-mirrored entities came back after delete | `editor_commands_hold_against_the_older_tools` |
| editor weather edits were overwritten at save | `editor_commands_hold_against_the_older_tools` |
| `ed_scene_new` discarded other tools' edits without asking | `editor_commands_hold_against_the_older_tools` |
| session weather changes could not be undone | `session_weather_changes_can_be_undone` |
| sequence playback filled the undo history | `playback_is_not_history_and_snap_commands_reach_the_gizmo` |
| snap values set by command were overwritten by the gizmo | `playback_is_not_history_and_snap_commands_reach_the_gizmo` |
| switching projects reused another project's cached assets | `switching_projects_reloads_assets_with_the_same_id` |
| drag and drop placed objects in the wrong spot | `dragging_into_the_viewport_places_and_textures` |
| the command palette let clicks through and was missing on other tabs | `the_palette_is_modal` |
| import staging folders could be shared; reopening released reservations | `reservations_survive_reopening_and_spaced_texture_names_are_copied` |
| OBJ texture names with spaces were not copied | `reservations_survive_reopening_and_spaced_texture_names_are_copied` |

Not covered by its own assertion: the refusal of `ed_scene_new` inside an open scene transaction,
and the unique staging folder per import job.
