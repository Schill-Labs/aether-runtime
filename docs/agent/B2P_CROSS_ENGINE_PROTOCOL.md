# Cross-Engine Fair Comparison Protocol: Brief to Playable (Aether vs Unreal 5.8 vs Unity)

This note defines how the five Brief-to-Playable (B2P) briefs under `bench/b2p/briefs/` would be run against **Unreal Engine 5.8** and **Unity** on the same machine (`MIKETEST`) so Pillar B comparisons are apples-to-apples. **Do not run competitor suites until Aether's own baseline is recorded.**

## 1. Shared Invariants (Must Be Identical Across All Three Engines)
- **Written briefs:** The exact same five `.md` brief files (`01_three_keys_room.md` through `05_coliseum_slice_lite.md`), with no engine-specific hints added to the prompt.
- **Model & decoding:** Identical LLM model, provider, temperature, max output tokens, wall-clock budget, and tool-call budget from each brief's `.spec.json`.
- **Zero human edits:** `human_interventions == 0` is mandatory to count as a pass. Any manual editor click, blueprint edit, or C#/C++ fix invalidates the run.
- **Independent checker:** The driver agent can never mark itself passing. After the driver exits, a separate checker reloads the saved project/scene in a fresh headless engine process and runs the same logical acceptance checks:
  1. Integrity & anti-cheat audit (no spec modification, no hardcoded win flags, no pre-baked template shortcuts).
  2. Clean project/scene reload in a fresh process.
  3. Required entity roles, counts, and spatial separation.
  4. Negative-guard playtest (cannot win before completing prerequisites).
  5. Scripted win playtest (and lose playtest for Brief 02) via simulated player input.
  6. Zero engine/script/compile errors in the checker log.
  7. Frame-time budget (`<= 16.67 ms` mean at matched resolution `1280x720`, 3 warmup + 10 measured frames, same GPU timer scope on `MIKETEST`; note that Aether's fast local smoke runs in `bench/b2p/runner.py` default to `640x360`, so cross-engine runs must pass matched `--width 1280 --height 720`).
- **Unified evidence schema:** Every engine writes the same `evidence/agent/b2p/<date>-<brief>-<engine>-<driver>/result.json` format (pass/fail per check, wall-clock time, cold-start/compile overhead, tool calls, failed calls, tokens/cost, human interventions, saved scene/project hash, frame-time stats, and captured PNG for later visual scoring).

## 2. Unreal Engine 5.8 Harness
- **Driver transport:** Headless or editor-attached Unreal MCP / Python Editor Script bridge driving `UnrealEditor-Cmd.exe` against a fresh blank project template per run (no starter gameplay templates or pre-built AI/weapon blueprints).
- **Authoring surface:** Standard UE Python API (`unreal.EditorLevelLibrary`, Blueprint/PCG/Material/NavMesh/Sequencer APIs, or C++ project compilation if the driver chooses C++).
- **Independent checker:** Launches a fresh `UnrealEditor-Cmd.exe <Project>.uproject -ExecCmds="Automation RunTests B2P.<BriefId>" -unattended -nop4 -nosplash -RenderOffScreen` (GPU-backed offscreen rendering on `MIKETEST`, never `-NullRHI` for frame-time checks).
- **Input & state verification:** Uses Unreal Functional Testing (`AFunctionalTest`) / `EnhancedInput` injection to replay the exact guard and win/lose input sequences, queries actor tags/locations and game-state variables from the live PIE/Automation world, records `stat unit` / GPU frame time, and captures a frame via `AutomationLibrary::TakeAutomationScreenshot`.

## 3. Unity Harness
- **Driver transport:** Unity MCP / CLI bridge driving `Unity.exe -batchmode` against a fresh empty URP/HDRP project per run (no third-party gameplay kits).
- **Authoring surface:** Standard Unity Editor C# API (`UnityEditor`, `AssetDatabase`, `EditorSceneManager`, `NavMeshBuilder`, C# `MonoBehaviour` scripts compiled by Unity's domain reload).
- **Independent checker:** Launches a fresh `Unity.exe -batchmode -projectPath <Project> -runTests -testPlatform PlayMode -testFilter B2P.<BriefId> -testResults results.xml` with GPU rendering enabled (not `-nographics` for frame-time and screenshot checks).
- **Input & state verification:** Uses Unity Test Framework PlayMode + `InputSystemTestFixture` to replay the guard and win/lose input sequences, inspects loaded scene `GameObject` tags/positions and gameplay state, measures `FrameTimingManager` GPU/CPU frame times over matched warmup + measured frames, and captures a frame via `ScreenCapture.CaptureScreenshot`.

## 4. Fair Time & Cost Accounting
Because Unreal and Unity incur substantial project startup, shader compilation, and C++/C# domain-reload overhead compared to Aether's single native binary, every `result.json` reports **both**:
1. `total_wall_clock_s`: end-to-end time from handing the brief to the driver until the saved scene is ready (this is the headline Pillar B speed number, because agents genuinely wait on compiles and editor boots).
2. `engine_overhead_s` (cold boot + shader/script compile) vs `agent_active_s`: broken out separately so bottlenecks are transparent without hiding real iteration cost.
