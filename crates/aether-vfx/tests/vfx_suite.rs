//! Integration test suite for `aether-vfx`:
//! - All 26 AAA presets load, round-trip, validate, and match their computed budgets
//! - Seeded CPU reference simulation determinism hashes and AABB bounds
//! - Sub-emitters, collisions, ribbons, attractors, mesh-surface emitters, and gore toggle
//! - LOD distance scaling, hysteresis, culling, and platform tier budget enforcement
//! - Legacy v0 -> v1 schema upgrade path
//! - Exhaustive `AE-VFX-*` validation failure & warning cases
//! - GPU bridge layout parity and headless thumbnail generation

use aether_diag::Severity;
use aether_vfx::{
    compile_all_emitters_gpu_configs, compile_gpu_particle_config, compile_legacy_emitter,
    count_draw_calls, estimate_gpu_memory_bytes, json_schema_v1, load_from_file, load_from_str,
    load_preset_dir, simulate_asset, to_json_pretty, validate_asset, BlendMode, ColorGradient,
    ColorKey, CpuBillboardBridge, CpuStreakBridge, CurveKey, EmitterDef, EmitterShape,
    EmitterStages, EventTrigger, FlipbookLoopMode, FlipbookParams, FloatCurve,
    GpuParticleStateLayout, OffscreenBehavior, PlatformTier, RenderModule, SimConfig, SimTarget,
    SimulationSpace, SortMode, SpawnModule, SpriteAlignment, UpdateModule, ValidateOptions,
    ValueRange, VfxAsset, VfxSimulator, MAX_GPU_PARTICLES, VFX_FORMAT_VERSION, VFX_SCHEMA_ID,
};
use std::collections::BTreeSet;
use std::mem::size_of;
use std::path::PathBuf;

fn preset_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../presets/vfx")
}

fn load_preset_by_id(id: &str) -> VfxAsset {
    let path = preset_dir().join(format!("{id}.vfx.json"));
    let out = load_from_file(&path);
    assert!(out.report.ok, "load failed for {id}: {}", out.report);
    out.asset.expect("loaded asset")
}

const REQUIRED_PRESETS: &[&str] = &[
    "muzzle_flash",
    "impact_sparks_metal",
    "impact_sparks_stone",
    "impact_sparks_flesh",
    "explosion_small",
    "explosion_large",
    "smoke_plume",
    "fire",
    "torch",
    "campfire",
    "embers",
    "rain",
    "snow",
    "dust_motes",
    "fog_wisps",
    "magic_cast",
    "magic_charge",
    "magic_hit",
    "heal",
    "shield",
    "portal",
    "lightning",
    "blood_spurt",
    "water_splash",
    "footstep_dust",
    "leaves_falling",
];

#[test]
fn all_26_required_presets_load_roundtrip_and_validate() {
    let loaded = load_preset_dir(&preset_dir()).expect("read presets/vfx");
    assert!(
        loaded.len() >= 24,
        "expected at least 24 presets, found {}",
        loaded.len()
    );

    let mut seen_ids = BTreeSet::new();
    for (path, outcome) in &loaded {
        assert!(
            outcome.report.ok,
            "preset {} failed to load: {}",
            path.display(),
            outcome.report
        );
        let asset = outcome.asset.as_ref().expect("parsed asset");
        assert_eq!(asset.schema, VFX_SCHEMA_ID);
        assert_eq!(asset.version, VFX_FORMAT_VERSION);
        assert!(
            seen_ids.insert(asset.id.clone()),
            "duplicate preset id {}",
            asset.id
        );

        // Validate against declared target platform tier with zero errors.
        let report = validate_asset(
            asset,
            &ValidateOptions {
                asset_label: Some(path.to_string_lossy().into_owned()),
                asset_root: None,
                platform_tier: Some(asset.budget_estimate.target_tier),
                check_overdraw_risk: true,
            },
        );
        assert!(
            report.ok,
            "preset '{}' failed validation:\n{}",
            asset.id, report
        );

        // Verify computed GPU memory & draw calls match authored budget_estimate exactly.
        assert_eq!(
            estimate_gpu_memory_bytes(asset),
            asset.budget_estimate.gpu_memory_bytes,
            "gpu_memory_bytes drift on '{}'",
            asset.id
        );
        assert_eq!(
            count_draw_calls(asset),
            asset.budget_estimate.draw_calls,
            "draw_calls drift on '{}'",
            asset.id
        );

        // Canonical JSON round-trip.
        let encoded = to_json_pretty(asset).expect("serialize preset");
        let reparsed = load_from_str(&encoded, Some(&asset.id));
        assert!(reparsed.report.ok);
        assert_eq!(reparsed.asset.as_ref(), Some(asset));
    }

    for &required in REQUIRED_PRESETS {
        assert!(
            seen_ids.contains(required),
            "missing required preset '{required}'"
        );
    }

    // Verify blood_spurt gore toggleability and fallback link.
    let blood = load_preset_by_id("blood_spurt");
    assert!(blood.content_flags.gore);
    assert!(blood.content_flags.toggleable);
    let fallback = blood
        .content_flags
        .fallback_preset
        .as_deref()
        .expect("blood_spurt fallback preset");
    assert!(seen_ids.contains(fallback));
}

