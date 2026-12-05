//! Composable IK pass and enforced `AnimGraph -> IK -> Jiggle -> Skinning` pipeline.
//!
//! # Canonical Stage Ordering
//!
//! Every frame must evaluate skeletal stages in strict order:
//! 1. **Animation Graph** (`AnimGraphEval`): base clips, blend spaces, state machines, layers.
//! 2. **IK Pass** (`IkFoot` -> `IkTwoBone` -> `IkChains` -> `IkLookAt`):
//!    - Foot IK runs first because pelvis drop shifts the entire upper body.
//!    - Two-bone limbs (hands/arms) run after pelvis offset so world hand targets align accurately.
//!    - Multi-bone chains (tails/spines) run next.
//!    - Look-at / aim runs last so head/eye orientation tracks world targets from the final torso pose.
//! 3. **Secondary Motion / Jiggle** (`SecondaryMotionJiggle`):
//!    - Hair, ponytails, capes, ears, straps, and soft tissue MUST run **after** IK so
//!      they react physically to post-IK head turns and pelvis drops rather than being
//!      teleported or overwritten by IK (which would inject huge artificial spring impulses).
//! 4. **Skinning** (`Skinning`): world matrices × inverse bind matrices.

use crate::adapter::{export_world_bones, WorldBone};
use crate::chain::{solve_chain_ik, ChainSolveReport, ChainTarget, IkChain};
use crate::error::{codes, IkError, IkResult};
use crate::foot_ik::{FootIkInput, FootIkReport, FootIkSolver, GroundRaycaster};
use crate::look_at::{LookAtSolveReport, LookAtSolver, LookAtTarget};
use crate::math::{sanitize_f32, ScalarSpring};
use crate::skeleton::{IkSkeleton, Pose, Transform, WorldPose};
use crate::two_bone::{solve_two_bone_ik, TwoBoneLimb, TwoBoneSolveReport, TwoBoneTarget};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Canonical animation post-processing pipeline stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PipelineStage {
    AnimGraphEval = 0,
    IkFoot = 10,
    IkTwoBone = 20,
    IkChains = 30,
    IkLookAt = 40,
    SecondaryMotionJiggle = 50,
    Skinning = 60,
}

impl PipelineStage {
    #[inline]
    pub fn is_ik(self) -> bool {
        matches!(
            self,
            Self::IkFoot | Self::IkTwoBone | Self::IkChains | Self::IkLookAt
        )
    }
}

/// Validate that a custom stage schedule obeys canonical ordering (in particular,
/// every IK stage executes strictly before [`PipelineStage::SecondaryMotionJiggle`]).
pub fn validate_stage_order(stages: &[PipelineStage]) -> IkResult<()> {
    let mut seen_jiggle = false;
    let mut prev: Option<PipelineStage> = None;
    for &stage in stages {
        if stage.is_ik() && seen_jiggle {
            return Err(IkError::error(
                codes::PIPELINE_ORDER_VIOLATION,
                format!(
                    "IK stage {stage:?} scheduled after SecondaryMotionJiggle; IK must run before jiggle"
                ),
            ));
        }
        if let Some(p) = prev {
            if stage < p {
                return Err(IkError::error(
                    codes::PIPELINE_ORDER_VIOLATION,
                    format!(
                        "pipeline stage {stage:?} scheduled out of canonical order after {p:?}"
                    ),
                ));
            }
        }
        if stage == PipelineStage::SecondaryMotionJiggle {
            seen_jiggle = true;
        }
        prev = Some(stage);
    }
    Ok(())
}

/// Extension-point trait for animation graph evaluators (`AnimGraphRuntime`, `AnimGraphInstance`,
/// `SmartAnimController`) feeding base local poses into the IK pipeline.
pub trait AnimGraphPoseSource {
    /// Evaluate the animation graph at `dt` and write the resulting local pose into `out_pose`.
    fn evaluate_pose(&mut self, skeleton: &IkSkeleton, dt: f32, out_pose: &mut Pose);

    /// Optional named curve lookup (e.g. `FootLock_L`, `FootLock_R`, `IK_Weight`).
    fn sample_curve(&self, _name: &str) -> Option<f32> {
        None
    }
}

