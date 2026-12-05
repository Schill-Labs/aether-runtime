//! Coded validation (`AE-VFX-*`) for [`VfxAsset`] definitions and platform budgets.

use crate::model::{
    count_draw_calls, estimate_gpu_memory_bytes, BlendMode, BoundsRule, ColorGradient,
    DeterminismMode, EmitterDef, EmitterShape, EventTrigger, FlipbookLoopMode, FloatCurve,
    InitModule, PlatformTier, RenderModule, SpawnModule, SpriteAlignment, UpdateModule, ValueRange,
    VelocityMode, VfxAsset, MAX_GPU_PARTICLES, MAX_SAFE_SPAWN_RATE, VFX_FORMAT_VERSION,
    VFX_SCHEMA_ID,
};
use aether_diag::{codes, Diagnostic, Report};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Configuration for [`validate_asset`].
#[derive(Clone, Debug)]
pub struct ValidateOptions {
    /// Asset path or identifier stamped onto emitted diagnostics.
    pub asset_label: Option<String>,
    /// Optional project asset root; when provided, missing texture/mesh paths emit `AE-VFX-0302` warnings.
    pub asset_root: Option<PathBuf>,
    /// Optional target tier override; when `None`, validates against `asset.budget_estimate.target_tier`.
    pub platform_tier: Option<PlatformTier>,
    /// Emit `AE-VFX-0303` warnings when alpha-blended large emitters lack soft particles or LOD scaling.
    pub check_overdraw_risk: bool,
}

impl Default for ValidateOptions {
    fn default() -> Self {
        Self {
            asset_label: None,
            asset_root: None,
            platform_tier: None,
            check_overdraw_risk: true,
        }
    }
}

/// Validate a [`VfxAsset`] and return a typed [`aether_diag::Report`].
pub fn validate_asset(asset: &VfxAsset, opts: &ValidateOptions) -> Report {
    let label = opts
        .asset_label
        .as_deref()
        .unwrap_or(if asset.id.is_empty() {
            "<vfx>"
        } else {
            &asset.id
        });
    let mut diags: Vec<Diagnostic> = Vec::new();

    // 1. Schema & header
    if asset.schema != VFX_SCHEMA_ID {
        push_diag(
            &mut diags,
            &codes::VFX_PARSE,
            format!("expected schema '{VFX_SCHEMA_ID}', got '{}'", asset.schema),
            label,
            "schema",
        );
    }
    if asset.version > VFX_FORMAT_VERSION {
        push_diag(
            &mut diags,
            &codes::VFX_UNSUPPORTED_VERSION,
            format!(
                "version {} is newer than supported version {VFX_FORMAT_VERSION}",
                asset.version
            ),
            label,
            "version",
        );
    } else if asset.version != VFX_FORMAT_VERSION {
        push_diag(
            &mut diags,
            &codes::VFX_PARSE,
            format!(
                "expected upgraded version {VFX_FORMAT_VERSION}, got {}",
                asset.version
            ),
            label,
            "version",
        );
    }
    if asset.id.trim().is_empty() {
        push_diag(
            &mut diags,
            &codes::VFX_EMPTY_SYSTEM,
            "VFX asset id must be non-empty",
            label,
            "id",
        );
    }

    // 2. Top-level timing, determinism, bounds
    check_finite(asset.duration_sec, label, "duration_sec", &mut diags);
    if asset.duration_sec.is_finite() && asset.duration_sec <= 0.0 {
        push_diag(
            &mut diags,
            &codes::VFX_BAD_RANGE,
            format!("duration_sec must be > 0, got {}", asset.duration_sec),
            label,
            "duration_sec",
        );
    }
    check_finite(asset.warmup_sec, label, "warmup_sec", &mut diags);
    if asset.warmup_sec.is_finite() && asset.warmup_sec < 0.0 {
        push_diag(
            &mut diags,
            &codes::VFX_BAD_RANGE,
            format!("warmup_sec must be >= 0, got {}", asset.warmup_sec),
            label,
            "warmup_sec",
        );
    }
    if let DeterminismMode::FixedTimestep { dt_sec } = asset.determinism {
        check_finite(dt_sec, label, "determinism.dt_sec", &mut diags);
        if dt_sec.is_finite() && (dt_sec <= 0.0 || dt_sec > 0.25) {
            push_diag(
                &mut diags,
                &codes::VFX_BAD_RANGE,
                format!("determinism.dt_sec must be in (0, 0.25], got {dt_sec}"),
                label,
                "determinism.dt_sec",
            );
        }
    }
    match asset.bounds {
        BoundsRule::Fixed { min, max } => {
            check_vec3_finite(min, label, "bounds.min", &mut diags);
            check_vec3_finite(max, label, "bounds.max", &mut diags);
            if min.iter().all(|v| v.is_finite())
                && max.iter().all(|v| v.is_finite())
                && (min[0] > max[0] || min[1] > max[1] || min[2] > max[2])
            {
                push_diag(
                    &mut diags,
                    &codes::VFX_BAD_RANGE,
                    "fixed bounds min must be <= max on all axes",
                    label,
                    "bounds",
                );
            }
        }
        BoundsRule::Dynamic { padding } => {
            check_finite(padding, label, "bounds.padding", &mut diags);
            if padding.is_finite() && padding < 0.0 {
                push_diag(
                    &mut diags,
                    &codes::VFX_BAD_RANGE,
                    format!("dynamic bounds padding must be >= 0, got {padding}"),
                    label,
                    "bounds.padding",
                );
            }
        }
    }

    // 3. Gore content toggle discipline
    if asset.content_flags.gore && !asset.content_flags.toggleable {
        push_diag(
            &mut diags,
            &codes::VFX_BAD_RANGE,
            "gore VFX presets must set content_flags.toggleable = true",
            label,
            "content_flags",
        );
    }

    // 4. LOD & culling rules
    validate_lod(asset, label, &mut diags);

    // 5. Emitters & sub-emitter event graph
    if asset.emitters.is_empty() {
        push_diag(
            &mut diags,
            &codes::VFX_EMPTY_SYSTEM,
            "VFX system must contain at least one emitter",
            label,
            "emitters",
        );
    }

    let mut seen_ids = BTreeSet::new();
    let mut emitted_events: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut consumed_events: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    for (idx, em) in asset.emitters.iter().enumerate() {
        let span = format!("emitters[{idx}]");
        if em.id.trim().is_empty() {
            push_diag(
                &mut diags,
                &codes::VFX_EMPTY_SYSTEM,
                "emitter id must be non-empty",
                label,
                &format!("{span}.id"),
            );
        } else if !seen_ids.insert(em.id.clone()) {
            push_diag(
                &mut diags,
                &codes::VFX_EMPTY_SYSTEM,
                format!("duplicate emitter id '{}'", em.id),
                label,
                &format!("{span}.id"),
            );
        }

        validate_emitter(
            em,
            idx,
            asset,
            opts,
            label,
            &mut emitted_events,
            &mut consumed_events,
            &mut diags,
        );
    }

    validate_event_graph(
        asset.emitters.len(),
        &emitted_events,
        &consumed_events,
        label,
        &mut diags,
    );

    // 6. System-level & platform-tier budgets
    validate_budgets(asset, opts, label, &mut diags);

    Report::from_diagnostics(diags)
}

