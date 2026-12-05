# Morph Targets (Blend Shapes) in Aether

This document describes Aether's generic morph target (blend shape) pipeline across `aether-core` and `aether-host`.

## Overview

Aether previously supported a fixed 52-channel ARKit/FACS rig (`MorphTargetRig` in `crates/aether-core/src/character_ai.rs` and `SkinnedMorphDelta` in `crates/aether-core/src/skinned_primitives.rs`), while glTF import (`crates/aether-host/src/asset_import.rs`) only counted targets and skipped `weights` animation channels.

The generic morph target system in `crates/aether-core/src/morph.rs` extends (without replacing or breaking) the existing FACS APIs to support arbitrary named targets, dense and sparse deltas, deterministic CPU blending, morph-then-skin evaluation, glTF 2.0 import, and keyframed morph weight animation alongside skeletal tracks.

## Data Model (`aether_core::morph`)

- **`MorphTargetSet`**: per-mesh collection of ordered `NamedMorphTarget`s plus `vertex_count`.
- **`NamedMorphTarget`**: holds `name`, `default_weight`, and `deltas: MorphDeltaStorage`.
- **`MorphDeltaStorage`**:
  - `Sparse(Vec<SparseMorphDelta>)`: stores only affected vertices (`vertex_index`, `position`, `normal`, `tangent`), canonicalized in ascending `vertex_index` order.
  - `Dense(DenseMorphDeltas)`: stores full per-vertex `positions`, `normals`, and `tangents` vectors (any unused attribute vector may remain empty).

### ARKit / FACS Bridge

Existing 52-channel FACS types continue working unchanged and map cleanly onto `MorphTargetSet` by name:

- **`FacsMorphMapping`**: precomputes `(facs_channel, target_index)` pairs from target names using exact match, ASCII case-insensitive match, then prefix-stripped / normalized matching (supporting `jawOpen`, `jaw_open`, `ARKit.eyeBlinkLeft`, `eyeBlink_L` / `eyeBlink_R`, etc.). Unmapped custom targets keep their own default or animated weights untouched.
- **`MorphTargetRig::to_morph_target_set`**, **`MorphTargetRig::from_morph_target_set`**, **`MorphTargetRig::weights_for_target_set`**.
- **`SkinnedMeshBlueprint::to_morph_target_set`**: groups procedural FACS `SkinnedMorphDelta`s into a sparse `MorphTargetSet`.

## Deterministic CPU Evaluation & GPU-Ready Packed Layout

### CPU Evaluator

`MorphTargetSet::evaluate_cpu` / `evaluate_cpu_into` (and free helper `evaluate_morph_targets`):

- **Arbitrary finite weights**: supports `0`, `1`, mixed, negative, and overdrive (`> 1.0`) weights; non-finite values are treated as `0.0`.
- **Zero-weight fast path**: when no target has `|w| > MORPH_WEIGHT_EPSILON` (`1e-7`), base positions, normals, and tangents are copied directly without reading deltas or renormalizing.
- **Sparse fast path**: sparse targets iterate only displaced vertices and track dirty normals/tangents so untouched vertices skip renormalization.
- **Normal & tangent sanitization**: modified normals are renormalized (falling back to the base unit normal or `+Y` if deltas cancel to zero). Modified tangents are Gram-Schmidt re-orthogonalized against the final normal while preserving handedness `w` (`±1.0`).
- **Determinism**: targets accumulate in ascending index order and sparse deltas are sorted by `vertex_index`, producing bit-identical output across repeated runs.

### Packed GPU-Ready Layout

Plain `#[repr(C)]`, GPU-agnostic data structs in `aether-core` (no `wgpu` dependency):

- **`PackedMorphMeshGpu`**: vertex-major Compressed Sparse Row (CSR) layout:
  - `vertex_ranges: Vec<PackedMorphVertexRange>` (`offset: u32, count: u32`, 8 bytes)
  - `deltas: Vec<PackedMorphDelta>` (`pos_delta`, `vertex_index`, `normal_delta`, `target_index`, `tangent_delta`, `flags` — 48 bytes, std430/WGSL 16-byte aligned)
  - `target_delta_counts: Vec<u32>` for VRAM telemetry
- **`PackedMorphFrameGpu`**:
  - `active_targets: Vec<ActiveMorphTarget>` (`target_index`, `weight`, padding — 16 bytes) for early-out or active-target dispatch, plus `top_k_active(max_active)` sorted by `|weight|` descending with ascending index tie-break
  - `weights: Vec<f32>` dense weight array indexed by `target_index`