/// Hook trait for secondary motion solvers (such as `aether_core::jiggle::JiggleSim`)
/// executed strictly **after** the IK pass.
pub trait SecondaryMotionStage {
    /// Advance secondary motion given the post-IK world-space bone poses and write driven
    /// local rotations back onto `pose`.
    fn step_secondary_motion(
        &mut self,
        skeleton: &IkSkeleton,
        post_ik_world: &[WorldBone],
        root_transform: Transform,
        dt: f32,
        env: JiggleEnv,
        pose: &mut Pose,
    );
}

/// Named two-bone limb entry inside an [`IkPass`].
#[derive(Clone, Debug)]
pub struct TwoBonePassEntry {
    pub name: String,
    pub limb: TwoBoneLimb,
    pub weight: f32,
    pub enabled: bool,
}

/// Named multi-bone chain entry inside an [`IkPass`].
#[derive(Clone, Debug)]
pub struct ChainPassEntry {
    pub name: String,
    pub chain: IkChain,
    pub weight: f32,
    pub enabled: bool,
}

/// Named look-at entry inside an [`IkPass`].
#[derive(Clone, Debug)]
pub struct LookAtPassEntry {
    pub name: String,
    pub solver: LookAtSolver,
    pub weight: f32,
    pub enabled: bool,
}

/// Per-frame runtime targets supplied to [`IkPass::evaluate`].
pub struct IkPassTargets<'a> {
    /// Character world transform (use [`Transform::IDENTITY`] when solving in model space).
    pub root_transform: Transform,
    /// Frame delta time in seconds.
    pub dt: f32,
    /// Ground raycaster used by Foot IK (required when Foot IK is active).
    pub raycaster: Option<&'a dyn GroundRaycaster>,
    /// Per-frame Foot IK input (grounded flag, weight, per-foot plant curves).
    pub foot_input: FootIkInput<'a>,
    /// Targets paired with indices into [`IkPass::two_bone_limbs`].
    pub two_bone_targets: Vec<(usize, TwoBoneTarget)>,
    /// Targets paired with indices into [`IkPass::chains`].
    pub chain_targets: Vec<(usize, ChainTarget)>,
    /// Targets paired with indices into [`IkPass::look_ats`].
    pub look_at_targets: Vec<(usize, LookAtTarget)>,
}

impl<'a> IkPassTargets<'a> {
    pub fn new(root_transform: Transform, dt: f32) -> Self {
        Self {
            root_transform,
            dt,
            raycaster: None,
            foot_input: FootIkInput::default(),
            two_bone_targets: Vec::new(),
            chain_targets: Vec::new(),
            look_at_targets: Vec::new(),
        }
    }

    pub fn with_raycaster(
        mut self,
        raycaster: &'a dyn GroundRaycaster,
        foot_input: FootIkInput<'a>,
    ) -> Self {
        self.raycaster = Some(raycaster);
        self.foot_input = foot_input;
        self
    }

    pub fn with_two_bone(mut self, entry_idx: usize, target: TwoBoneTarget) -> Self {
        self.two_bone_targets.push((entry_idx, target));
        self
    }

    pub fn with_chain(mut self, entry_idx: usize, target: ChainTarget) -> Self {
        self.chain_targets.push((entry_idx, target));
        self
    }

    pub fn with_look_at(mut self, entry_idx: usize, target: LookAtTarget) -> Self {
        self.look_at_targets.push((entry_idx, target));
        self
    }
}

/// Diagnostic summary returned from [`IkPass::evaluate`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IkPassReport {
    pub effective_master_weight: f32,
    pub stages_executed: Vec<PipelineStage>,
    pub foot_report: Option<FootIkReport>,
    pub two_bone_reports: Vec<(usize, TwoBoneSolveReport)>,
    pub chain_reports: Vec<(usize, ChainSolveReport)>,
    pub look_at_reports: Vec<(usize, LookAtSolveReport)>,
}

/// Composable, stateful IK post-process pass with smooth master on/off blending.
#[derive(Clone, Debug)]
pub struct IkPass {
    master_weight_target: f32,
    master_weight_spring: ScalarSpring,
    master_blend_half_life_s: f32,
    pub foot_ik: Option<FootIkSolver>,
    pub two_bone_limbs: Vec<TwoBonePassEntry>,
    pub chains: Vec<ChainPassEntry>,
    pub look_ats: Vec<LookAtPassEntry>,
    pre_ik_scratch: Pose,
    world_scratch: WorldPose,
}