fn validate_lod(asset: &VfxAsset, label: &str, diags: &mut Vec<Diagnostic>) {
    if asset.lod.max_particles_total == 0 {
        push_diag(
            diags,
            &codes::VFX_UNBOUNDED_SPAWN,
            "lod.max_particles_total must be >= 1",
            label,
            "lod.max_particles_total",
        );
    } else if asset.lod.max_particles_total > MAX_GPU_PARTICLES {
        push_diag(
            diags,
            &codes::VFX_UNBOUNDED_SPAWN,
            format!(
                "lod.max_particles_total {} exceeds engine GPU cap {}",
                asset.lod.max_particles_total, MAX_GPU_PARTICLES
            ),
            label,
            "lod.max_particles_total",
        );
    }

    check_finite(
        asset.lod.culling.max_distance_m,
        label,
        "lod.culling.max_distance_m",
        diags,
    );
    if asset.lod.culling.max_distance_m.is_finite() && asset.lod.culling.max_distance_m <= 0.0 {
        push_diag(
            diags,
            &codes::VFX_BAD_LOD,
            format!(
                "lod.culling.max_distance_m must be > 0, got {}",
                asset.lod.culling.max_distance_m
            ),
            label,
            "lod.culling.max_distance_m",
        );
    }

    let mut prev_dist = 0.0f32;
    let mut prev_spawn = 1.0f32;
    let mut prev_cap = 1.0f32;
    for (i, lvl) in asset.lod.levels.iter().enumerate() {
        let sp = format!("lod.levels[{i}]");
        check_finite(
            lvl.max_distance_m,
            label,
            &format!("{sp}.max_distance_m"),
            diags,
        );
        check_finite(
            lvl.hysteresis_m,
            label,
            &format!("{sp}.hysteresis_m"),
            diags,
        );
        check_finite(
            lvl.spawn_rate_scale,
            label,
            &format!("{sp}.spawn_rate_scale"),
            diags,
        );
        check_finite(
            lvl.max_particles_scale,
            label,
            &format!("{sp}.max_particles_scale"),
            diags,
        );

        if lvl.max_distance_m.is_finite() {
            if lvl.max_distance_m <= prev_dist {
                push_diag(
                    diags,
                    &codes::VFX_BAD_LOD,
                    format!(
                        "LOD level {i} max_distance_m ({}) must strictly exceed previous ({prev_dist})",
                        lvl.max_distance_m
                    ),
                    label,
                    &format!("{sp}.max_distance_m"),
                );
            }
            if asset.lod.culling.max_distance_m.is_finite()
                && lvl.max_distance_m > asset.lod.culling.max_distance_m
            {
                push_diag(
                    diags,
                    &codes::VFX_BAD_LOD,
                    format!(
                        "LOD level {i} max_distance_m ({}) exceeds culling.max_distance_m ({})",
                        lvl.max_distance_m, asset.lod.culling.max_distance_m
                    ),
                    label,
                    &format!("{sp}.max_distance_m"),
                );
            }
            prev_dist = lvl.max_distance_m;
        }
        if lvl.hysteresis_m.is_finite() && lvl.hysteresis_m < 0.0 {
            push_diag(
                diags,
                &codes::VFX_BAD_LOD,
                format!(
                    "LOD level {i} hysteresis_m must be >= 0, got {}",
                    lvl.hysteresis_m
                ),
                label,
                &format!("{sp}.hysteresis_m"),
            );
        }
        if lvl.spawn_rate_scale.is_finite() {
            if !(0.0..=1.0).contains(&lvl.spawn_rate_scale) {
                push_diag(
                    diags,
                    &codes::VFX_BAD_LOD,
                    format!(
                        "LOD level {i} spawn_rate_scale must be in [0, 1], got {}",
                        lvl.spawn_rate_scale
                    ),
                    label,
                    &format!("{sp}.spawn_rate_scale"),
                );
            } else if i > 0 && lvl.spawn_rate_scale > prev_spawn {
                push_diag(
                    diags,
                    &codes::VFX_BAD_LOD,
                    format!(
                        "LOD level {i} spawn_rate_scale ({}) increases relative to closer LOD ({prev_spawn})",
                        lvl.spawn_rate_scale
                    ),
                    label,
                    &format!("{sp}.spawn_rate_scale"),
                );
            }
            prev_spawn = lvl.spawn_rate_scale;
        }
        if lvl.max_particles_scale.is_finite() {
            if !(0.0..=1.0).contains(&lvl.max_particles_scale) {
                push_diag(
                    diags,
                    &codes::VFX_BAD_LOD,
                    format!(
                        "LOD level {i} max_particles_scale must be in [0, 1], got {}",
                        lvl.max_particles_scale
                    ),
                    label,
                    &format!("{sp}.max_particles_scale"),
                );
            } else if i > 0 && lvl.max_particles_scale > prev_cap {
                push_diag(
                    diags,
                    &codes::VFX_BAD_LOD,
                    format!(
                        "LOD level {i} max_particles_scale ({}) increases relative to closer LOD ({prev_cap})",
                        lvl.max_particles_scale
                    ),
                    label,
                    &format!("{sp}.max_particles_scale"),
                );
            }
            prev_cap = lvl.max_particles_scale;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_emitter(
    em: &EmitterDef,
    idx: usize,
    asset: &VfxAsset,
    opts: &ValidateOptions,
    label: &str,
    emitted_events: &mut BTreeMap<String, Vec<usize>>,
    consumed_events: &mut BTreeMap<String, Vec<usize>>,
    diags: &mut Vec<Diagnostic>,
) {
    let span = format!("emitters[{idx}]");

    if em.max_particles == 0 {
        push_diag(
            diags,
            &codes::VFX_UNBOUNDED_SPAWN,
            format!("emitter '{}' max_particles must be >= 1", em.id),
            label,
            &format!("{span}.max_particles"),
        );
    } else if em.max_particles > MAX_GPU_PARTICLES {
        push_diag(
            diags,
            &codes::VFX_UNBOUNDED_SPAWN,
            format!(
                "emitter '{}' max_particles {} exceeds GPU ceiling {}",
                em.id, em.max_particles, MAX_GPU_PARTICLES
            ),
            label,
            &format!("{span}.max_particles"),
        );
    } else if asset.lod.max_particles_total > 0 && em.max_particles > asset.lod.max_particles_total
    {
        push_diag(
            diags,
            &codes::VFX_BUDGET_EXCEEDED,
            format!(
                "emitter '{}' max_particles ({}) exceeds system lod.max_particles_total ({})",
                em.id, em.max_particles, asset.lod.max_particles_total
            ),
            label,
            &format!("{span}.max_particles"),
        );
    }

    check_vec3_finite(em.origin, label, &format!("{span}.origin"), diags);
    validate_positive_range(em.lifetime, label, &format!("{span}.lifetime"), diags);
    validate_shape(&em.shape, opts, label, &format!("{span}.shape"), diags);

    // Stage 1: Spawn
    if em.stages.spawn.is_empty() {
        push_diag(
            diags,
            &codes::VFX_UNBOUNDED_SPAWN,
            format!("emitter '{}' has no spawn modules", em.id),
            label,
            &format!("{span}.stages.spawn"),
        );
    }
    for (mi, m) in em.stages.spawn.iter().enumerate() {
        let mspan = format!("{span}.stages.spawn[{mi}]");
        match m {
            SpawnModule::Rate { rate_per_sec } => {
                check_finite(
                    *rate_per_sec,
                    label,
                    &format!("{mspan}.rate_per_sec"),
                    diags,
                );
                if rate_per_sec.is_finite()
                    && (*rate_per_sec < 0.0 || *rate_per_sec > MAX_SAFE_SPAWN_RATE)
                {
                    push_diag(
                        diags,
                        &codes::VFX_UNBOUNDED_SPAWN,
                        format!(
                            "spawn rate_per_sec {rate_per_sec} is outside [0, {MAX_SAFE_SPAWN_RATE}]"
                        ),
                        label,
                        &format!("{mspan}.rate_per_sec"),
                    );
                }
            }
            SpawnModule::RateCurve { curve, scale } => {
                check_finite(*scale, label, &format!("{mspan}.scale"), diags);
                if scale.is_finite() && (*scale < 0.0 || *scale > MAX_SAFE_SPAWN_RATE) {
                    push_diag(
                        diags,
                        &codes::VFX_UNBOUNDED_SPAWN,
                        format!("rate_curve scale {scale} is outside [0, {MAX_SAFE_SPAWN_RATE}]"),
                        label,
                        &format!("{mspan}.scale"),
                    );
                }
                validate_curve(curve, true, label, &format!("{mspan}.curve"), diags);
            }
            SpawnModule::Burst {
                time_sec,
                count,
                count_max,
                cycles,
                interval_sec,
                probability,
            } => {
                check_finite(*time_sec, label, &format!("{mspan}.time_sec"), diags);
                check_finite(
                    *interval_sec,
                    label,
                    &format!("{mspan}.interval_sec"),
                    diags,
                );
                check_finite(*probability, label, &format!("{mspan}.probability"), diags);
                if time_sec.is_finite() && *time_sec < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("burst time_sec must be >= 0, got {time_sec}"),
                        label,
                        &format!("{mspan}.time_sec"),
                    );
                }
                if *count == 0 {
                    push_diag(
                        diags,
                        &codes::VFX_UNBOUNDED_SPAWN,
                        "burst count must be >= 1",
                        label,
                        &format!("{mspan}.count"),
                    );
                }
                if let Some(cmax) = count_max {
                    if *cmax < *count {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            format!("burst count_max ({cmax}) must be >= count ({count})"),
                            label,
                            &format!("{mspan}.count_max"),
                        );
                    }
                }
                if *cycles == 0 {
                    push_diag(
                        diags,
                        &codes::VFX_UNBOUNDED_SPAWN,
                        "burst cycles == 0 (unbounded repeat) is disallowed; specify a finite cycle count >= 1",
                        label,
                        &format!("{mspan}.cycles"),
                    );
                } else if *cycles > 1 && interval_sec.is_finite() && *interval_sec <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_UNBOUNDED_SPAWN,
                        format!(
                            "burst with cycles={cycles} requires interval_sec > 0, got {interval_sec}"
                        ),
                        label,
                        &format!("{mspan}.interval_sec"),
                    );
                }
                if probability.is_finite() && !(0.0..=1.0).contains(probability) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("burst probability must be in [0, 1], got {probability}"),
                        label,
                        &format!("{mspan}.probability"),
                    );
                }
            }
            SpawnModule::OnEvent {
                event_name,
                count,
                inherit_velocity_scale,
                ..
            } => {
                if event_name.trim().is_empty() {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_EVENT,
                        "on_event spawn module requires a non-empty event_name",
                        label,
                        &format!("{mspan}.event_name"),
                    );
                } else {
                    consumed_events
                        .entry(event_name.clone())
                        .or_default()
                        .push(idx);
                }
                if *count == 0 {
                    push_diag(
                        diags,
                        &codes::VFX_UNBOUNDED_SPAWN,
                        "on_event count must be >= 1",
                        label,
                        &format!("{mspan}.count"),
                    );
                } else if em.max_particles > 0 && *count > em.max_particles {
                    push_diag(
                        diags,
                        &codes::VFX_BUDGET_EXCEEDED,
                        format!(
                            "on_event count ({count}) exceeds emitter max_particles ({})",
                            em.max_particles
                        ),
                        label,
                        &format!("{mspan}.count"),
                    );
                }
                check_finite(
                    *inherit_velocity_scale,
                    label,
                    &format!("{mspan}.inherit_velocity_scale"),
                    diags,
                );
            }
        }
    }

    // Stage 2: Init
    let mut max_init_size = 0.05f32;
    for (mi, m) in em.stages.init.iter().enumerate() {
        let mspan = format!("{span}.stages.init[{mi}]");
        match m {
            InitModule::PositionOffset { min, max } => {
                check_vec3_finite(*min, label, &format!("{mspan}.min"), diags);
                check_vec3_finite(*max, label, &format!("{mspan}.max"), diags);
                if min.iter().all(|v| v.is_finite())
                    && max.iter().all(|v| v.is_finite())
                    && (min[0] > max[0] || min[1] > max[1] || min[2] > max[2])
                {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        "position_offset min must be <= max on all axes",
                        label,
                        &mspan,
                    );
                }
            }
            InitModule::InitialVelocity { mode } => match mode {
                VelocityMode::Range { min, max } => {
                    check_vec3_finite(*min, label, &format!("{mspan}.min"), diags);
                    check_vec3_finite(*max, label, &format!("{mspan}.max"), diags);
                    if min.iter().all(|v| v.is_finite())
                        && max.iter().all(|v| v.is_finite())
                        && (min[0] > max[0] || min[1] > max[1] || min[2] > max[2])
                    {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            "initial_velocity range min must be <= max on all axes",
                            label,
                            &mspan,
                        );
                    }
                }
                VelocityMode::Radial {
                    speed_min,
                    speed_max,
                } => {
                    check_finite(*speed_min, label, &format!("{mspan}.speed_min"), diags);
                    check_finite(*speed_max, label, &format!("{mspan}.speed_max"), diags);
                    if speed_min.is_finite() && speed_max.is_finite() && speed_min > speed_max {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            format!("radial speed_min ({speed_min}) > speed_max ({speed_max})"),
                            label,
                            &mspan,
                        );
                    }
                }
                VelocityMode::Cone {
                    direction,
                    angle_deg,
                    speed_min,
                    speed_max,
                } => {
                    check_vec3_finite(*direction, label, &format!("{mspan}.direction"), diags);
                    check_finite(*angle_deg, label, &format!("{mspan}.angle_deg"), diags);
                    check_finite(*speed_min, label, &format!("{mspan}.speed_min"), diags);
                    check_finite(*speed_max, label, &format!("{mspan}.speed_max"), diags);
                    if direction.iter().all(|v| v.is_finite()) && vec3_len_sq(*direction) <= 1.0e-10
                    {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_SHAPE,
                            "velocity cone direction must be non-zero",
                            label,
                            &format!("{mspan}.direction"),
                        );
                    }
                    if angle_deg.is_finite() && !(0.0..=180.0).contains(angle_deg) {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            format!("velocity cone angle_deg must be in [0, 180], got {angle_deg}"),
                            label,
                            &format!("{mspan}.angle_deg"),
                        );
                    }
                    if speed_min.is_finite() && speed_max.is_finite() && speed_min > speed_max {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            format!("cone speed_min ({speed_min}) > speed_max ({speed_max})"),
                            label,
                            &mspan,
                        );
                    }
                }
            },
            InitModule::InitialColor { rgba, rgba_max } => {
                validate_rgba(*rgba, label, &format!("{mspan}.rgba"), diags);
                if let Some(hi) = rgba_max {
                    validate_rgba(*hi, label, &format!("{mspan}.rgba_max"), diags);
                }
            }
            InitModule::InitialSize {
                min,
                max,
                non_uniform_scale,
            } => {
                validate_positive_range(ValueRange::new(*min, *max), label, &mspan, diags);
                if max.is_finite() {
                    max_init_size = max_init_size.max(*max);
                }
                if let Some(s) = non_uniform_scale {
                    check_vec3_finite(*s, label, &format!("{mspan}.non_uniform_scale"), diags);
                    if s.iter().all(|v| v.is_finite()) && s.iter().any(|&v| v <= 0.0) {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            "non_uniform_scale components must be > 0",
                            label,
                            &format!("{mspan}.non_uniform_scale"),
                        );
                    }
                }
            }
            InitModule::InitialRotation {
                angle_min_deg,
                angle_max_deg,
                angular_velocity_min_deg,
                angular_velocity_max_deg,
            } => {
                check_finite(
                    *angle_min_deg,
                    label,
                    &format!("{mspan}.angle_min_deg"),
                    diags,
                );
                check_finite(
                    *angle_max_deg,
                    label,
                    &format!("{mspan}.angle_max_deg"),
                    diags,
                );
                check_finite(
                    *angular_velocity_min_deg,
                    label,
                    &format!("{mspan}.angular_velocity_min_deg"),
                    diags,
                );
                check_finite(
                    *angular_velocity_max_deg,
                    label,
                    &format!("{mspan}.angular_velocity_max_deg"),
                    diags,
                );
                if angle_min_deg.is_finite()
                    && angle_max_deg.is_finite()
                    && angle_min_deg > angle_max_deg
                {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        "initial_rotation angle_min_deg > angle_max_deg",
                        label,
                        &mspan,
                    );
                }
                if angular_velocity_min_deg.is_finite()
                    && angular_velocity_max_deg.is_finite()
                    && angular_velocity_min_deg > angular_velocity_max_deg
                {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        "initial_rotation angular_velocity_min_deg > angular_velocity_max_deg",
                        label,
                        &mspan,
                    );
                }
            }
            InitModule::InitialAge {
                min_normalized,
                max_normalized,
            } => {
                check_finite(
                    *min_normalized,
                    label,
                    &format!("{mspan}.min_normalized"),
                    diags,
                );
                check_finite(
                    *max_normalized,
                    label,
                    &format!("{mspan}.max_normalized"),
                    diags,
                );
                if min_normalized.is_finite()
                    && max_normalized.is_finite()
                    && (*min_normalized < 0.0
                        || *max_normalized >= 1.0
                        || *min_normalized > *max_normalized)
                {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!(
                            "initial_age must satisfy 0 <= min ({min_normalized}) <= max ({max_normalized}) < 1"
                        ),
                        label,
                        &mspan,
                    );
                }
            }
            InitModule::Mass { min, max } => {
                validate_positive_range(ValueRange::new(*min, *max), label, &mspan, diags);
            }
        }
    }

    // Stage 3: Update
    for (mi, m) in em.stages.update.iter().enumerate() {
        let mspan = format!("{span}.stages.update[{mi}]");
        match m {
            UpdateModule::Gravity { acceleration } => {
                check_vec3_finite(
                    *acceleration,
                    label,
                    &format!("{mspan}.acceleration"),
                    diags,
                );
            }
            UpdateModule::Drag { coefficient } => {
                check_finite(*coefficient, label, &format!("{mspan}.coefficient"), diags);
                if coefficient.is_finite() && *coefficient < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("drag coefficient must be >= 0, got {coefficient}"),
                        label,
                        &format!("{mspan}.coefficient"),
                    );
                }
            }
            UpdateModule::CurlNoise {
                strength,
                frequency,
                scroll_speed,
                octaves,
            } => {
                check_finite(*strength, label, &format!("{mspan}.strength"), diags);
                check_finite(*frequency, label, &format!("{mspan}.frequency"), diags);
                check_finite(
                    *scroll_speed,
                    label,
                    &format!("{mspan}.scroll_speed"),
                    diags,
                );
                if frequency.is_finite() && *frequency <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("curl_noise frequency must be > 0, got {frequency}"),
                        label,
                        &format!("{mspan}.frequency"),
                    );
                }
                if !(1..=4).contains(octaves) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("curl_noise octaves must be in 1..=4, got {octaves}"),
                        label,
                        &format!("{mspan}.octaves"),
                    );
                }
            }
            UpdateModule::Vortex {
                origin,
                axis,
                tangential_strength,
                pull_strength,
                radius,
            } => {
                check_vec3_finite(*origin, label, &format!("{mspan}.origin"), diags);
                check_vec3_finite(*axis, label, &format!("{mspan}.axis"), diags);
                check_finite(
                    *tangential_strength,
                    label,
                    &format!("{mspan}.tangential_strength"),
                    diags,
                );
                check_finite(
                    *pull_strength,
                    label,
                    &format!("{mspan}.pull_strength"),
                    diags,
                );
                check_finite(*radius, label, &format!("{mspan}.radius"), diags);
                if axis.iter().all(|v| v.is_finite()) && vec3_len_sq(*axis) <= 1.0e-10 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_SHAPE,
                        "vortex axis must be non-zero",
                        label,
                        &format!("{mspan}.axis"),
                    );
                }
                if radius.is_finite() && *radius <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("vortex radius must be > 0, got {radius}"),
                        label,
                        &format!("{mspan}.radius"),
                    );
                }
            }
            UpdateModule::Attractor {
                target,
                strength,
                radius,
                falloff_exponent,
                kill_radius,
            } => {
                check_vec3_finite(*target, label, &format!("{mspan}.target"), diags);
                check_finite(*strength, label, &format!("{mspan}.strength"), diags);
                check_finite(*radius, label, &format!("{mspan}.radius"), diags);
                check_finite(
                    *falloff_exponent,
                    label,
                    &format!("{mspan}.falloff_exponent"),
                    diags,
                );
                check_finite(*kill_radius, label, &format!("{mspan}.kill_radius"), diags);
                if radius.is_finite() && *radius <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("attractor radius must be > 0, got {radius}"),
                        label,
                        &format!("{mspan}.radius"),
                    );
                }
                if falloff_exponent.is_finite() && *falloff_exponent < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("attractor falloff_exponent must be >= 0, got {falloff_exponent}"),
                        label,
                        &format!("{mspan}.falloff_exponent"),
                    );
                }
                if kill_radius.is_finite() && *kill_radius < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("attractor kill_radius must be >= 0, got {kill_radius}"),
                        label,
                        &format!("{mspan}.kill_radius"),
                    );
                }
            }
            UpdateModule::Wind {
                velocity,
                gust_strength,
                gust_frequency,
            } => {
                check_vec3_finite(*velocity, label, &format!("{mspan}.velocity"), diags);
                check_finite(
                    *gust_strength,
                    label,
                    &format!("{mspan}.gust_strength"),
                    diags,
                );
                check_finite(
                    *gust_frequency,
                    label,
                    &format!("{mspan}.gust_frequency"),
                    diags,
                );
                if gust_strength.is_finite() && *gust_strength < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("wind gust_strength must be >= 0, got {gust_strength}"),
                        label,
                        &format!("{mspan}.gust_strength"),
                    );
                }
                if gust_frequency.is_finite() && *gust_frequency < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("wind gust_frequency must be >= 0, got {gust_frequency}"),
                        label,
                        &format!("{mspan}.gust_frequency"),
                    );
                }
            }
            UpdateModule::ColorOverLife { gradient } => {
                validate_gradient(gradient, label, &format!("{mspan}.gradient"), diags);
            }
            UpdateModule::SizeOverLife { curve } => {
                validate_curve(curve, true, label, &format!("{mspan}.curve"), diags);
            }
            UpdateModule::AlphaOverLife { curve } => {
                validate_curve(curve, true, label, &format!("{mspan}.curve"), diags);
                for (ki, k) in curve.keys.iter().enumerate() {
                    if k.value.is_finite() && k.value > 1.0 {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_CURVE,
                            format!("alpha_over_life key[{ki}] value {} exceeds 1.0", k.value),
                            label,
                            &format!("{mspan}.curve.keys[{ki}]"),
                        );
                    }
                }
            }
            UpdateModule::VelocityScaleOverLife { curve } => {
                validate_curve(curve, true, label, &format!("{mspan}.curve"), diags);
            }
            UpdateModule::RotationRateOverLife { curve } => {
                validate_curve(curve, false, label, &format!("{mspan}.curve"), diags);
            }
            UpdateModule::PlaneCollision {
                point,
                normal,
                restitution,
                friction,
                emit_event,
                ..
            } => {
                check_vec3_finite(*point, label, &format!("{mspan}.point"), diags);
                check_vec3_finite(*normal, label, &format!("{mspan}.normal"), diags);
                check_finite(*restitution, label, &format!("{mspan}.restitution"), diags);
                check_finite(*friction, label, &format!("{mspan}.friction"), diags);
                if normal.iter().all(|v| v.is_finite()) && vec3_len_sq(*normal) <= 1.0e-10 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_SHAPE,
                        "plane_collision normal must be non-zero",
                        label,
                        &format!("{mspan}.normal"),
                    );
                }
                if restitution.is_finite() && !(0.0..=1.0).contains(restitution) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("plane_collision restitution must be in [0, 1], got {restitution}"),
                        label,
                        &format!("{mspan}.restitution"),
                    );
                }
                if friction.is_finite() && !(0.0..=1.0).contains(friction) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!("plane_collision friction must be in [0, 1], got {friction}"),
                        label,
                        &format!("{mspan}.friction"),
                    );
                }
                if let Some(ev) = emit_event {
                    if ev.trim().is_empty() {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_EVENT,
                            "plane_collision emit_event cannot be empty",
                            label,
                            &format!("{mspan}.emit_event"),
                        );
                    } else {
                        emitted_events.entry(ev.clone()).or_default().push(idx);
                    }
                }
            }
            UpdateModule::DepthBufferCollision {
                thickness_m,
                restitution,
                friction,
                fallback_floor_y,
                emit_event,
                ..
            } => {
                check_finite(*thickness_m, label, &format!("{mspan}.thickness_m"), diags);
                check_finite(*restitution, label, &format!("{mspan}.restitution"), diags);
                check_finite(*friction, label, &format!("{mspan}.friction"), diags);
                if let Some(fy) = fallback_floor_y {
                    check_finite(*fy, label, &format!("{mspan}.fallback_floor_y"), diags);
                }
                if thickness_m.is_finite() && *thickness_m <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!(
                            "depth_buffer_collision thickness_m must be > 0, got {thickness_m}"
                        ),
                        label,
                        &format!("{mspan}.thickness_m"),
                    );
                }
                if restitution.is_finite() && !(0.0..=1.0).contains(restitution) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!(
                            "depth_buffer_collision restitution must be in [0, 1], got {restitution}"
                        ),
                        label,
                        &format!("{mspan}.restitution"),
                    );
                }
                if friction.is_finite() && !(0.0..=1.0).contains(friction) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RANGE,
                        format!(
                            "depth_buffer_collision friction must be in [0, 1], got {friction}"
                        ),
                        label,
                        &format!("{mspan}.friction"),
                    );
                }
                if let Some(ev) = emit_event {
                    if ev.trim().is_empty() {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_EVENT,
                            "depth_buffer_collision emit_event cannot be empty",
                            label,
                            &format!("{mspan}.emit_event"),
                        );
                    } else {
                        emitted_events.entry(ev.clone()).or_default().push(idx);
                    }
                }
            }
            UpdateModule::EmitEvent {
                trigger,
                event_name,
                max_events_per_frame,
            } => {
                if event_name.trim().is_empty() {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_EVENT,
                        "emit_event requires a non-empty event_name",
                        label,
                        &format!("{mspan}.event_name"),
                    );
                } else {
                    emitted_events
                        .entry(event_name.clone())
                        .or_default()
                        .push(idx);
                }
                if *max_events_per_frame == 0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_EVENT,
                        "emit_event max_events_per_frame must be >= 1",
                        label,
                        &format!("{mspan}.max_events_per_frame"),
                    );
                }
                if let EventTrigger::OnAge { normalized_age } = trigger {
                    check_finite(
                        *normalized_age,
                        label,
                        &format!("{mspan}.trigger.normalized_age"),
                        diags,
                    );
                    if normalized_age.is_finite()
                        && (*normalized_age <= 0.0 || *normalized_age >= 1.0)
                    {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RANGE,
                            format!(
                                "emit_event on_age normalized_age must be in (0, 1), got {normalized_age}"
                            ),
                            label,
                            &format!("{mspan}.trigger.normalized_age"),
                        );
                    }
                }
            }
        }
    }

    // Stage 4: Render
    if em.stages.render.is_empty() {
        push_diag(
            diags,
            &codes::VFX_BAD_RENDERER,
            format!("emitter '{}' must define at least one render module", em.id),
            label,
            &format!("{span}.stages.render"),
        );
    }
    for (mi, rm) in em.stages.render.iter().enumerate() {
        let mspan = format!("{span}.stages.render[{mi}]");
        match rm {
            RenderModule::Sprite {
                texture,
                blend_mode,
                alignment,
                stretch_scale,
                soft_particles,
                flipbook,
                ..
            } => {
                check_finite(
                    *stretch_scale,
                    label,
                    &format!("{mspan}.stretch_scale"),
                    diags,
                );
                if stretch_scale.is_finite() && *stretch_scale < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("sprite stretch_scale must be >= 0, got {stretch_scale}"),
                        label,
                        &format!("{mspan}.stretch_scale"),
                    );
                }
                if let SpriteAlignment::AxisLocked { axis } = alignment {
                    check_vec3_finite(*axis, label, &format!("{mspan}.alignment.axis"), diags);
                    if axis.iter().all(|v| v.is_finite()) && vec3_len_sq(*axis) <= 1.0e-10 {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RENDERER,
                            "axis_locked sprite alignment axis must be non-zero",
                            label,
                            &format!("{mspan}.alignment.axis"),
                        );
                    }
                }
                if let Some(sp) = soft_particles {
                    check_finite(
                        sp.fade_distance_m,
                        label,
                        &format!("{mspan}.soft_particles.fade_distance_m"),
                        diags,
                    );
                    check_finite(
                        sp.contrast,
                        label,
                        &format!("{mspan}.soft_particles.contrast"),
                        diags,
                    );
                    if sp.fade_distance_m.is_finite() && sp.fade_distance_m <= 0.0 {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RENDERER,
                            format!(
                                "soft_particles fade_distance_m must be > 0, got {}",
                                sp.fade_distance_m
                            ),
                            label,
                            &format!("{mspan}.soft_particles.fade_distance_m"),
                        );
                    }
                    if sp.contrast.is_finite() && sp.contrast <= 0.0 {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RENDERER,
                            format!("soft_particles contrast must be > 0, got {}", sp.contrast),
                            label,
                            &format!("{mspan}.soft_particles.contrast"),
                        );
                    }
                }
                if let Some(fb) = flipbook {
                    check_finite(fb.fps, label, &format!("{mspan}.flipbook.fps"), diags);
                    if fb.cols == 0 || fb.rows == 0 {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RENDERER,
                            format!(
                                "flipbook cols ({}) and rows ({}) must be >= 1",
                                fb.cols, fb.rows
                            ),
                            label,
                            &format!("{mspan}.flipbook"),
                        );
                    }
                    if fb.fps.is_finite() {
                        let invalid_fps = match fb.loop_mode {
                            FlipbookLoopMode::LifetimeMapped => fb.fps < 0.0,
                            FlipbookLoopMode::PlayOnce | FlipbookLoopMode::Loop => fb.fps <= 0.0,
                        };
                        if invalid_fps {
                            push_diag(
                                diags,
                                &codes::VFX_BAD_RENDERER,
                                format!("flipbook fps {} is invalid for loop_mode", fb.fps),
                                label,
                                &format!("{mspan}.flipbook.fps"),
                            );
                        }
                    }
                    if texture.is_none() {
                        push_diag(
                            diags,
                            &codes::VFX_MISSING_TEXTURE,
                            "flipbook renderer has no texture atlas path configured",
                            label,
                            &format!("{mspan}.texture"),
                        );
                    }
                }
                check_optional_asset_ref(
                    texture.as_deref(),
                    "texture",
                    opts,
                    label,
                    &format!("{mspan}.texture"),
                    diags,
                );
                if opts.check_overdraw_risk
                    && *blend_mode == BlendMode::Alpha
                    && em.max_particles >= 96
                    && max_init_size >= 0.6
                    && soft_particles.is_none()
                {
                    push_diag(
                        diags,
                        &codes::VFX_OVERDRAW_RISK,
                        format!(
                            "large alpha-blended sprite emitter '{}' ({} particles, size {:.2}m) lacks soft_particles",
                            em.id, em.max_particles, max_init_size
                        ),
                        label,
                        &mspan,
                    );
                }
            }
            RenderModule::Mesh {
                mesh_asset,
                texture,
                ..
            } => {
                if mesh_asset.trim().is_empty() {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        "mesh renderer requires a non-empty mesh_asset path",
                        label,
                        &format!("{mspan}.mesh_asset"),
                    );
                } else {
                    check_optional_asset_ref(
                        Some(mesh_asset.as_str()),
                        "mesh",
                        opts,
                        label,
                        &format!("{mspan}.mesh_asset"),
                        diags,
                    );
                }
                check_optional_asset_ref(
                    texture.as_deref(),
                    "texture",
                    opts,
                    label,
                    &format!("{mspan}.texture"),
                    diags,
                );
            }
            RenderModule::Ribbon {
                texture,
                width,
                width_over_trail,
                max_segments,
                min_segment_distance,
                uv_tiling,
                tessellation,
                soft_particles,
                ..
            } => {
                check_finite(*width, label, &format!("{mspan}.width"), diags);
                check_finite(
                    *min_segment_distance,
                    label,
                    &format!("{mspan}.min_segment_distance"),
                    diags,
                );
                check_finite(*uv_tiling, label, &format!("{mspan}.uv_tiling"), diags);
                if width.is_finite() && *width <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("ribbon width must be > 0, got {width}"),
                        label,
                        &format!("{mspan}.width"),
                    );
                }
                if *max_segments < 2 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("ribbon max_segments must be >= 2, got {max_segments}"),
                        label,
                        &format!("{mspan}.max_segments"),
                    );
                }
                if min_segment_distance.is_finite() && *min_segment_distance <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!(
                            "ribbon min_segment_distance must be > 0, got {min_segment_distance}"
                        ),
                        label,
                        &format!("{mspan}.min_segment_distance"),
                    );
                }
                if uv_tiling.is_finite() && *uv_tiling <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("ribbon uv_tiling must be > 0, got {uv_tiling}"),
                        label,
                        &format!("{mspan}.uv_tiling"),
                    );
                }
                if !(1..=8).contains(tessellation) {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("ribbon tessellation must be in 1..=8, got {tessellation}"),
                        label,
                        &format!("{mspan}.tessellation"),
                    );
                }
                if let Some(curve) = width_over_trail {
                    validate_curve(
                        curve,
                        true,
                        label,
                        &format!("{mspan}.width_over_trail"),
                        diags,
                    );
                }
                if let Some(sp) = soft_particles {
                    check_finite(
                        sp.fade_distance_m,
                        label,
                        &format!("{mspan}.soft_particles.fade_distance_m"),
                        diags,
                    );
                    if sp.fade_distance_m.is_finite() && sp.fade_distance_m <= 0.0 {
                        push_diag(
                            diags,
                            &codes::VFX_BAD_RENDERER,
                            "ribbon soft_particles fade_distance_m must be > 0",
                            label,
                            &format!("{mspan}.soft_particles.fade_distance_m"),
                        );
                    }
                }
                check_optional_asset_ref(
                    texture.as_deref(),
                    "texture",
                    opts,
                    label,
                    &format!("{mspan}.texture"),
                    diags,
                );
            }
            RenderModule::PointLight {
                color_scale,
                radius,
                max_lights,
            } => {
                check_finite(*color_scale, label, &format!("{mspan}.color_scale"), diags);
                check_finite(*radius, label, &format!("{mspan}.radius"), diags);
                if color_scale.is_finite() && *color_scale < 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("point_light color_scale must be >= 0, got {color_scale}"),
                        label,
                        &format!("{mspan}.color_scale"),
                    );
                }
                if radius.is_finite() && *radius <= 0.0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        format!("point_light radius must be > 0, got {radius}"),
                        label,
                        &format!("{mspan}.radius"),
                    );
                }
                if *max_lights == 0 {
                    push_diag(
                        diags,
                        &codes::VFX_BAD_RENDERER,
                        "point_light max_lights must be >= 1",
                        label,
                        &format!("{mspan}.max_lights"),
                    );
                }
            }
        }
    }
}