#[test]
fn every_preset_simulates_deterministically_with_stable_hash_and_bounds() {
    let loaded = load_preset_dir(&preset_dir()).expect("read presets/vfx");
    for (path, outcome) in loaded {
        let asset = outcome.asset.expect("loaded");
        let sim_frames = ((asset.duration_sec * 60.0).ceil() as u32).clamp(45, 180);

        let run_a = simulate_asset(&asset, sim_frames);
        let run_b = simulate_asset(&asset, sim_frames);

        assert_eq!(
            run_a.determinism_hash,
            run_b.determinism_hash,
            "non-deterministic hash for {}",
            path.display()
        );
        assert_eq!(run_a.peak_particles, run_b.peak_particles);
        assert_eq!(run_a.overall_bounds_min, run_b.overall_bounds_min);
        assert_eq!(run_a.overall_bounds_max, run_b.overall_bounds_max);
        assert!(
            run_a.peak_particles > 0,
            "preset '{}' produced zero live particles",
            asset.id
        );
        assert!(
            run_a.peak_particles <= asset.lod.max_particles_total,
            "preset '{}' exceeded lod.max_particles_total ({} > {})",
            asset.id,
            run_a.peak_particles,
            asset.lod.max_particles_total
        );
        let bmin = run_a.overall_bounds_min.expect("non-empty min bounds");
        let bmax = run_a.overall_bounds_max.expect("non-empty max bounds");
        for axis in 0..3 {
            assert!(bmin[axis].is_finite() && bmax[axis].is_finite());
            assert!(bmin[axis] <= bmax[axis]);
        }
    }

    // Changing seed must change determinism hash.
    let mut campfire = load_preset_by_id("campfire");
    let h1 = simulate_asset(&campfire, 60).determinism_hash;
    campfire.seed ^= 0xDEAD_BEEF_CAFE_BABEu64;
    let h2 = simulate_asset(&campfire, 60).determinism_hash;
    assert_ne!(
        h1, h2,
        "different seeds must yield distinct simulation hashes"
    );
}

