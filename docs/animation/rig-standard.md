# Humanoid Skeleton Standard, Retargeting & Rig Validation (`crates/aether-rig`)

`crates/aether-rig` establishes Aether's canonical humanoid skeleton standard, multi-DCC automatic bone mapper, T-pose/A-pose detection and normalization, rotation-based animation retargeting engine, portable JSON rig-profile format (`aether.rig.profile.v1`), and `aether-diag`-backed skeleton validator (`AE-RIG-0001`..`AE-RIG-0020`).

---

## Architecture & Design Goals

- **Lean leaf crate**: Depends only on workspace `aether-diag`, `glam` (with `serde`), `serde`, and `serde_json`. Zero dependency on `aether-core`, `wgpu`, `mlua`, or `parry3d`, avoiding circular dependencies so `aether-core`, `aether-assetkit`, `aether-validate`, `aether-player`, and `aether-studio` can all consume `aether-rig`.
- **Canonical retargeting space**: Right-handed, **`+Y` up**, **`+Z` forward**, **`+X` anatomical left**, in **metres**.
- **Exact cross-convention math**: `AxisConvention` constructs an orthogonal `3×3` basis matrix $B$ mapping any source coordinate frame (glTF/Mixamo/VRM RH Y-up +Z, Maya/VRM 0.x RH Y-up -Z, Blender RH Z-up -Y, Unity LH Y-up +Z, Unreal LH Z-up +Y / +X, or `Custom`) into canonical space. Conjugating any rotation matrix $R$ by $B$ ($R_{\text{canon}} = B R B^T$) is an exact $SO(3)$ group homomorphism even across handedness reflections ($\det(B) = \pm 1$).
- **glTF-safe & validator-safe topology**: `RigSkeleton` precomputes a parent-before-child topological evaluation order (`topo_order`) for skins whose parents appear after their children, and never panics on parent cycles or out-of-range parent indices so broken imported rigs can be inspected and diagnosed cleanly.
- **Deterministic & pure CPU**: Uses `BTreeMap`/`BTreeSet` ordering everywhere; no wall clock, no RNG, no network, no GPU.

```mermaid
flowchart LR
    S["Source Rig + Clip\n(Mixamo / UE5 / Unity / Rigify / VRM / HIK / Obfuscated)"]
    M["1. Auto-Mapper\n(aliases + hierarchy + proportions)"]
    V["2. Validator\n(AE-RIG-0001..0020 + JSON report)"]
    N["3. Pose Normalizer\n(T-pose / A-pose reference pose)"]
    R["4. HumanoidRetargeter\n(canonical delta + leg/hips scaling + chain overrides + twist)"]
    O["Target Clip (ClipSink)\n+ FootLockTrack (aether-ik)\n+ ScalarCurves"]

    S --> M --> V
    M --> N --> R --> O
```

---

## 1. Canonical Humanoid Bone Standard (`aether_rig::humanoid`)

Aether defines **65 canonical humanoid bones** (`HumanoidBone`), aligning with **VRM 1.0 (`VRMC_vrm-1.0`)**, **Unity Humanoid/Mecanim**, **Godot 4 `SkeletonProfileHumanoid`**, **Unreal Engine 5 Mannequin (Manny/Quinn)**, and **Mixamo 52/65-bone** conventions:

### Required Core Bones (15)

| Chain | Required Bones |
|---|---|
| Pelvis | `hips` |
| Torso / Head | `spine`, `head` |
| Left Arm | `left_upper_arm`, `left_lower_arm`, `left_hand` |
| Right Arm | `right_upper_arm`, `right_lower_arm`, `right_hand` |
| Left Leg | `left_upper_leg`, `left_lower_leg`, `left_foot` |
| Right Leg | `right_upper_leg`, `right_lower_leg`, `right_foot` |

### Optional Bones (50)