impl Default for IkPass {
    fn default() -> Self {
        Self::new()
    }
}

impl IkPass {
    /// Create an enabled IK pass (`master_weight = 1.0`, immediate blend by default).
    pub fn new() -> Self {
        Self {
            master_weight_target: 1.0,
            master_weight_spring: ScalarSpring::new(1.0),
            master_blend_half_life_s: 0.0,
            foot_ik: None,
            two_bone_limbs: Vec::new(),
            chains: Vec::new(),
            look_ats: Vec::new(),
            pre_ik_scratch: Pose::default(),
            world_scratch: WorldPose::default(),
        }
    }

    /// Configure smooth critically damped fade half-life when toggling master IK on/off.
    /// Set to `0.0` for immediate master weight changes.
    pub fn set_master_blend_half_life(&mut self, half_life_s: f32) {
        self.master_blend_half_life_s = sanitize_f32(half_life_s, 0.0).max(0.0);
    }

    /// Set desired master IK weight in `[0.0, 1.0]`.
    pub fn set_master_weight(&mut self, weight: f32) {
        self.master_weight_target = sanitize_f32(weight, 1.0).clamp(0.0, 1.0);
        if self.master_blend_half_life_s <= 1.0e-5 {
            self.master_weight_spring.reset(self.master_weight_target);
        }
    }

    /// Immediately snap master IK weight without spring lag.
    pub fn snap_master_weight(&mut self, weight: f32) {
        let w = sanitize_f32(weight, 1.0).clamp(0.0, 1.0);
        self.master_weight_target = w;
        self.master_weight_spring.reset(w);
    }

