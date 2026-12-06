//! Versioned JSON loading, canonical serialization, and `v0 -> v1` schema migration.

use crate::model::{
    count_draw_calls, estimate_gpu_memory_bytes, BlendMode, BoundsRule, BudgetEstimate,
    ColorGradient, ColorKey, ContentFlags, CullingPolicy, CurveKey, DeterminismMode, EmitterDef,
    EmitterShape, EmitterStages, FlipbookLoopMode, FlipbookParams, FloatCurve, InitModule,
    LodBudgetConfig, LodLevel, OffscreenBehavior, PlatformTier, RenderModule, SimTarget,
    SimulationSpace, SortMode, SpawnModule, SpriteAlignment, UpdateModule, UpgradePath, ValueRange,
    VelocityMode, VfxAsset, VfxCategory, VFX_FORMAT_VERSION, VFX_LEGACY_SCHEMA_V0, VFX_SCHEMA_ID,
};
use aether_diag::{codes, Diagnostic, Report};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

/// Result of loading (and optionally migrating) a VFX JSON document.
#[derive(Clone, Debug)]
pub struct LoadOutcome {
    /// Parsed and upgraded [`VfxAsset`], or `None` when loading failed with an error.
    pub asset: Option<VfxAsset>,
    /// Diagnostics emitted during parse/upgrade (e.g. `AE-VFX-0001`, `AE-VFX-0002`, `AE-VFX-0003`).
    pub report: Report,
}

/// Parse a VFX JSON document from `json`, automatically upgrading `v0` payloads to `v1`.
pub fn load_from_str(json: &str, asset_label: Option<&str>) -> LoadOutcome {
    let label = asset_label.unwrap_or("<memory>");
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(err) => {
            let diag = Diagnostic::new(&codes::VFX_PARSE, format!("invalid VFX JSON: {err}"))
                .with_asset(label);
            return LoadOutcome {
                asset: None,
                report: Report::single(diag),
            };
        }
    };

    let Some(obj) = value.as_object() else {
        let diag = Diagnostic::new(&codes::VFX_PARSE, "VFX document root must be a JSON object")
            .with_asset(label);
        return LoadOutcome {
            asset: None,
            report: Report::single(diag),
        };
    };

    let schema_str = obj.get("schema").and_then(|v| v.as_str());
    let version = obj
        .get("version")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    match (version, schema_str) {
        (Some(v), _) if v > VFX_FORMAT_VERSION => {
            let diag = Diagnostic::new(
                &codes::VFX_UNSUPPORTED_VERSION,
                format!(
                    "VFX format version {v} is newer than supported version {VFX_FORMAT_VERSION}"
                ),
            )
            .with_asset(label)
            .with_span("version");
            LoadOutcome {
                asset: None,
                report: Report::single(diag),
            }
        }
        (Some(0), _) | (None, Some(VFX_LEGACY_SCHEMA_V0)) => upgrade_v0_document(value, label),
        (Some(VFX_FORMAT_VERSION), Some(s)) if s != VFX_SCHEMA_ID => {
            let diag = Diagnostic::new(
                &codes::VFX_PARSE,
                format!("expected schema '{VFX_SCHEMA_ID}', found '{s}'"),
            )
            .with_asset(label)
            .with_span("schema");
            LoadOutcome {
                asset: None,
                report: Report::single(diag),
            }
        }
        (Some(VFX_FORMAT_VERSION), Some(_)) => match serde_json::from_value::<VfxAsset>(value) {
            Ok(asset) => LoadOutcome {
                asset: Some(asset),
                report: Report::empty(),
            },
            Err(err) => {
                let diag = Diagnostic::new(
                    &codes::VFX_PARSE,
                    format!("failed to decode aether.vfx.v1 asset: {err}"),
                )
                .with_asset(label);
                LoadOutcome {
                    asset: None,
                    report: Report::single(diag),
                }
            }
        },
        _ => {
            let diag = Diagnostic::new(
                &codes::VFX_PARSE,
                "missing or invalid 'schema' / 'version' header in VFX asset",
            )
            .with_asset(label);
            LoadOutcome {
                asset: None,
                report: Report::single(diag),
            }
        }
    }
}

