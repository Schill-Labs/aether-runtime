# Character & Animation Status (`ag/characters`)

## Current Verdict: **BEHIND** (Visual & Animation Parity vs Unreal 5.8)

Committed evidence: `evidence/characters/2026-12-04/result.json`.

- **Asset source:** Blender-generated synthetic test rig (`assets/synthetic_coliseum_rig/synthetic_coliseum_rig.json`, Mixamo 52-bone naming convention). **Not real Mixamo motion capture** (`"real_mixamo_assets": false`; `<workspace>/mixamo-inbox` is empty).
- **Where Aether Player is BEHIND UE 5.8 (plainly):**
  - Foot slide up to **~153 mm** peak (avg **~8.7 mm**) on the 480-frame choreography.
  - Peak joint position jump **~269 mm** (30 fps capture step) and peak transition substep jump **~186 mm**.
  - FP ADS/reload visual framing and TP two-hand carbine grip / HitReaction peak pose still trail UE 5.8.
  - No geometric mesh LODs yet (all 40 benchmark characters share one 6,184-vertex synthetic mesh).
- **What IS working in shipped `aether-player`:**
  - GPU skeletal skinning (`register_skinned_mesh` / `upload_skinning_frame_slices`), hardware RT ground shadows (`rt_shadows_enabled: true`), `prev_transform` motion vectors, fixed-step `1/60 s` tick accumulator (`step_fixed_tick` / `step_accumulated`), and time-based 3-tier LOD (`60 / 30 / 15 Hz`).
  - Scene entities carrying `UnifiedEntity.smart_anim` animate automatically in `aether-player` via `SceneAnimatedCharacterSystem` without editing `scene_runtime.rs`.
  - Runtime asset resolution (`AETHER_ASSET_ROOT` / executable directory / working directory) with explicit errors on missing rigs (no baked `CARGO_MANIFEST_DIR` and no silent procedural fallback).

---

## Regenerating Assets, `.apak`, and Evidence

Generated `.fbx` files and `scenes/coliseum_anim.apak` are kept out of git to control repository size. Regenerate from `<repo>`:

```powershell
# 1. Regenerate synthetic test rig FBXs + JSON (requires Blender)
blender -b --factory-startup -noaudio --python scripts/generate_synthetic_coliseum_rig.py
blender -b --factory-startup -noaudio --python scripts/generate_synthetic_test_pack.py

# 2. Build scenes/coliseum_anim.apak
cargo run --locked -j 3 -p aether-studio --example build_coliseum_apak

# 3. Run aether-player proves (40-char 1080p bench, FP/TP showcase, 480-frame choreography)
cargo run --release --locked -j 3 -p aether-player -- --benchmark-skinned 40 --width 1920 --height 1080 --capture-dir evidence/characters/2026-12-04/bench40
cargo run --release --locked -j 3 -p aether-player -- --character-showcase evidence/characters/2026-12-04/showcase --width 960 --height 540
cargo run --release --locked -j 3 -p aether-player -- --choreography assets/synthetic_coliseum_rig/synthetic_coliseum_choreography.json --capture-dir evidence/characters/2026-12-04/aether_vs_ue --width 960 --height 540

# 4. Run matched UE 5.8 capture (requires UE 5.8 installed)
powershell -ExecutionPolicy Bypass -File scripts/run_ue_coliseum_anim.ps1 -EvidenceDir evidence/characters/2026-12-04/ue_capture

# 5. Compose compressed WebP side-by-side + showcase + result.json
python scripts/compose_character_evidence.py --out-dir evidence/characters/2026-12-04 --ue-frames evidence/characters/2026-12-04/ue_capture/ue_frames --ue-metrics evidence/characters/2026-12-04/ue_capture/ue_metrics.json --cleanup-raw
```

---

## Real Mixamo Inbox Workflow (Owner-Provided Assets)

Place owner-supplied Adobe Mixamo `.fbx` files in `<workspace>/mixamo-inbox` (beside `<repo>`; never auto-downloaded):
1. 1 skinned Mixamo character `.fbx` (T-pose, With Skin, 52-bone hierarchy).
2. 11 animation `.fbx` clips (`Idle`, `Walk`, `Run`, `Strafe Left`, `Strafe Right`, `Turn Left 90`, `Turn Right 90`, `Jump`, `Land`, `Rifle Aim Idle`, `Hit Reaction`).
Once present, ingest via Aether's Mixamo 52-bone convention importer and regenerate the side-by-side under a new evidence folder marked `"real_mixamo_assets": true`.