    /// Convenience toggle (`true` -> target weight `1.0`, `false` -> `0.0`).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.set_master_weight(if enabled { 1.0 } else { 0.0 });
    }

    #[inline]
    pub fn current_master_weight(&self) -> f32 {
        self.master_weight_spring.value.clamp(0.0, 1.0)
    }

    pub fn set_foot_ik(&mut self, solver: FootIkSolver) {
        self.foot_ik = Some(solver);
    }

    pub fn add_two_bone_limb(
        &mut self,
        name: impl Into<String>,
        limb: TwoBoneLimb,
        weight: f32,
    ) -> usize {
        let idx = self.two_bone_limbs.len();
        self.two_bone_limbs.push(TwoBonePassEntry {
            name: name.into(),
            limb,
            weight: sanitize_f32(weight, 1.0).clamp(0.0, 1.0),
            enabled: true,
        });
        idx
    }

    pub fn add_chain(&mut self, name: impl Into<String>, chain: IkChain, weight: f32) -> usize {
        let idx = self.chains.len();
        self.chains.push(ChainPassEntry {
            name: name.into(),
            chain,
            weight: sanitize_f32(weight, 1.0).clamp(0.0, 1.0),
            enabled: true,
        });
        idx
    }

    pub fn add_look_at(
        &mut self,
        name: impl Into<String>,
        solver: LookAtSolver,
        weight: f32,
    ) -> usize {
        let idx = self.look_ats.len();
        self.look_ats.push(LookAtPassEntry {
            name: name.into(),
            solver,
            weight: sanitize_f32(weight, 1.0).clamp(0.0, 1.0),
            enabled: true,
        });
        idx
    }

    /// Access the most recently computed post-IK world pose cache.
    pub fn last_world_pose(&self) -> &WorldPose {
        &self.world_scratch
    }

    /// Evaluate the IK pass in canonical order (`Foot -> TwoBone -> Chains -> LookAt`)
    /// and blend the solved pose against the pre-IK base pose by `effective_master_weight`.
    pub fn evaluate(
        &mut self,
        skeleton: &IkSkeleton,
        pose: &mut Pose,
        targets: &IkPassTargets<'_>,
    ) -> IkResult<IkPassReport> {
        skeleton.validate_pose(pose)?;
        let safe_dt = sanitize_f32(targets.dt, 0.0).max(0.0);

        let effective_weight = if self.master_blend_half_life_s > 1.0e-5 && safe_dt > 0.0 {
            self.master_weight_spring
                .step(
                    self.master_weight_target,
                    safe_dt,
                    self.master_blend_half_life_s,
                )
                .clamp(0.0, 1.0)
        } else {
            self.master_weight_spring.reset(self.master_weight_target);
            self.master_weight_target
        };

        // When IK is completely blended off, leave `pose` bit-exact untouched while updating FK cache.
        if effective_weight <= 1.0e-6 {
            self.world_scratch
                .compute_from_pose_with_root(skeleton, pose, targets.root_transform);
            return Ok(IkPassReport {
                effective_master_weight: 0.0,
                ..IkPassReport::default()
            });
        }

        // Snapshot pre-IK pose into reusable scratch buffer for master weight blending.
        self.pre_ik_scratch.copy_from(pose);

        let mut report = IkPassReport {
            effective_master_weight: effective_weight,
            ..IkPassReport::default()
        };

        // Stage 1: Foot IK (pelvis drop + legs + slope alignment)
        if let (Some(foot_solver), Some(raycaster)) = (self.foot_ik.as_mut(), targets.raycaster) {
            if targets.foot_input.weight > 1.0e-6 {
                let foot_rep = foot_solver.solve(
                    skeleton,
                    pose,
                    &mut self.world_scratch,
                    raycaster,
                    targets.root_transform,
                    &targets.foot_input,
                    safe_dt,
                )?;
                report.stages_executed.push(PipelineStage::IkFoot);
                report.foot_report = Some(foot_rep);
            }
        }

        // Stage 2: Analytic Two-Bone Limbs (hands / arms / secondary limbs)
        let mut ran_two_bone = false;
        for &(entry_idx, mut tb_target) in &targets.two_bone_targets {
            if let Some(entry) = self.two_bone_limbs.get(entry_idx) {
                if !entry.enabled || entry.weight <= 1.0e-6 {
                    continue;
                }
                tb_target.weight = (tb_target.weight * entry.weight).clamp(0.0, 1.0);
                let tb_rep = solve_two_bone_ik(
                    skeleton,
                    pose,
                    &mut self.world_scratch,
                    &entry.limb,
                    &tb_target,
                    targets.root_transform,
                )?;
                ran_two_bone = true;
                report.two_bone_reports.push((entry_idx, tb_rep));
            }
        }
        if ran_two_bone {
            report.stages_executed.push(PipelineStage::IkTwoBone);
        }

        // Stage 3: Multi-bone FABRIK / CCD Chains (spines, tails, tentacles)
        let mut ran_chains = false;
        for &(entry_idx, mut ch_target) in &targets.chain_targets {
            if let Some(entry) = self.chains.get(entry_idx) {
                if !entry.enabled || entry.weight <= 1.0e-6 {
                    continue;
                }
                ch_target.weight = (ch_target.weight * entry.weight).clamp(0.0, 1.0);
                let ch_rep = solve_chain_ik(
                    skeleton,
                    pose,
                    &mut self.world_scratch,
                    &entry.chain,
                    &ch_target,
                    targets.root_transform,
                )?;
                ran_chains = true;
                report.chain_reports.push((entry_idx, ch_rep));
            }
        }
        if ran_chains {
            report.stages_executed.push(PipelineStage::IkChains);
        }

        // Stage 4: Multi-bone Look-At / Aim (spine -> neck -> head -> eyes)
        let mut ran_look_at = false;
        for &(entry_idx, mut la_target) in &targets.look_at_targets {
            if let Some(entry) = self.look_ats.get_mut(entry_idx) {
                if !entry.enabled || entry.weight <= 1.0e-6 {
                    continue;
                }
                la_target.weight = (la_target.weight * entry.weight).clamp(0.0, 1.0);
                let la_rep = entry.solver.solve(
                    skeleton,
                    pose,
                    &mut self.world_scratch,
                    la_target,
                    targets.root_transform,
                    safe_dt,
                )?;
                ran_look_at = true;
                report.look_at_reports.push((entry_idx, la_rep));
            }
        }
        if ran_look_at {
            report.stages_executed.push(PipelineStage::IkLookAt);
        }

        // Master IK on/off blend against pre-IK base pose.
        if effective_weight < 1.0 - 1.0e-6 {
            let mut blended = self.pre_ik_scratch.clone();
            blended.blend_in_place(pose, effective_weight);
            pose.copy_from(&blended);
        }

        self.world_scratch
            .compute_from_pose_with_root(skeleton, pose, targets.root_transform);

        Ok(report)
    }
}

