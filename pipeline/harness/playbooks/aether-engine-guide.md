# Aether Engine Guide for AI Agents

Every game built on Aether Engine uses the native Rust engine (`aether-studio.exe`, `aether-host.exe`, `aether-player.exe`, `aether-cook.exe`) paired with the Windows Pipeline (`aether-pipeline.cmd`) and Aether Game Harness (`aether-harness.cmd`).

## 1. Golden Loop
1. Start every session with:
   ```cmd
   aether-harness context
   aether-harness gate
   ```
2. Build in small, verifiable slices using Aether's native MCP tools (`native_greybox`, `native_import_ptex`, `native_pack_atlas`, `native_save_slot`, `native_input_profile`, `narrative_load_story`, `native_ai_orchestrate_asset`, `playtest_critic`).
3. Never claim a slice works without running `aether-harness verify --fast` (during iteration) or `aether-harness verify --full` (before milestone sign-off).

## 2. Native Authoring & Asset Pipeline
- **Level Blockout:** Start with `native_greybox` (parametric RoomShell with doorways, stairs, ramps, arches, splines — auto-registers `parry3d` colliders and exports glTF-validated GLB) or **TrenchBroom** (`.map`).
- **Hero Assets:** Use **Blender 5.2** with the installed **Aether Live Sync v2** addon (`Push to Aether`, `Export + glTF Validate`, `Tag Selected as Collision Hull` `_convcolonly`, `Toggle LOD Preview`, `Pack ORM Texture`) or **Forge3D TRELLIS.2** via `native_ai_orchestrate_asset`.
- **PBR Materials:** Author `.ptex` in **Material Maker** (`native_import_ptex`), generate local textures via **ComfyUI SDXL 1.0** (`127.0.0.1:8189`), and run `aether-pipeline pbr-from-albedo` for Normal + ORM + `.aether.meta` UUIDs.
- **Narrative & VO:** Author branching stories in **Inky** (`.ink.json`) and generate `-20 LUFS` VO + 52-FACS lip-sync via `native_vo_generate`.
- **16 GB VRAM Rule (RTX 5060 Ti):** Always run `aether-pipeline vram-switch <studio_rt|comfyui_pbr|forge3d_3d|ollama_llm>` before switching between heavy GPU workloads.