/// Load a VFX asset file from disk.
pub fn load_from_file(path: &Path) -> LoadOutcome {
    let label = path.to_string_lossy();
    match fs::read_to_string(path) {
        Ok(text) => load_from_str(&text, Some(&label)),
        Err(err) => {
            let diag = Diagnostic::new(&codes::VFX_PARSE, format!("could not read file: {err}"))
                .with_asset(label.as_ref());
            LoadOutcome {
                asset: None,
                report: Report::single(diag),
            }
        }
    }
}

/// Serialize a [`VfxAsset`] to pretty-printed canonical JSON with a trailing newline.
pub fn to_json_pretty(asset: &VfxAsset) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string_pretty(asset)?;
    text.push('\n');
    Ok(text)
}

/// Serialize a [`VfxAsset`] to compact single-line JSON.
pub fn to_json_compact(asset: &VfxAsset) -> Result<String, serde_json::Error> {
    serde_json::to_string(asset)
}

/// Write a [`VfxAsset`] to `path` as canonical pretty JSON.
pub fn save_to_file(asset: &VfxAsset, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = to_json_pretty(asset).map_err(std::io::Error::other)?;
    fs::write(path, json)
}

/// Discover and load every `*.vfx.json` preset in `dir`, sorted deterministically by filename.
pub fn load_preset_dir(dir: &Path) -> std::io::Result<Vec<(PathBuf, LoadOutcome)>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".vfx.json"))
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths
        .into_iter()
        .map(|p| {
            let out = load_from_file(&p);
            (p, out)
        })
        .collect())
}

// ---- Legacy v0 (flat Niagara-style module list) automatic upgrade path ----

#[derive(Deserialize)]
struct LegacyV0Doc {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    seed: Option<u64>,
    #[serde(default)]
    duration_sec: Option<f32>,
    #[serde(default)]
    looping: Option<bool>,
    emitters: Vec<LegacyV0Emitter>,
}