| Group | Optional Bones |
|---|---|
| Root | `root` |
| Spine / Neck | `chest`, `upper_chest`, `neck`, `upper_neck` |
| Clavicles | `left_shoulder`, `right_shoulder` |
| Feet | `left_toes`, `right_toes` |
| Face | `jaw`, `left_eye`, `right_eye` |
| Limb Twist / Roll (8) | `left_upper_arm_twist`, `left_lower_arm_twist`, `right_upper_arm_twist`, `right_lower_arm_twist`, `left_upper_leg_twist`, `left_lower_leg_twist`, `right_upper_leg_twist`, `right_lower_leg_twist` |
| Hand Fingers (30) | `{left,right}_{thumb,index,middle,ring,little}_{proximal,intermediate,distal}` |

### Ancestor-Descendant Hierarchy Rule

Following VRM 1.0, Unity Humanoid, and Unreal Engine 5 IK Rig practice, canonical hierarchy checks verify **strict ancestor-descendant** relationships against the nearest mapped canonical ancestor rather than requiring direct parent links. This natively accommodates:
- Unreal Engine 5's 5-bone spine (`spine_01..spine_05`, where `spine_01 -> Spine`, `spine_03 -> Chest`, `spine_05 -> UpperChest` and `spine_02`/`spine_04` remain smooth intermediate vertebrae).
- Finger metacarpal / palm bones (`index_metacarpal_l`, `palm.01.L`) sitting between `Hand` and `IndexProximal`.
- Extra twist, rig-space, or helper nodes inside a valid humanoid hierarchy.

---

## 2. Multi-DCC Alias Maps & Hybrid Auto-Mapper (`aliases`, `mapper`)

### Supported Naming Conventions (`RigSourceConvention`)

| Convention | Signature Patterns | Special Handling |
|---|---|---|
| `Canonical` | `hips`, `spine`, `left_upper_arm`, `left_lower_leg` | Direct Aether standard names |
| `Mixamo` | `mixamorig:Hips`, `LeftUpLeg`, `LeftToeBase`, `LeftHandThumb1..3` | Namespace stripping (`mixamorig:`, `mixamorig_`) |
| `UnrealMannequin` | `root`, `pelvis`, `spine_01..05`, `clavicle_l`, `ball_l`, `lowerarm_twist_01_l`, `thumb_01_l` | UE4 3-spine and UE5 5-spine mapping; skips `ik_foot_root`, `ik_hand_*`, `center_of_mass` |
| `UnityHumanoid` | `Hips`, `UpperChest`, `LeftUpperArm`, `LeftThumbProximal`, `LeftToes` | Mecanim Avatar slots |
| `BlenderRigify` | `DEF-spine`..`DEF-spine.006`, `DEF-upper_arm.L`, `DEF-upper_arm.L.001`, `DEF-f_index.01.L` | Maps `DEF-spine -> Hips`, `DEF-spine.006 -> Head`, `.001` limb segments -> twist bones; skips `MCH-*`/`ORG-*`/`CTRL-*` |
| `Vrm` | VRM 1.0 (`hips`, `leftThumbMetacarpal`) + VRM 0.x / VRoid (`J_Bip_C_Hips`, `J_Bip_L_UpperArm`) | Handles VRM 1.0's `thumbMetacarpal/Proximal/Distal` 3-bone thumb convention |
| `MayaHik` | `Reference`, `Hips`, `LeftArmRoll`, `LeftForeArmRoll`, `LeftUpLegRoll`, `LeftLegRoll` | Maps HIK roll joints to canonical twist slots |
| `AetherMetaHuman` | `Pelvis`, `Spine01..03`, `Clavicle_L`, `UpperArm_L`, `Calf_L`, `Toe_L` | Native compatibility with `aether_core::metahuman` |

### 3-Stage Hybrid Mapping Algorithm (`auto_map_humanoid`)