fn validate_shape(
    shape: &EmitterShape,
    opts: &ValidateOptions,
    label: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    match shape {
        EmitterShape::Point => {}
        EmitterShape::Sphere { radius, .. } => {
            check_finite(*radius, label, &format!("{span}.radius"), diags);
            if radius.is_finite() && *radius <= 0.0 {
                push_diag(
                    diags,
                    &codes::VFX_BAD_SHAPE,
                    format!("sphere radius must be > 0, got {radius}"),
                    label,
                    &format!("{span}.radius"),
                );
            }
        }
        EmitterShape::Cone {
            angle_deg,
            radius,
            length,
            ..
        } => {
            check_finite(*angle_deg, label, &format!("{span}.angle_deg"), diags);
            check_finite(*radius, label, &format!("{span}.radius"), diags);
            check_finite(*length, label, &format!("{span}.length"), diags);
            if angle_deg.is_finite() && (*angle_deg <= 0.0 || *angle_deg > 90.0) {
                push_diag(
                    diags,
                    &codes::VFX_BAD_SHAPE,
                    format!("cone angle_deg must be in (0, 90], got {angle_deg}"),
                    label,
                    &format!("{span}.angle_deg"),
                );
            }
            if radius.is_finite() && *radius < 0.0 {
                push_diag(
                    diags,
                    &codes::VFX_BAD_SHAPE,
                    format!("cone radius must be >= 0, got {radius}"),
                    label,
                    &format!("{span}.radius"),
                );
            }
            if length.is_finite() && *length < 0.0 {
                push_diag(
                    diags,
                    &codes::VFX_BAD_SHAPE,
                    format!("cone length must be >= 0, got {length}"),
                    label,
                    &format!("{span}.length"),
                );
            }
        }
        EmitterShape::Box { half_extents, .. } => {
            check_vec3_finite(*half_extents, label, &format!("{span}.half_extents"), diags);
            if half_extents.iter().all(|v| v.is_finite()) && half_extents.iter().any(|&v| v <= 0.0)
            {
                push_diag(
                    diags,
                    &codes::VFX_BAD_SHAPE,
                    "box half_extents must be strictly positive on all axes",
                    label,
                    &format!("{span}.half_extents"),
                );
            }
        }
        EmitterShape::MeshSurface {
            mesh_asset,
            normal_offset,
            ..
        } => {
            check_finite(
                *normal_offset,
                label,
                &format!("{span}.normal_offset"),
                diags,
            );
            if mesh_asset.trim().is_empty() {
                push_diag(
                    diags,
                    &codes::VFX_BAD_SHAPE,
                    "mesh_surface shape requires a non-empty mesh_asset path",
                    label,
                    &format!("{span}.mesh_asset"),
                );
            } else {
                check_optional_asset_ref(
                    Some(mesh_asset.as_str()),
                    "mesh",
                    opts,
                    label,
                    &format!("{span}.mesh_asset"),
                    diags,
                );
            }
        }
    }
}