#[derive(Deserialize)]
struct LegacyV0Emitter {
    name: String,
    max_particles: u32,
    lifetime_sec: f32,
    #[serde(default)]
    origin: [f32; 3],
    #[serde(default)]
    shape: Option<EmitterShape>,
    #[serde(default)]
    renderer: Option<String>,
    #[serde(default)]
    modules: Vec<LegacyV0Module>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum LegacyV0Module {
    SpawnRate { rate: f32 },
    SpawnBurst { count: u32, time: f32 },
    InitialVelocity { min: [f32; 3], max: [f32; 3] },
    Gravity { y: f32 },
    CurlNoise { strength: f32, frequency: f32 },
    Vortex { axis: [f32; 3], strength: f32 },
    PointAttractor { target: [f32; 3], strength: f32 },
    Drag { coefficient: f32 },
    Wind { velocity: [f32; 3] },
    PlaneCollision { y: f32, restitution: f32 },
    SizeOverLife { keys: Vec<CurveKey> },
    ColorOverLife { keys: Vec<ColorKey> },
    SubUvFlipbook { cols: u32, rows: u32, fps: f32 },
}

fn upgrade_v0_document(value: serde_json::Value, label: &str) -> LoadOutcome {
    let legacy: LegacyV0Doc = match serde_json::from_value(value) {
        Ok(d) => d,
        Err(err) => {
            let diag = Diagnostic::new(
                &codes::VFX_PARSE,
                format!("failed to decode legacy v0 VFX document: {err}"),
            )
            .with_asset(label);
            return LoadOutcome {
                asset: None,
                report: Report::single(diag),
            };
        }
    };

    let id = legacy.id.unwrap_or_else(|| slugify(&legacy.name));
    let mut emitters = Vec::with_capacity(legacy.emitters.len());
    let mut total_max: u32 = 0;

    for (idx, em) in legacy.emitters.into_iter().enumerate() {
        let mut stages = EmitterStages::default();
        let mut flipbook: Option<FlipbookParams> = None;

        for m in em.modules {
            match m {
                LegacyV0Module::SpawnRate { rate } => {
                    stages.spawn.push(SpawnModule::Rate { rate_per_sec: rate });
                }
                LegacyV0Module::SpawnBurst { count, time } => {
                    stages.spawn.push(SpawnModule::Burst {
                        time_sec: time,
                        count,
                        count_max: None,
                        cycles: 1,
                        interval_sec: 0.0,
                        probability: 1.0,
                    });
                }
                LegacyV0Module::InitialVelocity { min, max } => {
                    stages.init.push(InitModule::InitialVelocity {
                        mode: VelocityMode::Range { min, max },
                    });
                }
                LegacyV0Module::Gravity { y } => {
                    stages.update.push(UpdateModule::Gravity {
                        acceleration: [0.0, y, 0.0],
                    });
                }
                LegacyV0Module::CurlNoise {
                    strength,
                    frequency,
                } => {
                    stages.update.push(UpdateModule::CurlNoise {
                        strength,
                        frequency,
                        scroll_speed: 0.5,
                        octaves: 1,
                    });
                }
                LegacyV0Module::Vortex { axis, strength } => {
                    stages.update.push(UpdateModule::Vortex {
                        origin: em.origin,
                        axis,
                        tangential_strength: strength,
                        pull_strength: 0.0,
                        radius: 4.0,
                    });
                }
                LegacyV0Module::PointAttractor { target, strength } => {
                    stages.update.push(UpdateModule::Attractor {
                        target,
                        strength,
                        radius: 6.0,
                        falloff_exponent: 1.0,
                        kill_radius: 0.0,
                    });
                }
                LegacyV0Module::Drag { coefficient } => {
                    stages.update.push(UpdateModule::Drag { coefficient });
                }
                LegacyV0Module::Wind { velocity } => {
                    stages.update.push(UpdateModule::Wind {
                        velocity,
                        gust_strength: 0.0,
                        gust_frequency: 0.0,
                    });
                }
                LegacyV0Module::PlaneCollision { y, restitution } => {
                    stages.update.push(UpdateModule::PlaneCollision {
                        point: [0.0, y, 0.0],
                        normal: [0.0, 1.0, 0.0],
                        restitution,
                        friction: 0.2,
                        kill_on_hit: false,
                        emit_event: None,
                    });
                }
                LegacyV0Module::SizeOverLife { keys } => {
                    stages.update.push(UpdateModule::SizeOverLife {
                        curve: FloatCurve {
                            keys,
                            interpolation: Default::default(),
                        },
                    });
                }
                LegacyV0Module::ColorOverLife { keys } => {
                    stages.update.push(UpdateModule::ColorOverLife {
                        gradient: ColorGradient { keys },
                    });
                }
                LegacyV0Module::SubUvFlipbook { cols, rows, fps } => {
                    flipbook = Some(FlipbookParams {
                        cols,
                        rows,
                        fps,
                        loop_mode: FlipbookLoopMode::Loop,
                        frame_blending: true,
                        random_start_frame: false,
                    });
                }
            }
        }

        if stages.init.is_empty() {
            stages.init.push(InitModule::InitialSize {
                min: 0.05,
                max: 0.08,
                non_uniform_scale: None,
            });
        }

        let render = match em.renderer.as_deref() {
            Some("ribbon_trail") => RenderModule::Ribbon {
                texture: None,
                blend_mode: BlendMode::Additive,
                width: 0.06,
                width_over_trail: None,
                max_segments: 16,
                min_segment_distance: 0.05,
                uv_tiling: 1.0,
                tessellation: 1,
                soft_particles: None,
                face_camera: true,
            },
            Some("point_light") => RenderModule::PointLight {
                color_scale: 1.0,
                radius: 4.0,
                max_lights: 4,
            },
            _ => RenderModule::Sprite {
                texture: None,
                blend_mode: BlendMode::Additive,
                alignment: SpriteAlignment::CameraFacing,
                stretch_scale: 0.0,
                soft_particles: None,
                flipbook,
                lit: false,
                sort_mode: SortMode::None,
            },
        };
        stages.render.push(render);

        total_max = total_max.saturating_add(em.max_particles);
        emitters.push(EmitterDef {
            id: slugify(&em.name),
            enabled: true,
            seed_offset: (idx as u32).wrapping_mul(0x9E37_79B9),
            sim_target: SimTarget::Auto,
            max_particles: em.max_particles,
            space: SimulationSpace::World,
            origin: em.origin,
            lifetime: ValueRange::new((em.lifetime_sec * 0.7).max(0.05), em.lifetime_sec.max(0.1)),
            shape: em.shape.unwrap_or(EmitterShape::Point),
            stages,
        });
    }

    let max_particles_total = total_max.max(1);
    let target_tier = if max_particles_total <= PlatformTier::Mobile.limits().max_particles {
        PlatformTier::Mobile
    } else if max_particles_total <= PlatformTier::Console.limits().max_particles {
        PlatformTier::Console
    } else {
        PlatformTier::Pc
    };

    let mut asset = VfxAsset {
        schema: VFX_SCHEMA_ID.to_string(),
        version: VFX_FORMAT_VERSION,
        upgrade_path: UpgradePath {
            authored_version: 0,
            min_reader_version: VFX_FORMAT_VERSION,
            migrations_applied: vec!["v0_to_v1_staged_modules".to_string()],
            source_format: Some(VFX_LEGACY_SCHEMA_V0.to_string()),
        },
        id,
        name: legacy.name,
        category: VfxCategory::Ambient,
        tags: vec!["migrated_v0".to_string()],
        content_flags: ContentFlags::default(),
        seed: legacy.seed.unwrap_or(0xA37E_0001),
        determinism: DeterminismMode::default(),
        duration_sec: legacy.duration_sec.unwrap_or(2.0),
        looping: legacy.looping.unwrap_or(true),
        warmup_sec: 0.0,
        space: SimulationSpace::World,
        bounds: BoundsRule::default(),
        lod: LodBudgetConfig {
            max_particles_total,
            culling: CullingPolicy {
                max_distance_m: 120.0,
                frustum_cull: true,
                occlusion_cull: true,
                offscreen_behavior: OffscreenBehavior::Pause,
            },
            levels: vec![
                LodLevel {
                    max_distance_m: 35.0,
                    hysteresis_m: 3.0,
                    spawn_rate_scale: 1.0,
                    max_particles_scale: 1.0,
                    disable_sub_emitters: false,
                    disable_collision: false,
                    force_sprite_fallback: false,
                },
                LodLevel {
                    max_distance_m: 80.0,
                    hysteresis_m: 5.0,
                    spawn_rate_scale: 0.5,
                    max_particles_scale: 0.5,
                    disable_sub_emitters: true,
                    disable_collision: true,
                    force_sprite_fallback: true,
                },
            ],
        },
        budget_estimate: BudgetEstimate {
            peak_particles: max_particles_total,
            estimated_overdraw_layers: 2.0,
            gpu_memory_bytes: 0,
            draw_calls: 0,
            target_tier,
        },
        emitters,
    };
    asset.budget_estimate.gpu_memory_bytes = estimate_gpu_memory_bytes(&asset);
    asset.budget_estimate.draw_calls = count_draw_calls(&asset);

    let info = Diagnostic::new(
        &codes::VFX_MIGRATED,
        "upgraded legacy aether.vfx.v0 flat emitter modules to aether.vfx.v1 staged format",
    )
    .with_asset(label)
    .with_span("upgrade_path");

    LoadOutcome {
        asset: Some(asset),
        report: Report::single(info),
    }
}

fn slugify(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_sep = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep {
            out.push('_');
            prev_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "unnamed_vfx".to_string()
    } else {
        out
    }
}