1. **Convention detection & alias matching**: Scores unique signatures and table hits across all 8 conventions, filters non-deforming helpers (`ik_*`, `MCH-*`, `ORG-*`, `CTRL-*`, `*_end`, `*_nub`, `*_socket`, metacarpals), resolves exact aliases first, then fuzzy side+anatomy token fallbacks.
2. **Hierarchy & proportion inference**: For any unmapped bones — including completely obfuscated skeletons (`Bone_000..Bone_055`) — locates the structural pelvis hub ($\ge 3$ subtrees at mid-height: two symmetric downward leg chains + one upward torso chain), traces the axial spine→chest→neck→head chain, extracts left/right arm chains from the shoulder branching hub, detects collinear leaf twist bones, and orders 5-finger hand subtrees from thumb (`+Z`) to little (`-Z`).
3. **Verification & calibrated confidence**: Enforces 1-to-1 bijection, checks ancestor consistency and anthropometric proportion plausibility, and emits per-bone `BoneMatchDetail` (`confidence`, `MatchSource`, `notes`) alongside `overall_confidence`, `required_coverage`, and `missing_required`.

---

## 3. T-Pose / A-Pose Detection & Normalization (`aether_rig::pose`)

`analyze_rest_pose` evaluates canonical limb vectors to classify the skeleton's rest silhouette (`TPose`, `APose`, `ArmsRaised`, `ArmsDown`, `Asymmetric`, `Unknown`) and measures exact arm depression angles, elbow/knee bend angles, leg splay, spine lean, and facing direction.

`normalize_to_pose` computes a **retarget reference pose** (`CanonicalTPose` or `CanonicalAPose { arm_down_deg }`) by aligning upper arms, forearms, thighs, and shins top-down in topological order via shortest-arc world deltas without modifying the mesh's bind pose or inverse bind matrices — adopting the same non-destructive reference-pose architecture as **Unreal Engine 5's IK Retargeter Retarget Pose** and **Godot 4's Silhouette Fixer**.

---

## 4. Animation Retargeting Engine (`aether_rig::retarget`, `aether_rig::clip`)

### Canonical World-Delta Rotation Transfer

For each mapped bone pair $(s, t)$ with canonical world rotations $W_{\text{ref},S}[s]$ and $W_{\text{ref},T}[t]$ in their shared normalized retarget reference poses (default: `CanonicalTPose`):

$$\Delta W_S[s] = W_{\text{anim},S}[s] \cdot \left(W_{\text{ref},S}[s]\right)^{-1}$$

$$W_{\text{target},T}[t] = Q_{\text{offset}} \cdot \text{slerp}(I, \Delta W_S[s], w_{\text{chain}}) \cdot W_{\text{ref},T}[t]$$

Walking target joints in topological order computes each joint's native local rotation relative to its live resolved parent world rotation:

$$q_{\text{local},T}[t] = \left(W_{\text{live,native},T}[\text{parent}(t)]\right)^{-1} \cdot \text{from\_canonical}\!\left(W_{\text{target},T}[t]\right)$$

This guarantees:
- **Exact rest-pose offset compensation** between T-pose and A-pose characters.
- **Complete bone-roll and axis-convention invariance** across Mixamo, UE5, Unity, Blender Rigify, VRM, and Maya HIK.
- **Exact round-trip invertibility** ($S \to T \to S$ recovers source world orientations within $< 0.5^\circ$ and root travel within $< 2\text{ mm}$).
- **Strict target bone-length preservation** (target limbs never stretch to source proportions).

### Root Motion & Hips Scaling

- **Leg-length scaling**: Horizontal locomotion travel (`X`, `Z`) scales by $\text{dst\_leg\_length} / \text{src\_leg\_length}$ (measured from segment lengths $|\text{Thigh}| + |\text{Shin}|$, invariant to rest knee bend), with optional `scale_multiplier`, `leg_length_ratio_override`, `strip_horizontal_xz`, and `root_yaw_only`.
- **Hips-height scaling**: Vertical pelvic motion (`Y`, crouch depth, walk bob, jump arc) scales by $\text{dst\_hips\_height} / \text{src\_hips\_height}$.
- **Mixed root/rootless bridging**: Supports Rooted↔Rooted (UE5↔Rigify), Rootless↔Rootless (Mixamo↔Unity), and Rootless→Rooted (`extract_hips_xz_to_root` promotes Mixamo horizontal Hips travel onto a UE5 `root` bone while preserving vertical bob on `pelvis`).