fn validate_event_graph(
    emitter_count: usize,
    emitted: &BTreeMap<String, Vec<usize>>,
    consumed: &BTreeMap<String, Vec<usize>>,
    label: &str,
    diags: &mut Vec<Diagnostic>,
) {
    // Check that every consumed event is produced by at least one emitter.
    for (ev, consumers) in consumed {
        if !emitted.contains_key(ev) {
            for &ci in consumers {
                push_diag(
                    diags,
                    &codes::VFX_BAD_EVENT,
                    format!("emitter[{ci}] listens for event '{ev}' which no emitter produces"),
                    label,
                    &format!("emitters[{ci}].stages.spawn"),
                );
            }
        }
    }

    // Build directed adjacency: producer -> consumer, and run 3-color DFS for cycles.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); emitter_count];
    for (ev, producers) in emitted {
        if let Some(consumers) = consumed.get(ev) {
            for &p in producers {
                for &c in consumers {
                    adj[p].push(c);
                }
            }
        }
    }

    let mut color = vec![0u8; emitter_count]; // 0 = white, 1 = gray, 2 = black
    fn dfs(u: usize, adj: &[Vec<usize>], color: &mut [u8]) -> bool {
        color[u] = 1;
        for &v in &adj[u] {
            if color[v] == 1 || (color[v] == 0 && dfs(v, adj, color)) {
                return true;
            }
        }
        color[u] = 2;
        false
    }

    for i in 0..emitter_count {
        if color[i] == 0 && dfs(i, &adj, &mut color) {
            push_diag(
                diags,
                &codes::VFX_BAD_EVENT,
                "cyclic sub-emitter event chain detected; event graphs must be acyclic",
                label,
                "emitters",
            );
            break;
        }
    }
}

