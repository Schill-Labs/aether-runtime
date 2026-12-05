# One-page pitch

One screen. If it needs a second page, it is a GDD.

- **Title:**
- **Fantasy, one sentence:**
- **Player verb:**
- **Tier:** a key from `platforms.tiers` in `docs/studio/budgets.json` (example: `pc_min_spec`, 60 fps, 1280×800, 4096 MB VRAM).
- **Three pillars:**
  1.
  2.
  3.
- **In:** what the player can do in this milestone.
- **Out:** what will not be built. Name the cut.
- **Win:** one observable. This becomes the `goal` string for `boot_playable` or `run_plan`.
- **First playable:** the scene file or the `load_scene` id. Grey boxes are legal. Off-budget hero meshes are not.

Gate before anyone else starts: the tier exists in `crates/aether-render/src/platform.rs`, and the win sentence fits in a tool call.