### Per-Chain Overrides, Distributed Spine & Joint Limits

Each of the 11 `HumanoidChain`s accepts a `ChainRetargetConfig`:
- `enabled`: freeze chain at target rest pose.
- `rotation_weight`: `[0, 1]` blend toward retargeted motion.
- `rotation_mode`: `WorldDelta` (exact) or `DistributedIntermediate` (smoothly shares angular delta across unmapped intermediate spine bones such as UE5 `spine_02` and `spine_04` while still hitting the exact distal `UpperChest` orientation).
- `rotation_offset_deg`: additive canonical Euler adjustment (e.g., widening arms for bulky armor clearance, matching UE5 IK Retargeter's FK chain offsets).
- `enforce_joint_limits`: clamps retargeted local delta rotations via quaternion swing-twist bounds against target `JointLimit`s.

### Twist Bone Handling

Adopting UE5 / Frostbite / Maya HIK twist-bone kinematics, `infer_twist_rules` and `TwistBoneConfig` support two swing-twist modes around each limb's longitudinal axis:
- `DistalFollow` (`lowerarm_twist`, `calf_twist`): extracts distal child (`hand` / `foot`) axial twist relative to its rest pose in parent frame and drives the twist bone by `+weight * theta` (default `+0.5`).
- `ProximalCounter` (`upperarm_twist`, `thigh_twist`): extracts proximal joint axial twist in its own rest frame and counter-rotates the child twist bone by `-weight * theta` (default `-0.5`) to eliminate deltoid/hip candy-wrapper collapse.

### `aether-ik`-Compatible Foot-Lock Hints

When `FootLockConfig::enabled` is true, retargeting outputs:
- `FootLockTrack` with per-frame `FootLockHint`s for `Left` and `Right` feet:
  - `plant_weight` (`0.0..=1.0`): smooth product of sole-height and scaled horizontal-speed ramps, directly compatible with `aether_ik::FootInput::plant_curve` (lock threshold `0.85`, unlock threshold `0.45`).
  - `ik_weight`, hysteresis `locked` boolean, proportion-scaled `target_ankle_pos`, `target_ankle_rot`, `height_above_ground_m`, and `horizontal_speed_mps`.
- Optional `"foot_lock_l"` and `"foot_lock_r"` `ScalarCurve`s written directly into the retargeted clip alongside preserved source scalar curves (such as `"morph:*"`).
- `build_foot_ik_descriptor(skeleton, mapping) -> Option<FootIkRigDescriptor>` providing `pelvis_joint`, `hip/knee/ankle/toe` indices, `ankle_height_m`, `foot_length_m`, and `pole_direction_model` ready to instantiate `aether_ik::FootIkConfig`.

### Engine Clip & Skeleton Adapters

Engine clip types integrate without pulling heavy dependencies into `aether-rig` by implementing:
- `SkeletonSource` (read joint names, parent indices, rest TRS, and axis convention).
- `ClipSource` (read clip name, duration, pose sampling, optional sparse keyframe times, and scalar curves).
- `ClipSink` (receive retargeted translation/rotation/scale tracks and scalar curves).

---

## 5. JSON Rig-Profile Format (`aether.rig.profile.v1`)

`RigProfile` stores mappings and twist rules **by bone name** rather than numeric array index so profiles remain portable across glTF/FBX re-exports even when joint ordering changes.

```json
{
  "schema": "aether.rig.profile.v1",
  "name": "SK_Manny_UE5",
  "source_convention": "unreal_mannequin",
  "axis": "left_handed_z_up_pos_y",
  "mapping": {
    "root": "root",
    "hips": "pelvis",
    "spine": "spine_01",
    "chest": "spine_03",
    "upper_chest": "spine_05",
    "neck": "neck_01",
    "head": "head",
    "left_upper_arm": "upperarm_l",
    "left_lower_arm": "lowerarm_l",
    "left_lower_arm_twist": "lowerarm_twist_01_l",
    "left_hand": "hand_l"
  },
  "pose": {
    "detected_kind": "a_pose",
    "normalize_target": "canonical_t_pose",
    "joint_overrides": {}
  },
  "joint_limits": {
    "left_lower_arm": {
      "max_swing_deg": 150.0,
      "min_twist_deg": -90.0,
      "max_twist_deg": 90.0,
      "min_euler_deg": [-10.0, -90.0, -150.0],
      "max_euler_deg": [150.0, 90.0, 150.0]
    }
  },
  "twist_bones": [
    {
      "twist_bone": "lowerarm_twist_01_l",
      "driver_bone": "hand_l",
      "local_twist_axis": [1.0, 0.0, 0.0],
      "weight": 0.5,
      "mode": "distal_follow"
    }
  ],
  "chain_overrides": {},
  "root_motion": {
    "enabled": true,
    "scale_multiplier": 1.0,
    "leg_length_ratio_override": null,
    "hips_height_ratio_override": null,
    "hips_translation_mode": "scaled_leg_and_hips",
    "strip_horizontal_xz": false,
    "extract_hips_xz_to_root": false,
    "root_yaw_only": false
  },
  "foot_lock": {
    "enabled": true,
    "lock_height_m": 0.045,
    "unlock_height_m": 0.12,
    "lock_speed_mps": 0.45,
    "unlock_speed_mps": 1.25,
    "lock_curve_threshold": 0.85,
    "unlock_curve_threshold": 0.45,
    "emit_scalar_curves": true
  }
}
```

Unsupported or malformed schemas fail cleanly with `AE-RIG-0019` (`Severity::Error`).

---

## 6. Skeleton Validator & `aether-diag` Codes (`aether_rig::validate`)

`validate_skeleton` returns a serializable `RigValidationReport` containing a standard `aether.diag.v1` `Report` plus quantitative `RigValidationMetrics` (bone counts, mapped counts, height, hips height, L/R leg & arm lengths, and `RestPoseAnalysis`).

| Code | Severity | Fix Hint | Condition |
|---|---|---|---|
| `AE-RIG-0001` | Error | `inspect_rig` | Skeleton has zero joints |
| `AE-RIG-0002` | Warning | `rename_bone` | Duplicate bone name |
| `AE-RIG-0003` | Error | `repair_hierarchy` | Out-of-range or self-parent index |
| `AE-RIG-0004` | Error | `repair_hierarchy` | Parent chain contains a cycle |
| `AE-RIG-0005` | Error | `map_humanoid_bone` | Missing required canonical humanoid bone |
| `AE-RIG-0006` | Error | `repair_hierarchy` | Mapped bone violates canonical ancestor-descendant hierarchy |
| `AE-RIG-0007` | Error | `map_humanoid_bone` | Two canonical bones map to the same joint index |
| `AE-RIG-0008` | Error | `sanitize_rest_pose` (auto) | Non-finite (`NaN`/`Inf`) rest transform |
| `AE-RIG-0009` | Error | `normalize_bone_scale` (auto) | Near-zero scale axis component (`< 1e-4`) |
| `AE-RIG-0010` | Error | `freeze_bone_scale` | Negative / mirrored scale |
| `AE-RIG-0011` | Warning | `normalize_bone_scale` (auto) | Non-uniform rest scale exceeding tolerance (`1%`) |
| `AE-RIG-0012` | Warning | `sanitize_rest_pose` (auto) | Unnormalized rest rotation quaternion |
| `AE-RIG-0013` | Warning | `normalize_rest_pose` | Rest-pose anatomical sanity failure (inverted vertical order, side swap, extreme arm asymmetry, excessive rest bend, or spine lean) |
| `AE-RIG-0014` | Warning | `review_proportions` | Bone length or limb proportion ratio out of humanoid bounds (degenerate segment, height range, upper/lower ratio, L/R asymmetry, leg-to-height ratio) |
| `AE-RIG-0015` | Error | `fix_joint_limits` | Invalid joint limit bounds (`min > max`, non-finite, or outside `±180°`) |
| `AE-RIG-0016` | Warning | `fix_joint_limits` | Joint rest pose already lies outside configured joint limits |
| `AE-RIG-0017` | Warning | `prune_rig_bones` | Joint count exceeds character bone budget (default `256`, matching `docs/studio/budgets.json`) |
| `AE-RIG-0018` | Warning | `review_bone_map` | Automatic mapping confidence below recommended threshold (`0.75`) |
| `AE-RIG-0019` | Error | `migrate_rig_profile` | Unsupported or invalid `aether.rig.profile.v1` JSON schema |
| `AE-RIG-0020` | Error | `fix_twist_config` | Twist bone config has unknown/self joint reference, zero axis, or out-of-range weight |

---

## 7. AAA Industry Practices Adopted & References

1. **Unreal Engine 5 IK Rig & IK Retargeter** — Non-destructive Retarget Pose editing (normalizing A-pose vs T-pose without altering mesh bind poses), chain-based mapping with per-chain additive rotation offsets, pelvis/root translation scaling, and separate handling of limb twist bones (`upperarm_twist_01_l`, `lowerarm_twist_01_l`).
2. **Unity Humanoid / Mecanim Avatar** — 15-bone required humanoid contract with optional chest/shoulders/toes/fingers, T-pose normalization, and biomechanical joint-limit safety bounds.
3. **Godot 4 `SkeletonProfileHumanoid` & Rest Fixer** — Standardized profile + `BoneMap` abstraction decoupling animation clips from raw rig names, plus rest-pose silhouette fixing and local bone-roll compensation.
4. **VRM 1.0 (`VRMC_vrm-1.0`)** — Ancestor-descendant humanoid hierarchy contract, positive-scale enforcement, canonical `+Z`-forward T-pose convention, and 3-bone thumb (`metacarpal/proximal/distal`) mapping.
5. **Blender Rigify & Maya HumanIK (HIK)** — Explicit `DEF-*` deformation bone filtering (ignoring `MCH-*`/`ORG-*`/`CTRL-*` rig controls), multi-segment Rigify spine mapping (`DEF-spine`..`DEF-spine.006`), and HIK roll-bone mapping (`LeftForeArmRoll`, `LeftUpLegRoll`).
6. **Frostbite / Decima Locomotion Grounding** — Velocity + height hysteresis foot-plant curves emitted during retargeting so downstream Foot IK (`aether-ik`) locks planted feet cleanly without foot slide.

---

## 8. Known Limits & Future Work

- **FK rotation retargeting + Foot-Lock hints (no embedded IK solve)**: `aether-rig` intentionally keeps IK solving decoupled in `aether-ik` (PR #821). For characters with extreme thigh/shin proportion ratios where feet must stay pinned to exact world-space contacts (such as crouching or hand-to-hand contact), feed `FootLockTrack` + `FootIkRigDescriptor` from `aether-rig` into `aether-ik::FootIkSolver`.
- **Quadrupeds / non-humanoids**: Scope is strictly bipedal humanoids; custom creature chain retargeting is out of scope for `aether.rig.profile.v1`.
- **Single twist bone per canonical slot in `HumanoidBone`**: Skeletons with multiple twist bones per limb segment (e.g. `lowerarm_twist_01_l` + `lowerarm_twist_02_l`) are supported via explicit `TwistBoneProfile` entries in `RigProfile::twist_bones` (with fractional weights like `0.33` / `0.67`), while `auto_map_humanoid` maps the primary `_01` twist slot automatically.
- **Engine wiring**: `aether_core::animation::{Skeleton, AnimationClip}`, `wp/anim::AuthoredClip`, `aether-assetkit` gameready, and MCP tool endpoints are not wired in this crate yet so the PR stays cleanly isolated from in-flight branches (see PR follow-ups).