/// Environment context forwarded to the post-IK secondary-motion (jiggle) stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JiggleEnv {
    pub character_velocity: Vec3,
    pub viewer_distance: f32,
}

/// Full frame telemetry emitted by [`AnimIkJigglePipeline::tick`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PipelineTickReport {
    pub stages_executed: Vec<PipelineStage>,
    pub ik_report: IkPassReport,
    pub jiggle_ran_after_ik: bool,
}

/// End-to-end skeletal evaluation runner enforcing canonical order:
/// `AnimGraphEval -> IkPass -> SecondaryMotionJiggle -> Skinning`.
#[derive(Clone, Debug, Default)]
pub struct AnimIkJigglePipeline {
    pub ik_pass: IkPass,
    pose: Pose,
    post_ik_world_bones: Vec<WorldBone>,
    final_world: WorldPose,
}

impl AnimIkJigglePipeline {
    pub fn new(skeleton: &IkSkeleton, ik_pass: IkPass) -> Self {
        let n = skeleton.len();
        Self {
            ik_pass,
            pose: skeleton.rest_pose(),
            post_ik_world_bones: Vec::with_capacity(n),
            final_world: WorldPose::new(n),
        }
    }

    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    pub fn final_world_pose(&self) -> &WorldPose {
        &self.final_world
    }

    pub fn post_ik_world_bones(&self) -> &[WorldBone] {
        &self.post_ik_world_bones
    }

    /// Execute one animation frame:
    /// 1. Sample animation graph into `self.pose`.
    /// 2. Run `self.ik_pass` on `self.pose` and export post-IK world bones.
    /// 3. If `jiggle` is provided, run `jiggle.step_secondary_motion` strictly **after** IK.
    /// 4. Recompute final world transforms ready for GPU skinning.
    pub fn tick(
        &mut self,
        skeleton: &IkSkeleton,
        anim_source: &mut dyn AnimGraphPoseSource,
        ik_targets: &IkPassTargets<'_>,
        jiggle: Option<&mut dyn SecondaryMotionStage>,
        jiggle_env: JiggleEnv,
    ) -> IkResult<PipelineTickReport> {
        let mut stages = Vec::with_capacity(7);

        // 1. Animation Graph Evaluation
        if self.pose.len() != skeleton.len() {
            self.pose = skeleton.rest_pose();
        }
        anim_source.evaluate_pose(skeleton, ik_targets.dt, &mut self.pose);
        stages.push(PipelineStage::AnimGraphEval);

        // 2. IK Pass (Foot -> Two-Bone -> Chains -> Look-At)
        let ik_report = self
            .ik_pass
            .evaluate(skeleton, &mut self.pose, ik_targets)?;
        stages.extend_from_slice(&ik_report.stages_executed);

        // Export post-IK world transforms for secondary motion (jiggle).
        export_world_bones(
            self.ik_pass.last_world_pose(),
            &mut self.post_ik_world_bones,
        );

        // 3. Secondary Motion / Jiggle (strictly AFTER IK)
        let mut jiggle_ran_after_ik = false;
        if let Some(jiggle_stage) = jiggle {
            jiggle_stage.step_secondary_motion(
                skeleton,
                &self.post_ik_world_bones,
                ik_targets.root_transform,
                ik_targets.dt,
                jiggle_env,
                &mut self.pose,
            );
            stages.push(PipelineStage::SecondaryMotionJiggle);
            jiggle_ran_after_ik = true;
        }

        // 4. Final world transforms ready for GPU skinning.
        self.final_world.compute_from_pose_with_root(
            skeleton,
            &self.pose,
            ik_targets.root_transform,
        );
        stages.push(PipelineStage::Skinning);

        validate_stage_order(&stages)?;

        Ok(PipelineTickReport {
            stages_executed: stages,
            ik_report,
            jiggle_ran_after_ik,
        })
    }
}
