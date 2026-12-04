# Aether Engine — Windows Pipeline & Engine Session Integration Contract

This file documents the Windows pipeline, companion DCC apps, local AI services, and desktop installer layer bundled directly in the repository at `pipeline/`.

Native `aether-studio` UI buttons (`crates/aether-studio/src/pipeline_bridge.rs` + `ship_porter.rs`) and `aether-player` discover and invoke these scripts dynamically via `AETHER_PIPELINE_DIR`, sibling `pipeline/`, or ancestor `pipeline/` directories.

---

## 1. Environment Variables (Optional Overrides)

| Variable | Default / Example |
|---|---|
| `AETHER_PIPELINE_DIR` | `<repo>/pipeline` (auto-discovered) |
| `CARGO_TARGET_DIR` | `<repo>/target` |
| `BLENDER_BIN` | `C:\Program Files\Blender Foundation\Blender 5.2\blender.exe` |
| `AETHER_BLENDER` | `1` |
| `COMFYUI_URL` | `http://127.0.0.1:8189` |
| `FORGE3D_HOME` | `<parent>/forge3d` |
| `FORGE3D_API_URL` | `http://127.0.0.1:8000` |
| `OLLAMA_HOST` | `http://127.0.0.1:11434` |

---

## 2. Pipeline CLI & JSON Contracts (`aether-pipeline.cmd` / `aether_pipeline.py`)

`aether-studio` can shell out to `aether-pipeline.cmd` (or read `pipeline/tool_manifest.json` directly):

| Command | Purpose / JSON Output |
|---|---|
| `aether-pipeline doctor --json` | Probes RTX 5060 Ti VRAM, `C:` free GB, all 5 release EXEs, Blender 5.2 + addon v2, ComfyUI + `sd_xl_base_1.0.safetensors` + TRELLIS.2, Forge3D, Ollama, `.venv312` Kokoro/Whisper, Material Maker, TrenchBroom, Tiled, LDtk, Inky, Inno Setup `ISCC.exe`, Windows SDK `makeappx.exe`/`signtool.exe`. Refreshes `pipeline/tool_manifest.json`. |
| `aether-pipeline vram-switch <studio_rt\|comfyui_pbr\|forge3d_3d\|ollama_llm>` | Enforces 16 GB VRAM mutual exclusion: calls `POST http://127.0.0.1:8189/free` (`{"unload_models":true,"free_memory":true}`) and unloads active Ollama models via `keep_alive: 0` before switching GPU workloads. |
| `aether-pipeline start <studio\|host\|ollama\|comfyui\|forge3d\|all>` | Launches managed background Windows services with PID tracking under `%LOCALAPPDATA%\AetherEngine\pids\`. |
| `aether-pipeline stop <target\|all>` | Cleanly stops managed background services. |
| `aether-pipeline new-project <name> --dir <parent> --template <fps\|rpg\|sandbox>` | Scaffolds `aether_project.json`, `assets/{models,textures,materials,audio,narrative,levels,atlases,scenes}`, `config/input_profile.json`, starter `.ptex`, starter `.ink.json`, and double-click Windows `.cmd` launchers. |
| `aether-pipeline watch <project_dir> --host http://127.0.0.1:8088` | Watches `assets/` for `.glb`/`.gltf` (`gltf_validator`), `.ptex`, `*_albedo_src.png` (auto PBR normal+ORM extraction), and `.ink.json`, notifying `aether-host` via `POST /aether/call`. |
| `aether-pipeline launch-dcc <blender\|material-maker\|trenchbroom\|tiled\|ldtk\|inky> [file]` | Launches the installed Windows DCC directly from `aether-studio` ("Edit in Material Maker", "Edit in Blender", etc.). |
| `aether-pipeline pbr-from-albedo <image> <out_dir> [--roughness 0.55] [--metallic 0.05]` | Generates `<stem>_albedo.png`, `<stem>_normal.png`, `<stem>_orm.png` (R=AO, G=Rough, B=Metal), and `<stem>_albedo.png.aether.meta` (128-bit UUID). |

---

## 3. Local AI Services (RTX 5060 Ti 16 GB)

- **ComfyUI Portable (`127.0.0.1:8189`):** Located under `%FORGE3D_HOME%\engine\ComfyUI_windows_portable`.
  - **SDXL 1.0 Base checkpoint:** `models/checkpoints/sd_xl_base_1.0.safetensors` (6.46 GB — matches `build_comfyui_pbr_workflow_json` in `crates/aether-host/src/ai_hub.rs`).
  - **TRELLIS.2 3D models:** `models/diffusion_models/trellis_2_int8_convrot.safetensors`, `moge_2_vitl_normal_fp16.safetensors`, `birefnet.safetensors`, `dino_v3_L_naf_fp32.safetensors`.
  - **Workflow template:** `pipeline/workflows/comfyui_pbr_albedo_1024.json`.
