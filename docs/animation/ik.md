# Procedural Inverse Kinematics & Look-At (`crates/aether-ik`)

`crates/aether-ik` provides pure-math, deterministic, allocation-lean procedural Inverse Kinematics for the Aether engine:

1. **Two-Bone Analytic IK** (`aether_ik::two_bone`) — arms and legs with pole vector, C1 Soft-IK, translation-based stretch limits, interior bend-angle bounds, explicit pole twist, and swing-twist twist-bone distribution.
2. **Multi-Bone Chain IK** (`aether_ik::chain`) — **FABRIK**, **CCD**, and **Hybrid FABRIK+CCD** for tails, spines, tentacles, and articulated chains with quaternion swing-twist **Hinge**, **Cone**, and **EllipticalCone** joint limits (`aether_ik::constraints`).
3. **Multi-Bone Look-At / Aim** (`aether_ik::look_at`) — weighted proximal-to-distal distribution (spine → chest → neck → head) with automatic limit-overflow cascade, per-bone analytical critically damped rotational springs, binocular eye convergence (VOR), and optional deterministic eye saccades.
4. **Terrain Foot IK** (`aether_ik::foot_ik`) — abstract `GroundRaycaster` trait (plus single- or 3-ray ankle/toe/heel probing), lowest-foot pelvis vertical solve with cliff-edge safety, yaw-preserving clamped slope alignment, curve-or-heuristic foot planting/locking with hysteresis, and stride/overstretch release.
5. **Pipeline Integration & Adapters** (`aether_ik::pipeline`, `aether_ik::adapter`) — composable `IkPass` with weighted on/off blending, enforced **`AnimGraph → IK → Jiggle → Skinning`** ordering via `AnimIkJigglePipeline`, and thin AoS/SoA/Jiggle-world adapters.

---

## Architecture & Design Goals