fn validate_budgets(
    asset: &VfxAsset,
    opts: &ValidateOptions,
    label: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let est = asset.budget_estimate;
    check_finite(
        est.estimated_overdraw_layers,
        label,
        "budget_estimate.estimated_overdraw_layers",
        diags,
    );
    if est.peak_particles == 0 {
        push_diag(
            diags,
            &codes::VFX_BAD_RANGE,
            "budget_estimate.peak_particles must be >= 1",
            label,
            "budget_estimate.peak_particles",
        );
    }
    if est.estimated_overdraw_layers.is_finite() && est.estimated_overdraw_layers < 0.0 {
        push_diag(
            diags,
            &codes::VFX_BAD_RANGE,
            "budget_estimate.estimated_overdraw_layers must be >= 0",
            label,
            "budget_estimate.estimated_overdraw_layers",
        );
    }

    if asset.lod.max_particles_total > 0 && est.peak_particles > asset.lod.max_particles_total {
        push_diag(
            diags,
            &codes::VFX_BUDGET_EXCEEDED,
            format!(
                "budget_estimate.peak_particles ({}) exceeds lod.max_particles_total ({})",
                est.peak_particles, asset.lod.max_particles_total
            ),
            label,
            "budget_estimate.peak_particles",
        );
    }

    let tier = opts.platform_tier.unwrap_or(est.target_tier);
    let limits = tier.limits();

    if asset.lod.max_particles_total > limits.max_particles {
        push_diag(
            diags,
            &codes::VFX_BUDGET_EXCEEDED,
            format!(
                "lod.max_particles_total ({}) exceeds {:?} tier cap ({})",
                asset.lod.max_particles_total, tier, limits.max_particles
            ),
            label,
            "lod.max_particles_total",
        );
    }
    if est.estimated_overdraw_layers.is_finite()
        && est.estimated_overdraw_layers > limits.max_overdraw_layers
    {
        push_diag(
            diags,
            &codes::VFX_BUDGET_EXCEEDED,
            format!(
                "estimated_overdraw_layers ({:.2}x) exceeds {:?} tier cap ({:.2}x)",
                est.estimated_overdraw_layers, tier, limits.max_overdraw_layers
            ),
            label,
            "budget_estimate.estimated_overdraw_layers",
        );
    }
    let computed_mem = estimate_gpu_memory_bytes(asset);
    if computed_mem > limits.max_gpu_memory_bytes {
        push_diag(
            diags,
            &codes::VFX_BUDGET_EXCEEDED,
            format!(
                "computed GPU memory ({computed_mem} B) exceeds {:?} tier cap ({} B)",
                tier, limits.max_gpu_memory_bytes
            ),
            label,
            "budget_estimate.gpu_memory_bytes",
        );
    }
    let draw_calls = count_draw_calls(asset);
    if draw_calls > limits.max_draw_calls {
        push_diag(
            diags,
            &codes::VFX_BUDGET_EXCEEDED,
            format!(
                "draw call count ({draw_calls}) exceeds {:?} tier cap ({})",
                tier, limits.max_draw_calls
            ),
            label,
            "budget_estimate.draw_calls",
        );
    }
}