- **Ollama (`127.0.0.1:11434`):** Local coding (`qwen2.5-coder:14b-instruct-q4_K_M`) and VLM (`qwen2.5vl:7b`) models.
- **Kokoro-82M + faster-whisper (`.venv312`):** Invoked via `engine/scripts/vo_facs_worker.py` for `-20 LUFS` VO + 52-FACS lip-sync JSON.

---

## 4. Blender 5.2 Live-Sync Addon v2.0

Installed at `%APPDATA%\Blender Foundation\Blender\5.2\scripts\addons\aether_blender_addon.py` (source: `pipeline/dcc/aether_blender_addon.py`):
- `aether.push_scene_glb` — Y-up GLB export + live push to `POST /aether/call` (`native_import_asset`)
- `aether.export_and_validate` — exports GLB + runs `gltf_validator.exe` before pushing
- `aether.mark_convcolonly` — tags selected meshes with `_convcolonly` for automatic `parry3d` convex collision
- `aether.preview_decimate_lod` — cycles non-destructive 50% / 25% / 10% / Off LOD preview
- `aether.pack_orm_channels` — packs AO/Roughness/Metallic into `*_orm.png`

---

## 5. Windows Desktop Distribution Outputs (`dist-windows/AetherSuite-0.1.0/`)

Built by `powershell -ExecutionPolicy Bypass -File .\pipeline\build_windows_suite.ps1`:
1. `portable\` — Full portable Windows x64 suite (all 5 release EXEs + `gltf_validator.exe` + `pipeline\` + `scripts\` + studio assets + `.cmd` launchers)
2. `AetherStudio-Setup-0.1.0-x64.exe` — Compiled Inno Setup 6 Windows installer (Start Menu, Desktop shortcut, `.aether`/`.apak` HKCU file associations, uninstaller)
3. `AetherStudio-0.1.0-x64.msix` — Compiled Windows 11 MSIX package (`makeappx.exe` with generated PNG logos & `.aether` association)
4. `SHA256SUMS.txt` & `SUITE_MANIFEST.json`
5. `pipeline/register_windows_shell.ps1` — Standalone HKCU-only `.aether`/`.apak` file association installer/uninstaller (zero admin elevation required)

---

## 6. Custom Aether Game Harness (`aether-harness.cmd` & HARNESS Protocol v1.2)

Lives in `pipeline/harness/` and is bundled into every portable/installer build (`aether-harness.cmd` on `PATH` in `DevShell`):

| Command | Purpose / Output |
|---|---|
| `aether-harness init <dir> --genre <fps\|rpg\|coop\|tycoon\|sandbox>` | Scaffolds `harness.json`, `invariants.json`, `scenarios/*.json`, `docs/{GAME,PLAN,DECISIONS,LESSONS,PLAYTEST,ASSETS,HUMAN_TODO}.md`, `AGENTS.md`, and `Run Harness Verify.cmd`. Automatically called by `aether-pipeline new-project`. |
| `aether-harness context --project <dir>` | Returns project briefing, current progression gate, last verify status, top 5 cross-project lessons (`%USERPROFILE%\.aether-harness\lessons.jsonl`), and playbooks list. |
| `aether-harness gate --project <dir>` | Evaluates `SETUP → DESIGN → L3_PLAYABLE → L4_CONTENT → L5_POLISH → L6_SHIP` gates and returns `next_action` JSON (ideal for `aether-studio` status bar/panel). |
| `aether-harness verify --fast\|--full --project <dir>` | Master studio verification (`run`, `scenarios`, `determinism`, `fuzz`, `feel`, DX12 `screenshot`, 48 kHz `audio-proof`, SHA-256 `save-proof`, Ink `story-proof`, `cook-verify`, `playtest-critic`). Persists `.harness/last_verify.json` and auto-logs recovery lessons. |
| `aether-harness filmstrip --project <dir>` | Captures multi-frame DX12 GPU screenshots + stitches `contact_sheet.png`. |
| `aether-harness session --commands "..." --checkpoint <lbl> / --replay <file>` | Lockstep HARNESS Protocol v1.2 control (`set`, `release`, `tap`, `step`, `snap`, `shot`, `quit`) with deterministic checkpoint/replay verification. |
| `aether-harness playtest-critic --project <dir> [--vlm]` | Runs Aether `playtest_critic` (NavMesh3D + Physics + optional Ollama `qwen2.5vl:7b` VLM critique with automatic 16 GB `vram-switch`). |
| `aether-harness benchmark-oneshot` | End-to-end scored (0–100) Aether Windows One-Shot Game Benchmark receipt. |

**Protocol v1.2 Probe:** `pipeline/harness/aether_probe.py` implements 100% of `Schill-Labs/game-harness` `PROTOCOL.md` v1.2 directly over `aether-host.exe --agent-stdio`, so it also plugs straight into `Schill-Labs/game-harness` as `"engine": "custom"`.