- **Leaf pure-math crate**: depends only on workspace `glam` (with `serde`) and `serde` (plus `serde_json` in dev-dependencies). Keeping `aether-ik` free of `aether-core`, `wgpu`, `mlua`, and `parry3d` prevents dependency cycles (so `aether-core`, `aether-player`, and `aether-studio` can all depend on `aether-ik`) and keeps compile/test times under a few seconds.
- **Coordinate convention**: Right-handed **Y-up**, **+Z forward** (matching Aether's `animation.rs` and `smart_anim.rs`). All solvers accept custom local bone axes (`aim_axis_local`, `up_axis_local`, `hinge_axis_local`) and work identically on Mixamo, UE Mannequin, glTF, and custom rigs.
- **glTF-safe topology**: `IkSkeleton::new` computes a parent-before-child topological evaluation order (`topo_order`) with iterative 3-color cycle detection, handling glTF skins where parent joints appear at higher array indices than their children.
- **Deterministic & finite**: Fixed-seed `SplitMix64` PRNG (`DeterministicRng`) for saccades; no wall clock, no network, no GPU; strict `NaN`/`Inf` rejection and finite sanitization on all math primitives.

---

## Canonical Execution Order: IK Before Jiggle

```mermaid
flowchart LR
    A["1. AnimGraphEval\n(clips, blend spaces, state machine, layers)"]
    B["2a. IkFoot\n(raycasts, foot lock, pelvis drop, leg IK, ankle slope)"]
    C["2b. IkTwoBone\n(arms / hands / weapon grip)"]
    D["2c. IkChains\n(spines, tails: FABRIK / CCD)"]
    E["2d. IkLookAt\n(spine -> chest -> neck -> head -> eyes)"]
    F["3. SecondaryMotionJiggle\n(JiggleSim: hair, ponytail, cape, tail, ears, straps)"]
    G["4. Skinning\n(world_matrices * inverse_bind -> GPU palette)"]

    A --> B --> C --> D --> E --> F --> G
```

### Why IK Must Execute Strictly Before Jiggle

Adopted from Unreal Engine's AnimGraph post-process pipeline, Unity Animation Rigging + SpringBone ordering, and Decima/Frostbite character pipelines:

1. **Parent-pose accuracy for attached secondary chains**: Look-At turns the head and Foot IK drops the pelvis on stairs and slopes. Hair cards, ponytails, earrings, capes, belts, and skirts attached to the head or pelvis must simulate around the **post-IK** world transforms so they sway naturally in response to head turns and crouches.
2. **Velocity/acceleration integrity**: Spring and Verlet jiggle solvers (`aether_core::jiggle::JiggleSim`) track frame-to-frame root bone displacement (`prev_anim`) to inject inertial lag and detect teleports (`teleport_distance`). Running IK *after* jiggle would overwrite or teleport jiggle roots, injecting huge spurious impulses or causing oscillation/divergence.
3. **Internal IK stage ordering**:
   - **Foot IK first** because pelvis vertical offset shifts the entire upper body.
   - **Two-Bone arms/hands second** so hand world targets (weapons, ledges, walls) solve from the post-pelvis shoulder position.
   - **Chains third** (spines, tails, tentacles).
   - **Look-At / Aim fourth** so gaze distribution solves against the final torso and head world transform.

`AnimIkJigglePipeline::tick` enforces this ordering structurally, and `validate_stage_order` rejects any custom schedule that runs `SecondaryMotionJiggle` before an IK stage with `AE-IKL-0012`.

---

## AAA Practices Adopted

### 1. Two-Bone Analytic IK (`two_bone.rs`)
- **Delta-from-current-pose formulation** (Unreal Control Rig `IKTwoBone`, `ozz-animation::IKTwoBoneJob`): avoids hardcoded bone rest axes (such as `-Y`) by swinging `u0 = (mid - root)` onto the Law-of-Cosines target `u1`, aligning the bend plane to `bend_normal = dir x pole_dir` (guaranteed unit-length at every bend angle, including 90°), and rotating the lower bone from its carried direction onto `v1`.
- **C1-continuous Soft-IK** (Maya Soft-IK / Frostbite): above `soft_ik_ratio * max_reach` (e.g. `0.97`), target distance follows the exponential asymptote `d = d_soft + span * (1 - exp(-(d_raw - d_soft) / span))` (`C0` and `C1` continuous at `d_soft`), eliminating the knee/elbow full-extension snap singularity.
- **Translation-based stretch limits**: when `max_stretch_ratio > 1.0`, stretch scales child local translations along `(root..mid]` and `(mid..tip]` rather than applying non-uniform scale (preventing shear artifacts on child joints).
- **Twist handling & twist-bone redistribution**: explicit pole roll `twist_rad` rotates the bend plane around `root -> target`; `TwistBoneBinding` uses exact swing-twist decomposition (`swing_twist_decomposition`) to transfer a configurable fraction (typically `0.5`) of wrist or upper-arm roll onto helper twist joints (`ForearmTwist`, `UpperArmTwist`) while counter-rotating the tip so the hand's world orientation remains exact.

### 2. FABRIK & CCD Multi-Bone Chains (`chain.rs`, `constraints.rs`)
- **Gimbal-free quaternion constraints**: `JointConstraint::{Hinge, Cone, EllipticalCone}` operate purely via quaternion swing-twist decomposition relative to each joint's rest rotation—no Euler gimbal lock.
- **Constrained FABRIK** (Aristidou & Lasenby 2011, 2016): backward passes pull joint positions rapidly toward the target in position space; forward passes reconstruct exact constrained local rotations (`JointConstraint::clamp`) and update joint positions via exact FK so **bone lengths are preserved to floating-point precision** and **limits are strictly respected** on every iteration. Best-so-far tracking guarantees monotonic behavior against unreachable constraint walls.
- **Damped CCD** (Wang & Chen 1991; Unreal `AnimNode_CCDIK`): tip-to-root sweep with per-iteration angular cap (`ccd_max_step_rad`) and per-bone mobility gradient (`mobility`) to prevent unnatural tip scrunching.
- **Collinear pullback singularity breaking**: straight chains asked to reach an interior point on their own axis receive a deterministic orthogonal nudge aligned with `pole_hint` or the chain's hinge plane so neither FABRIK nor CCD stalls.
- **Hybrid FABRIK+CCD**: fast FABRIK warm-start followed by constrained CCD polish when tight constraints require rotational refinement.

### 3. Multi-Bone Look-At / Aim (`look_at.rs`)
- **Two-pass kinematic allocation + decoupled springs (eliminating hierarchical overshoot)**:
  - *Pass A* evaluates proportional angular shares across `Spine -> Chest -> Neck -> Head` on a scratch pose with rest-space yaw/pitch clamping so that whenever a proximal bone (e.g. Spine at `10°`) hits its biomechanical limit, the remaining angular deficit **automatically cascades** proportionally to distal bones (Chest, Neck, Head).
  - *Pass B* advances each bone's analytical critically damped exponential-map rotational spring (`QuatSpring`) toward its steady-state Pass-A target delta using per-bone `half_life_s` (e.g. Spine `0.18s`, Chest `0.14s`, Neck `0.09s`, Head `0.06s`). Decoupling Pass A from Pass B guarantees **monotonic, zero-overshoot convergence** even when heavy spine bones lag behind a snappy head.
  - *Pass C* solves sibling eye bones independently from each eyeball origin against the live post-head pose (**Vestibulo-Ocular Reflex / VOR** + near-target binocular vergence), allowing eyes (`half_life_s = 0.015s`) to lock on rapidly and counter-rotate smoothly in the socket as the head arrives.
- **Roll-free spherical projection**: desired aim directions are projected into each bone's orthonormal `(aim, up, right)` basis to compute roll-free `q_yaw * q_pitch` deltas with asymmetric `max_pitch_up_rad` / `max_pitch_down_rad`.
- **Optional deterministic saccades** (`SaccadeConfig`): binocular-coupled ballistic eye jumps + subtle micro-tremor driven by a fixed-seed `SplitMix64` PRNG (`DeterministicRng`) and fast critically damped springs (`~12ms` half-life).

### 4. Terrain Foot IK (`foot_ik.rs`)
- **Abstract `GroundRaycaster` trait**: decouples Foot IK from physics/terrain storage. Ships analytical `FlatGround`, `SlopedGround`, `StepGround`, `StaircaseGround`, and `ClosureRaycaster` for physics adapters and deterministic tests.
- **Optional 3-ray footprint probing** (`multi_ray_probe`): casts ankle, toe, and heel rays to avoid floating or clipping on stair lips and sharp step risers.
- **Pelvis vertical solve with cliff-edge guard**: drops (or slightly raises) pelvis toward the lowest grounded foot's terrain delta, clamped to `[-max_pelvis_drop_m, max_pelvis_raise_m]`, ignoring drops deeper than `max_valid_drop_m` so standing near a ledge never collapses the character.
- **Foot locking & stride safety**: supports both authored animation plant curves (`FootInput::plant_curve`) and height+velocity heuristics with lock/unlock hysteresis. Pinned feet stay locked in world XZ (eliminating foot slide) until liftoff OR until `max_stride_reach_ratio` / `max_stride_horizontal_m` triggers automatic overstretch release with bounded horizontal catch-up speed.
- **Slope orientation alignment**: rotates the ankle using the shortest arc from `Vec3::Y` to the slope-clamped surface normal (preserving yaw), smoothed with `QuatSpring` and faded smoothly to zero as the foot lifts into swing phase (`slope_fade_height_m`).

---

## Engine Integration Guide

### Adapting `aether-core` Types (`Skeleton`, `JointPose`, `AnimGraphRuntime`, `JiggleSim`)

Because `aether-ik` is a leaf crate, engine crates wire into it through thin, allocation-free adapters:

```rust
use aether_ik::{
    export_world_bones, read_aos_pose, write_aos_pose, write_driven_world_rotations_to_pose,
    AnimGraphPoseSource, AnimIkJigglePipeline, ClosureRaycaster, GroundHit, GroundRay,
    IkPass, IkPassTargets, IkSkeleton, JiggleEnv, Pose, SecondaryMotionStage,
    SkeletonBuilder, Transform, WorldBone,
};
use glam::{Quat, Vec3};

// 1. Build IkSkeleton once from aether_core::animation::Skeleton:
// let mut b = SkeletonBuilder::new();
// for j in &core_skeleton.joints {
//     b.add_joint(j.name.clone(), j.parent, Transform::from_trs(
//         j.rest_translation, j.rest_rotation, j.rest_scale,
//     ));
// }
// let ik_skeleton = b.build()?;

// 2. Wrap AnimGraphRuntime (or wp/anim AnimGraphInstance via SoaPoseView) as AnimGraphPoseSource:
// impl AnimGraphPoseSource for CoreAnimGraphAdapter<'_> {
//     fn evaluate_pose(&mut self, _skeleton: &IkSkeleton, dt: f32, out_pose: &mut Pose) {
//         let joint_poses = self.runtime.step_pose(&self.sampled_clip, self.transition_s, dt);
//         read_aos_pose(&joint_poses, out_pose, |jp| {
//             Transform::from_trs(jp.translation, jp.rotation, jp.scale)
//         });
//     }
// }

// 3. Wrap aether_core::smart_anim::AnimWorldQuery (or ParryPhysicsWorld) via ClosureRaycaster:
// let raycaster = ClosureRaycaster(|ray: GroundRay| {
//     let min_y = ray.origin.y - ray.max_distance;
//     world_query.probe_ground([ray.origin.x, ray.origin.z], ray.origin.y, min_y).map(|s| GroundHit {
//         point: Vec3::new(ray.origin.x, s.y, ray.origin.z),
//         normal: s.normal,
//         distance: (ray.origin.y - s.y).max(0.0),
//         surface_tag: 0,
//     })
// });

// 4. Wrap aether_core::jiggle::JiggleSim as SecondaryMotionStage (runs strictly AFTER IK):
// impl SecondaryMotionStage for CoreJiggleAdapter<'_> {
//     fn step_secondary_motion(
//         &mut self,
//         skeleton: &IkSkeleton,
//         post_ik_world: &[WorldBone],
//         root_transform: Transform,
//         dt: f32,
//         env: JiggleEnv,
//         pose: &mut Pose,
//     ) {
//         self.jiggle_bones.clear();
//         self.jiggle_bones.extend(post_ik_world.iter().map(|b| aether_core::jiggle::BoneWorld {
//             translation: b.translation,
//             rotation: b.rotation,
//         }));
//         let step = aether_core::jiggle::JiggleStep {
//             animated: &self.jiggle_bones,
//             dt,
//             character_velocity: env.character_velocity,
//             viewer_distance: env.viewer_distance,
//         };
//         self.sim.step(&step);
//         // Write only jiggle-driven local rotations back onto `pose` (IK limbs stay intact).
//         self.sim.copy_world_rotations(&self.jiggle_bones, &mut self.world_rots);
//         write_driven_world_rotations_to_pose(
//             skeleton,
//             post_ik_world,
//             &self.driven_mask,
//             &self.world_rots,
//             root_transform.rotation,
//             pose,
//         );
//     }
// }
```

### Weighted IK Blending On/Off

`IkPass` provides both immediate and critically damped master IK blending:

- `ik_pass.snap_master_weight(0.0)` — immediate off; `IkPass::evaluate` short-circuits and leaves `pose` bit-for-bit identical to the animation graph output.
- `ik_pass.set_master_blend_half_life(0.08)` followed by `ik_pass.set_enabled(true / false)` — smoothly fades all IK solvers in or out with zero single-frame pop.
- Individual entries (`TwoBonePassEntry`, `ChainPassEntry`, `LookAtPassEntry`, `FootInput`) also carry independent `weight` and `enabled` controls.

---

## Diagnostic Codes (`AE-IKL-*`)

All validation and runtime errors use structured `IkError` records with unique prefix `AE-IKL-NNNN` (ready to mirror into `crates/aether-diag` when desired):

| Code | Constant | Meaning |
|---|---|---|
| `AE-IKL-0001` | `SKELETON_CYCLE` | Skeleton contains a parent cycle or self-parenting joint. |
| `AE-IKL-0002` | `JOINT_OUT_OF_RANGE` | Joint or parent index exceeds skeleton length. |
| `AE-IKL-0003` | `POSE_LENGTH_MISMATCH` | `Pose::len()` does not match `IkSkeleton::len()`. |
| `AE-IKL-0004` | `CHAIN_TOO_SHORT` | Chain has fewer than 2 joints. |
| `AE-IKL-0005` | `CHAIN_INVALID_TOPOLOGY` | Duplicate joints or broken ancestor-descendant linkage in chain/limb. |
| `AE-IKL-0006` | `DEGENERATE_BONE_LENGTH` | Two-bone limb segment has near-zero length (`<= 1e-5`). |
| `AE-IKL-0007` | `NON_FINITE_INPUT` | `NaN` or `Inf` encountered in transform, target, weight, or `dt`. |
| `AE-IKL-0008` | `INVALID_CONSTRAINT` | Invalid hinge, cone, elliptical-cone, or angle bounds (`min > max`, zero axis, etc.). |
| `AE-IKL-0009` | `INVALID_CONFIG` | Invalid solver parameter (`soft_ik_ratio`, `max_stretch_ratio`, negative half-life/tolerance). |
| `AE-IKL-0010` | `INVALID_LOOK_AT_RIG` | Look-at config has no bones or collinear `aim_axis_local` and `up_axis_local`. |
| `AE-IKL-0011` | `INVALID_FOOT_RIG` | Foot IK config has no legs or invalid ankle/foot/pole dimensions. |
| `AE-IKL-0012` | `PIPELINE_ORDER_VIOLATION` | Stage schedule places `SecondaryMotionJiggle` before an IK stage. |

---

## Verification Commands

```powershell
cargo fmt --check -p aether-ik
cargo test -p aether-ik
cargo clippy -p aether-ik --all-targets -- -D warnings
```

---

## Known Gaps & Limits

1. **Full-Body Simultaneous Multi-Effector IK (FBIK)**: `aether-ik` solves pelvis drop + independent analytic limbs + multi-bone chains + look-at sequentially in canonical order rather than solving a coupled full-body damped-least-squares Jacobian or XPBD whole-body rig. For climbing/grappling with simultaneous hand+foot+spine coupling across arbitrary constraints, an iterative FBIK outer loop can be layered over `IkPass`.
2. **Async/Batched Physics Raycasts**: `GroundRaycaster::raycast_ground` is synchronous per probe. Engines with multi-threaded crowd ray-query batching (e.g. Decima-style deferred physics traces) should feed pre-batched hit caches through a custom `GroundRaycaster` implementation.
3. **Foot Toe-Roll Articulation**: Foot IK aligns the ankle joint to the terrain slope normal and optionally probes toe/heel heights (`multi_ray_probe`), but does not yet run a separate toe-hinge heel-peel sub-solver on `FootLimbConfig::toe`.
4. **No Direct `aether-core` Dependency**: Adapters are provided as trait/slice bridges (`SoaPoseView`, `read_aos_pose`, `WorldBone`, `AnimGraphPoseSource`, `SecondaryMotionStage`) rather than compiling `aether-core` inside `aether-ik`. Wiring `aether-core` / `aether-player` to call `aether-ik` is left as a clean follow-up once `wp/anim` and `wp/jiggle` land.