fn validate_curve(
    curve: &FloatCurve,
    non_negative: bool,
    label: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    if curve.keys.is_empty() {
        push_diag(
            diags,
            &codes::VFX_BAD_CURVE,
            "float curve must contain at least one keyframe",
            label,
            span,
        );
        return;
    }
    let mut prev_t = -1.0f32;
    for (i, k) in curve.keys.iter().enumerate() {
        let kspan = format!("{span}.keys[{i}]");
        check_finite(k.t, label, &format!("{kspan}.t"), diags);
        check_finite(k.value, label, &format!("{kspan}.value"), diags);
        if k.t.is_finite() {
            if !(0.0..=1.0).contains(&k.t) {
                push_diag(
                    diags,
                    &codes::VFX_BAD_CURVE,
                    format!("curve key[{i}].t ({}) must be in [0, 1]", k.t),
                    label,
                    &format!("{kspan}.t"),
                );
            } else if k.t < prev_t {
                push_diag(
                    diags,
                    &codes::VFX_BAD_CURVE,
                    format!("curve key[{i}].t ({}) is out of order after {prev_t}", k.t),
                    label,
                    &format!("{kspan}.t"),
                );
            }
            prev_t = k.t;
        }
        if non_negative && k.value.is_finite() && k.value < 0.0 {
            push_diag(
                diags,
                &codes::VFX_BAD_CURVE,
                format!("curve key[{i}].value ({}) must be >= 0", k.value),
                label,
                &format!("{kspan}.value"),
            );
        }
    }
}