#[test]
fn sub_emitters_collisions_ribbons_attractor_and_mesh_surface_execute() {
    // 1. Rain: depth-buffer fallback floor collision triggers splash_rings sub-emitter.
    let rain = load_preset_by_id("rain");
    let rain_sum = simulate_asset(&rain, 90);
    let total_collisions: u32 = rain_sum.frames.iter().map(|f| f.collisions).sum();
    let total_events: u32 = rain_sum.frames.iter().map(|f| f.events_emitted).sum();
    let splash_peak = rain_sum
        .frames
        .iter()
        .map(|f| f.per_emitter_alive[1])
        .max()
        .unwrap_or(0);
    assert!(
        total_collisions > 0,
        "rain should register floor collisions"
    );
    assert!(
        total_events > 0,
        "rain collisions should emit rain_impact events"
    );
    assert!(
        splash_peak > 0,
        "rain splash_rings sub-emitter should spawn particles"
    );

    // 2. Impact sparks metal: plane collision bounces & triggers bounce_micro_sparks.
    let metal = load_preset_by_id("impact_sparks_metal");
    let metal_sum = simulate_asset(&metal, 60);
    assert!(metal_sum.frames.iter().any(|f| f.collisions > 0));
    assert!(metal_sum.frames.iter().any(|f| f.per_emitter_alive[2] > 0));

    // 3. Large explosion: debris emits debris_impact -> debris_smoke_puffs spawns.
    let boom = load_preset_by_id("explosion_large");
    let boom_sum = simulate_asset(&boom, 120);
    assert!(boom_sum.frames.iter().any(|f| f.events_emitted > 0));
    assert!(boom_sum.frames.iter().any(|f| f.per_emitter_alive[4] > 0));

    // 4. Portal & Lightning: ribbon renderers emit streak segments.
    let portal = load_preset_by_id("portal");
    let mut portal_sim = VfxSimulator::new(portal, SimConfig::default());
    portal_sim.run_frames(45);
    assert!(
        !portal_sim.snapshot_streaks().is_empty(),
        "portal ribbons should generate streak segments"
    );

    // 5. Magic charge: attractor pulls inward and consumes particles via kill_radius.
    let charge = load_preset_by_id("magic_charge");
    let charge_sum = simulate_asset(&charge, 90);
    assert!(charge_sum.frames.iter().any(|f| f.killed_this_frame > 0));

    // 6. Shield: mesh_surface emitter populates particles around origin [0, 1, 0].
    let shield = load_preset_by_id("shield");
    let shield_sum = simulate_asset(&shield, 60);
    assert!(shield_sum.peak_particles >= 40);
}

#[test]
fn blood_spurt_honors_gore_toggle() {
    let blood = load_preset_by_id("blood_spurt");

    let mut on_sim = VfxSimulator::new(
        blood.clone(),
        SimConfig {
            gore_enabled: true,
            ..SimConfig::default()
        },
    );
    let on_sum = on_sim.run_frames(60);
    assert!(!on_sum.gore_suppressed);
    assert!(on_sum.peak_particles > 0);

    let mut off_sim = VfxSimulator::new(
        blood,
        SimConfig {
            gore_enabled: false,
            ..SimConfig::default()
        },
    );
    let off_sum = off_sim.run_frames(60);
    assert!(off_sum.gore_suppressed);
    assert_eq!(off_sum.peak_particles, 0);
    assert_eq!(off_sum.total_spawned, 0);
}

#[test]
fn lod_distance_scaling_hysteresis_culling_and_platform_scale() {
    let campfire = load_preset_by_id("campfire");

    // LOD 0 (close) vs LOD 2 (far) spawn scaling
    let mut near_sim = VfxSimulator::new(
        campfire.clone(),
        SimConfig {
            camera_distance_m: 10.0,
            ..SimConfig::default()
        },
    );
    let near = near_sim.run_frames(60);
    assert_eq!(near.active_lod_index, Some(0));

    let mut far_sim = VfxSimulator::new(
        campfire.clone(),
        SimConfig {
            camera_distance_m: 115.0,
            ..SimConfig::default()
        },
    );
    let far = far_sim.run_frames(60);
    assert_eq!(far.active_lod_index, Some(2));
    assert!(
        far.peak_particles < near.peak_particles,
        "LOD 2 peak ({}) should be strictly smaller than LOD 0 peak ({})",
        far.peak_particles,
        near.peak_particles
    );

    // Distance culling beyond lod.culling.max_distance_m
    let mut culled_sim = VfxSimulator::new(
        campfire.clone(),
        SimConfig {
            camera_distance_m: campfire.lod.culling.max_distance_m + 50.0,
            ..SimConfig::default()
        },
    );
    let culled = culled_sim.run_frames(30);
    assert!(culled.culled);
    assert_eq!(culled.total_spawned, 0);
    assert_eq!(culled.peak_particles, 0);

    // Hysteresis: staying within LOD 0 max_distance + hysteresis keeps LOD 0.
    let lod0_max = campfire.lod.levels[0].max_distance_m;
    let lod0_hyst = campfire.lod.levels[0].hysteresis_m;
    let mut hyst_sim = VfxSimulator::new(
        campfire.clone(),
        SimConfig {
            camera_distance_m: lod0_max - 2.0,
            ..SimConfig::default()
        },
    );
    hyst_sim.step();
    assert_eq!(hyst_sim.active_lod_index(), Some(0));
    hyst_sim.set_camera_distance(lod0_max + lod0_hyst * 0.5);
    hyst_sim.step();
    assert_eq!(
        hyst_sim.active_lod_index(),
        Some(0),
        "hysteresis band should prevent LOD 0 -> 1 thrashing"
    );
    hyst_sim.set_camera_distance(lod0_max + lod0_hyst + 5.0);
    hyst_sim.step();
    assert_eq!(hyst_sim.active_lod_index(), Some(1));

    // Frustum culling with OffscreenBehavior::Cull clears particles
    let mut offscreen_asset = campfire.clone();
    offscreen_asset.lod.culling.offscreen_behavior = OffscreenBehavior::Cull;
    let mut off_sim = VfxSimulator::new(offscreen_asset, SimConfig::default());
    off_sim.step();
    assert!(off_sim.total_alive() > 0);
    off_sim.set_in_frustum(false);
    off_sim.step();
    assert_eq!(off_sim.total_alive(), 0);

    // Platform tier scaling reduces mobile spawn volume vs PC
    let mut mobile_sim = VfxSimulator::new(
        campfire.clone(),
        SimConfig {
            platform_tier: PlatformTier::Mobile,
            apply_platform_scale: true,
            ..SimConfig::default()
        },
    );
    let mut pc_sim = VfxSimulator::new(
        campfire,
        SimConfig {
            platform_tier: PlatformTier::Pc,
            apply_platform_scale: true,
            ..SimConfig::default()
        },
    );
    let m_sum = mobile_sim.run_frames(60);
    let p_sum = pc_sim.run_frames(60);
    assert!(m_sum.total_spawned < p_sum.total_spawned);
}