- `PackedMorphMeshGpu::evaluate_cpu` provides a CPU reference matching the intended compute/vertex shader pass.

## Order of Operations with Skinning

Morph targets are always evaluated **first** in mesh bind space, followed by Linear Blend Skinning (LBS) **second**:

```text
bind_vertex -> apply morph deltas + renormalize normal -> apply LBS skin_matrices
```

Applying morphs before skinning ensures displacements and morphed normals rotate and translate with their driving bones rather than remaining fixed in bind-pose orientation.

- **`aether_core::animation::morph_and_skin_vertices`** and **`morph_and_skin_vertices_par`** integrate directly alongside `skin_vertices` / `skin_vertices_par` and fast-path directly to `skin_vertices` when no morph weights are active.

## Morph Weight Animation Sampling

- **`MorphWeightTrack`** stores keyframed morph weight curves using the glTF 2.0 layout:
  - `Interpolation::Step` and `Interpolation::Linear`: `K * M` flat floats.
  - `Interpolation::CubicSpline`: `K * 3 * M` flat floats storing `[in_tangent, value, out_tangent]` per keyframe, evaluated with the exact glTF 2.0 Appendix C Hermite cubic polynomial.
- **`AnimationClip::morph_tracks`** stores morph weight tracks alongside skeletal bone `channels`.
  - `sample_morph_weights`, `sample_morph_weights_clamped`, `sample_morph_weights_for_set`, `sample_with_morphs`, `sample_with_morph_set`, `sample_facs_weights`.
- **`AnimationPlayer::evaluate_morph_weights`** and **`evaluate_with_morphs`** crossfade both bone transforms and morph weights by `blend_weight`.
- **`AnimRuntimeInstance::step_and_evaluate`** projects FACS-named clip morph tracks into `GpuPoseOutput::morph_weights` when present, while **`step_and_evaluate_with_morphs`** also returns the full arbitrary-N weight vector for a `MorphTargetSet`.

## glTF 2.0 / GLB Import (`crates/aether-host/src/asset_import.rs`)

`extract_gltf_skeleton_and_morphs` extracts:

- Per-primitive morph targets into `ImportedScene::morph_target_sets: Vec<ImportedMorphTargets>` (in mesh-local bind space, matching `ImportedPart::bind_vertices` for morph-then-skin):
  - `POSITION`, `NORMAL`, and `TANGENT` (`VEC3`) delta accessors (`F32` and normalized integer component types).
  - Sparse-only accessors (no `bufferView`, preserved directly as `MorphDeltaStorage::Sparse`), dense accessors, and sparse-over-dense accessors (`bufferView` + `sparse` override).
  - Target names from `mesh.extras.targetNames` (fallback: `primitive.extras.targetNames`, then `target_{i}`).
  - Default weights from `node.weights` (when present) overriding `mesh.weights` (default `0.0`).
- Animation channels with `target.path == "weights"` into `AnimationClip::morph_tracks` (`STEP`, `LINEAR`, `CUBICSPLINE`), including morph-only animation clips with no skeletal channels.

## Known Limits & Follow-Ups

- **GPU renderer upload (`aether-render/src/skinning_rt.rs`)**: the current compute skinning pipeline is fixed at 52 ARKit channels (`MAX_ARKIT_MORPHS = 52`). Follow-up: upload `PackedMorphMeshGpu` + `PackedMorphFrameGpu` storage buffers to support arbitrary `N` targets and tangent deltas on GPU.
- **Host/editor runtime wiring (`crates/aether-host/src/app.rs`)**: pass `ImportedScene::morph_target_sets` into the live scene/renderer and `AnimEditorState` so imported arbitrary blend shapes deform live in the viewport.
- **MCP tooling (`crates/aether-host/src/mcp_schemas.rs`, `app.rs`)**: expose inspect/override tools (e.g., `list_morph_targets`, `set_morph_weight`) for agent-driven arbitrary blend shapes beyond the 52 FACS channels.
- **FBX blend shapes**: out of scope here; depends on PR #812's `aether-fbx` crate to parse FBX `BlendShape` / `BlendShapeChannel` deformers and `DeformPercent` animation curves into `MorphTargetSet` and `MorphWeightTrack`.
- **LOD decimation**: `generate_lod_for_scene` clears `morph_target_sets` because decimation re-indexes vertices; preserving morph deltas across LODs requires vertex-remapping or delta projection during simplification.