fn validate_gradient(grad: &ColorGradient, label: &str, span: &str, diags: &mut Vec<Diagnostic>) {
    if grad.keys.is_empty() {
        push_diag(
            diags,
            &codes::VFX_BAD_CURVE,
            "color gradient must contain at least one keyframe",
            label,
            span,
        );
        return;
    }
    let mut prev_t = -1.0f32;
    for (i, k) in grad.keys.iter().enumerate() {
        let kspan = format!("{span}.keys[{i}]");
        check_finite(k.t, label, &format!("{kspan}.t"), diags);
        if k.t.is_finite() {
            if !(0.0..=1.0).contains(&k.t) {
                push_diag(
                    diags,
                    &codes::VFX_BAD_CURVE,
                    format!("gradient key[{i}].t ({}) must be in [0, 1]", k.t),
                    label,
                    &format!("{kspan}.t"),
                );
            } else if k.t < prev_t {
                push_diag(
                    diags,
                    &codes::VFX_BAD_CURVE,
                    format!(
                        "gradient key[{i}].t ({}) is out of order after {prev_t}",
                        k.t
                    ),
                    label,
                    &format!("{kspan}.t"),
                );
            }
            prev_t = k.t;
        }
        validate_rgba(k.rgba, label, &format!("{kspan}.rgba"), diags);
    }
}