#[test]
fn budget_validation_enforces_platform_tier_and_system_caps() {
    // Console-tier rain (max 4096) exceeds Mobile tier cap (2048).
    let rain = load_preset_by_id("rain");
    let mobile_rep = validate_asset(
        &rain,
        &ValidateOptions {
            platform_tier: Some(PlatformTier::Mobile),
            ..ValidateOptions::default()
        },
    );
    assert!(!mobile_rep.ok);
    assert!(mobile_rep
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-VFX-0202"));

    // Same rain passes Console and PC tiers.
    let console_rep = validate_asset(
        &rain,
        &ValidateOptions {
            platform_tier: Some(PlatformTier::Console),
            ..ValidateOptions::default()
        },
    );
    assert!(console_rep.ok);

    // Emitter max_particles exceeding system max_particles_total -> AE-VFX-0202
    let mut bad_cap = load_preset_by_id("torch");
    bad_cap.emitters[0].max_particles = bad_cap.lod.max_particles_total + 100;
    let rep = validate_asset(&bad_cap, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0202"));

    // Overdraw exceeding tier cap -> AE-VFX-0202
    let mut bad_od = load_preset_by_id("torch");
    bad_od.budget_estimate.estimated_overdraw_layers = 9.5; // > Mobile 4.0
    let rep_od = validate_asset(&bad_od, &ValidateOptions::default());
    assert!(!rep_od.ok);
    assert!(rep_od.diagnostics.iter().any(|d| d.code == "AE-VFX-0202"));
}

#[test]
fn validation_failure_cases_and_missing_texture_warnings() {
    // 1. Malformed JSON -> AE-VFX-0001
    let bad_json = load_from_str("{ not valid json", Some("broken.vfx.json"));
    assert!(bad_json.asset.is_none());
    assert!(!bad_json.report.ok);
    assert_eq!(bad_json.report.diagnostics[0].code, "AE-VFX-0001");

    // 2. Future schema version -> AE-VFX-0003
    let future = load_from_str(
        r#"{"schema":"aether.vfx.v99","version":99}"#,
        Some("future.vfx.json"),
    );
    assert!(future.asset.is_none());
    assert!(!future.report.ok);
    assert_eq!(future.report.diagnostics[0].code, "AE-VFX-0003");

    // 3. NaN & Infinity -> AE-VFX-0101
    let mut nan_asset = load_preset_by_id("dust_motes");
    nan_asset.duration_sec = f32::NAN;
    nan_asset.emitters[0].origin = [f32::INFINITY, 0.0, 0.0];
    let rep = validate_asset(&nan_asset, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.code == "AE-VFX-0101")
            .count()
            >= 2
    );

    // 4. Bad curves & gradients (empty, unsorted, out-of-range t, negative value, bad alpha) -> AE-VFX-0102
    let mut bad_curve = load_preset_by_id("fire");
    bad_curve.emitters[0]
        .stages
        .update
        .push(UpdateModule::SizeOverLife {
            curve: FloatCurve {
                keys: vec![
                    CurveKey { t: 0.7, value: 1.0 },
                    CurveKey {
                        t: 0.2,
                        value: -0.5,
                    },
                    CurveKey { t: 1.5, value: 0.5 },
                ],
                interpolation: Default::default(),
            },
        });
    bad_curve.emitters[0]
        .stages
        .update
        .push(UpdateModule::ColorOverLife {
            gradient: ColorGradient {
                keys: vec![ColorKey {
                    t: 0.0,
                    rgba: [-1.0, 0.5, 0.5, 1.5],
                }],
            },
        });
    let rep = validate_asset(&bad_curve, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.code == "AE-VFX-0102")
            .count()
            >= 4
    );

    // 5. Bad ranges & shapes -> AE-VFX-0103, AE-VFX-0104
    let mut bad_shape = load_preset_by_id("torch");
    bad_shape.emitters[0].lifetime = ValueRange::new(2.0, 0.5);
    bad_shape.emitters[0].shape = EmitterShape::Cone {
        angle_deg: 120.0,
        radius: -1.0,
        length: 0.0,
        surface_only: false,
    };
    let rep = validate_asset(&bad_shape, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0103"));
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0104"));

    // 6. Unbounded spawn (cycles == 0, zero max_particles, > MAX_GPU_PARTICLES, negative rate) -> AE-VFX-0201
    let mut unbounded = load_preset_by_id("muzzle_flash");
    unbounded.emitters[0].max_particles = 0;
    unbounded.emitters[1].stages.spawn.push(SpawnModule::Burst {
        time_sec: 0.0,
        count: 10,
        count_max: None,
        cycles: 0, // unbounded repeat!
        interval_sec: 0.1,
        probability: 1.0,
    });
    unbounded.emitters[2].stages.spawn.push(SpawnModule::Rate {
        rate_per_sec: -50.0,
    });
    unbounded.lod.max_particles_total = MAX_GPU_PARTICLES + 1;
    let rep = validate_asset(&unbounded, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.code == "AE-VFX-0201")
            .count()
            >= 4
    );

    // 7. Bad LOD ordering -> AE-VFX-0203
    let mut bad_lod = load_preset_by_id("campfire");
    bad_lod.lod.levels[1].max_distance_m = bad_lod.lod.levels[0].max_distance_m * 0.5;
    bad_lod.lod.levels[1].hysteresis_m = -2.0;
    let rep = validate_asset(&bad_lod, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.code == "AE-VFX-0203")
            .count()
            >= 2
    );

    // 8. Sub-emitter unknown event & cyclic event chain -> AE-VFX-0204
    let mut cyclic = load_preset_by_id("impact_sparks_metal");
    cyclic.emitters[0].stages.spawn.push(SpawnModule::OnEvent {
        event_name: "missing_evt".into(),
        count: 1,
        inherit_position: true,
        inherit_velocity_scale: 0.0,
    });
    // Make bounce_micro_sparks emit back to ricochet_sparks -> cycle!
    cyclic.emitters[2]
        .stages
        .update
        .push(UpdateModule::EmitEvent {
            trigger: EventTrigger::OnDeath,
            event_name: "cycle_back".into(),
            max_events_per_frame: 8,
        });
    cyclic.emitters[0].stages.spawn.push(SpawnModule::OnEvent {
        event_name: "cycle_back".into(),
        count: 1,
        inherit_position: true,
        inherit_velocity_scale: 0.0,
    });
    let rep = validate_asset(&cyclic, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.code == "AE-VFX-0204")
            .count()
            >= 2
    );

    // 9. Bad renderer (empty render stage + zero flipbook grid) -> AE-VFX-0301
    let mut bad_ren = load_preset_by_id("torch");
    bad_ren.emitters[0].stages.render.clear();
    bad_ren.emitters[1].stages.render = vec![RenderModule::Sprite {
        texture: Some("textures/vfx/smoke_puff_4x4.ktx2".into()),
        blend_mode: BlendMode::Alpha,
        alignment: SpriteAlignment::CameraFacing,
        stretch_scale: 0.0,
        soft_particles: None,
        flipbook: Some(FlipbookParams {
            cols: 0,
            rows: 4,
            fps: 12.0,
            loop_mode: FlipbookLoopMode::Loop,
            frame_blending: true,
            random_start_frame: false,
        }),
        lit: false,
        sort_mode: SortMode::None,
    }];
    let rep = validate_asset(&bad_ren, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.code == "AE-VFX-0301")
            .count()
            >= 2
    );

    // 10. Missing textures reported as WARNINGS (report.ok stays true!) -> AE-VFX-0302
    let fire = load_preset_by_id("fire");
    let tex_rep = validate_asset(
        &fire,
        &ValidateOptions {
            asset_label: Some("presets/vfx/fire.vfx.json".into()),
            asset_root: Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")),
            platform_tier: Some(PlatformTier::Mobile),
            check_overdraw_risk: true,
        },
    );
    assert!(
        tex_rep.ok,
        "missing textures must be reported as warnings, not errors: {}",
        tex_rep
    );
    assert!(tex_rep
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-VFX-0302" && d.severity == Severity::Warning));

    // 11. Overdraw risk warning (large alpha-blended sprite without soft particles) -> AE-VFX-0303
    let mut od_risk = load_preset_by_id("smoke_plume");
    if let RenderModule::Sprite {
        ref mut blend_mode,
        ref mut soft_particles,
        ..
    } = od_risk.emitters[0].stages.render[0]
    {
        *blend_mode = BlendMode::Alpha;
        *soft_particles = None;
    }
    let od_rep = validate_asset(&od_risk, &ValidateOptions::default());
    assert!(od_rep.ok);
    assert!(od_rep
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-VFX-0303" && d.severity == Severity::Warning));

    // 12. Empty system & duplicate emitter IDs -> AE-VFX-0401
    let mut empty_sys = load_preset_by_id("dust_motes");
    empty_sys.emitters.clear();
    let rep_empty = validate_asset(&empty_sys, &ValidateOptions::default());
    assert!(!rep_empty.ok);
    assert!(rep_empty
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-VFX-0401"));

    let mut dup_em = load_preset_by_id("dust_motes");
    let clone_em: EmitterDef = dup_em.emitters[0].clone();
    dup_em.emitters.push(clone_em);
    let rep_dup = validate_asset(&dup_em, &ValidateOptions::default());
    assert!(!rep_dup.ok);
    assert!(rep_dup.diagnostics.iter().any(|d| d.code == "AE-VFX-0401"));
}

#[test]
fn legacy_v0_schema_upgrades_cleanly_and_simulates() {
    let legacy_json = r#"{
        "schema": "aether.vfx.v0",
        "version": 0,
        "name": "Legacy Brazier Sparks",
        "seed": 4242,
        "duration_sec": 2.0,
        "looping": true,
        "emitters": [
            {
                "name": "Brazier Embers",
                "max_particles": 256,
                "lifetime_sec": 1.6,
                "origin": [0.0, 0.5, 0.0],
                "shape": { "kind": "cone", "angle_deg": 24.0, "radius": 0.3 },
                "renderer": "sprite",
                "modules": [
                    { "type": "spawn_rate", "rate": 60.0 },
                    { "type": "initial_velocity", "min": [-0.3, 1.0, -0.3], "max": [0.3, 2.2, 0.3] },
                    { "type": "gravity", "y": 0.6 },
                    { "type": "curl_noise", "strength": 1.8, "frequency": 1.2 },
                    { "type": "plane_collision", "y": 0.0, "restitution": 0.4 },
                    { "type": "size_over_life", "keys": [{ "t": 0.0, "value": 1.0 }, { "t": 1.0, "value": 0.2 }] },
                    { "type": "color_over_life", "keys": [
                        { "t": 0.0, "rgba": [8.0, 3.0, 0.4, 1.0] },
                        { "t": 1.0, "rgba": [1.0, 0.1, 0.02, 0.0] }
                    ]}
                ]
            }
        ]
    }"#;

    let out = load_from_str(legacy_json, Some("legacy_brazier.vfx.json"));
    assert!(out.report.ok);
    assert!(out
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-VFX-0002" && d.severity == Severity::Info));

    let asset = out.asset.expect("upgraded v1 asset");
    assert_eq!(asset.schema, VFX_SCHEMA_ID);
    assert_eq!(asset.version, VFX_FORMAT_VERSION);
    assert_eq!(asset.upgrade_path.authored_version, 0);
    assert_eq!(
        asset.upgrade_path.migrations_applied,
        vec!["v0_to_v1_staged_modules"]
    );
    assert_eq!(asset.id, "legacy_brazier_sparks");
    assert!(!asset.emitters[0].stages.spawn.is_empty());
    assert!(!asset.emitters[0].stages.update.is_empty());
    assert!(!asset.emitters[0].stages.render.is_empty());

    let val = validate_asset(&asset, &ValidateOptions::default());
    assert!(val.ok, "upgraded asset should validate cleanly: {val}");

    let sim = simulate_asset(&asset, 60);
    assert!(sim.peak_particles > 10);
}

#[test]
fn gpu_bridge_layouts_luts_thumbnails_and_schema_work() {
    // Exact binary layout parity with aether-render::particles & gpu_particles.wgsl
    assert_eq!(size_of::<CpuBillboardBridge>(), 32);
    assert_eq!(size_of::<CpuStreakBridge>(), 48);
    assert_eq!(size_of::<GpuParticleStateLayout>(), 32);

    // Bridge compiles cleanly across all 26 presets
    let loaded = load_preset_dir(&preset_dir()).expect("load presets");
    for (_, outcome) in loaded {
        let asset = outcome.asset.unwrap();
        let gpu_cfg = compile_gpu_particle_config(&asset);
        assert!(gpu_cfg.count >= 1 && gpu_cfg.count <= MAX_GPU_PARTICLES);
        assert!(gpu_cfg.size > 0.0 && gpu_cfg.size.is_finite());

        let all = compile_all_emitters_gpu_configs(&asset);
        assert_eq!(
            all.len(),
            asset.emitters.iter().filter(|e| e.enabled).count()
        );

        let legacy = compile_legacy_emitter(&asset.emitters[0]);
        assert!(legacy.lifetime_min > 0.0 && legacy.lifetime_max >= legacy.lifetime_min);
    }

    // GPU LUT baking
    let curve = FloatCurve::linear(&[(0.0, 0.2), (1.0, 1.0)]);
    let lut = curve.bake_lut(16);
    assert_eq!(lut.len(), 16);
    assert!((lut[0] - 0.2).abs() < 1e-5);
    assert!((lut[15] - 1.0).abs() < 1e-5);

    let grad =
        ColorGradient::from_stops(&[(0.0, [4.0, 1.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 0.0, 0.0])]);
    let clut = grad.bake_lut(8);
    assert_eq!(clut.len(), 8);
    assert!((clut[0][0] - 4.0).abs() < 1e-5);

    // Deterministic software thumbnails for previewing presets without a GPU
    let fire = load_preset_by_id("fire");
    let mut sim_a = VfxSimulator::new(fire.clone(), SimConfig::default());
    sim_a.run_frames(30);
    let thumb_a = sim_a.render_thumbnail(64, 64);

    let mut sim_b = VfxSimulator::new(fire, SimConfig::default());
    sim_b.run_frames(30);
    let thumb_b = sim_b.render_thumbnail(64, 64);

    assert_eq!(thumb_a.rgba8.len(), 64 * 64 * 4);
    assert!(
        thumb_a.non_empty_pixels > 20,
        "thumbnail should render visible pixels"
    );
    assert_eq!(thumb_a.pixel_hash, thumb_b.pixel_hash);

    // Billboards & GPU state snapshots
    assert!(!sim_a.snapshot_billboards().is_empty());
    assert!(!sim_a.snapshot_gpu_states().is_empty());

    // Embedded JSON Schema matches docs/vfx/vfx.schema.json
    let schema = json_schema_v1();
    assert_eq!(schema["properties"]["schema"]["const"], VFX_SCHEMA_ID);
    assert_eq!(schema["properties"]["version"]["const"], VFX_FORMAT_VERSION);
}

#[test]
fn non_toggleable_gore_is_rejected() {
    let mut bad_gore = load_preset_by_id("blood_spurt");
    bad_gore.content_flags.toggleable = false;
    let rep = validate_asset(&bad_gore, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0103"));
}

#[test]
fn empty_stages_emitter_constructed_in_code_triggers_expected_errors() {
    let mut asset = load_preset_by_id("dust_motes");
    asset.emitters.push(EmitterDef {
        id: "broken_empty".into(),
        enabled: true,
        seed_offset: 0,
        sim_target: SimTarget::Auto,
        max_particles: 16,
        space: SimulationSpace::World,
        origin: [0.0; 3],
        lifetime: ValueRange::new(0.5, 1.0),
        shape: EmitterShape::Point,
        stages: EmitterStages::default(),
    });
    let rep = validate_asset(&asset, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0201"));
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0301"));
}

#[test]
fn curve_interpolation_modes_and_extra_validation_edge_cases() {
    use aether_vfx::{CurveInterpolation, InitModule};

    // Curve interpolation modes: Step & SmoothStep
    let step_curve = FloatCurve {
        keys: vec![
            CurveKey { t: 0.0, value: 0.0 },
            CurveKey {
                t: 1.0,
                value: 10.0,
            },
        ],
        interpolation: CurveInterpolation::Step,
    };
    assert!((step_curve.sample(0.5) - 0.0).abs() < 1e-6);
    assert!((step_curve.sample(1.0) - 10.0).abs() < 1e-6);

    let smooth = FloatCurve {
        keys: vec![
            CurveKey { t: 0.0, value: 0.0 },
            CurveKey { t: 1.0, value: 1.0 },
        ],
        interpolation: CurveInterpolation::SmoothStep,
    };
    assert!((smooth.sample(0.5) - 0.5).abs() < 1e-6);
    assert!(smooth.sample(0.25) < 0.25); // smoothstep S-curve inflection

    // Zero-norm vortex axis, zero-norm plane collision normal, bad depth thickness, bad init mass/age
    let mut edge = load_preset_by_id("dust_motes");
    edge.emitters[0].stages.init.push(InitModule::Mass {
        min: -1.0,
        max: 1.0,
    });
    edge.emitters[0].stages.init.push(InitModule::InitialAge {
        min_normalized: 0.5,
        max_normalized: 1.0, // must be < 1.0
    });
    edge.emitters[0].stages.update.push(UpdateModule::Vortex {
        origin: [0.0; 3],
        axis: [0.0, 0.0, 0.0],
        tangential_strength: 2.0,
        pull_strength: 0.0,
        radius: 0.0,
    });
    edge.emitters[0]
        .stages
        .update
        .push(UpdateModule::PlaneCollision {
            point: [0.0; 3],
            normal: [0.0; 3],
            restitution: 1.5,
            friction: -0.1,
            kill_on_hit: false,
            emit_event: None,
        });
    edge.emitters[0]
        .stages
        .update
        .push(UpdateModule::DepthBufferCollision {
            thickness_m: 0.0,
            restitution: 0.5,
            friction: 0.2,
            kill_on_hit: false,
            fallback_floor_y: Some(0.0),
            emit_event: None,
        });
    edge.emitters[0].stages.render.push(RenderModule::Ribbon {
        texture: None,
        blend_mode: BlendMode::Additive,
        width: 0.0,
        width_over_trail: None,
        max_segments: 1,
        min_segment_distance: 0.0,
        uv_tiling: 0.0,
        tessellation: 12,
        soft_particles: None,
        face_camera: true,
    });
    edge.emitters[0]
        .stages
        .render
        .push(RenderModule::PointLight {
            color_scale: -1.0,
            radius: 0.0,
            max_lights: 0,
        });

    let rep = validate_asset(&edge, &ValidateOptions::default());
    assert!(!rep.ok);
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0103"));
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0104"));
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-VFX-0301"));
}