fn validate_rgba(rgba: [f32; 4], label: &str, span: &str, diags: &mut Vec<Diagnostic>) {
    for (c, &v) in rgba.iter().enumerate() {
        if !v.is_finite() {
            push_diag(
                diags,
                &codes::VFX_NON_FINITE,
                format!("color channel[{c}] is non-finite"),
                label,
                span,
            );
            return;
        }
    }
    if rgba[0] < 0.0 || rgba[1] < 0.0 || rgba[2] < 0.0 {
        push_diag(
            diags,
            &codes::VFX_BAD_CURVE,
            format!(
                "linear HDR color RGB must be >= 0, got [{}, {}, {}]",
                rgba[0], rgba[1], rgba[2]
            ),
            label,
            span,
        );
    }
    if !(0.0..=1.0).contains(&rgba[3]) {
        push_diag(
            diags,
            &codes::VFX_BAD_CURVE,
            format!("color alpha must be in [0, 1], got {}", rgba[3]),
            label,
            span,
        );
    }
}

fn validate_positive_range(
    range: ValueRange,
    label: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    check_finite(range.min, label, &format!("{span}.min"), diags);
    check_finite(range.max, label, &format!("{span}.max"), diags);
    if range.min.is_finite() && range.min <= 0.0 {
        push_diag(
            diags,
            &codes::VFX_BAD_RANGE,
            format!("range min must be > 0, got {}", range.min),
            label,
            &format!("{span}.min"),
        );
    }
    if range.min.is_finite() && range.max.is_finite() && range.max < range.min {
        push_diag(
            diags,
            &codes::VFX_BAD_RANGE,
            format!("range max ({}) must be >= min ({})", range.max, range.min),
            label,
            span,
        );
    }
}

fn check_optional_asset_ref(
    rel: Option<&str>,
    kind: &str,
    opts: &ValidateOptions,
    label: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(path_str) = rel else {
        return;
    };
    if path_str.trim().is_empty() {
        push_diag(
            diags,
            &codes::VFX_MISSING_TEXTURE,
            format!("empty {kind} path string; use null for procedural fallback"),
            label,
            span,
        );
        return;
    }
    if let Some(root) = &opts.asset_root {
        let full = root.join(path_str);
        if !full.is_file() {
            push_diag(
                diags,
                &codes::VFX_MISSING_TEXTURE,
                format!("referenced {kind} asset '{path_str}' not found under asset root"),
                label,
                span,
            );
        }
    }
}

fn check_finite(v: f32, label: &str, span: &str, diags: &mut Vec<Diagnostic>) {
    if !v.is_finite() {
        push_diag(
            diags,
            &codes::VFX_NON_FINITE,
            format!("parameter at '{span}' is NaN or infinite"),
            label,
            span,
        );
    }
}

fn check_vec3_finite(v: [f32; 3], label: &str, span: &str, diags: &mut Vec<Diagnostic>) {
    if !v.iter().all(|x| x.is_finite()) {
        push_diag(
            diags,
            &codes::VFX_NON_FINITE,
            format!("vec3 parameter at '{span}' contains NaN or infinite values"),
            label,
            span,
        );
    }
}

fn vec3_len_sq(v: [f32; 3]) -> f32 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

fn push_diag(
    diags: &mut Vec<Diagnostic>,
    code: &aether_diag::CodeInfo,
    message: impl Into<String>,
    asset: &str,
    span: &str,
) {
    diags.push(
        Diagnostic::new(code, message)
            .with_asset(asset)
            .with_span(span),
    );
}
