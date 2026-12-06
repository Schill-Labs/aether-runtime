//! Strict `schemars` 0.8 JSON Schema generation, MCP `aether://engine/schemas` resource,
//! deterministic runtime argument validation, and unified tool dispatch (`McpDispatcher`).

use crate::app::NativeAgentSession;
use aether_agent::{
    ObserveArgs, RunPlanArgs, SetTransformArgs, SimPauseArgs, SimStepArgs, SpawnArgs,
    UndoCheckpointArgs, NATIVE_DONE,
};
use schemars::r#gen::{SchemaGenerator, SchemaSettings};
use schemars::schema::{
    InstanceType, NumberValidation, RootSchema, Schema, SchemaObject, SingleOrVec,
};
use schemars::visit::{visit_schema_object, Visitor};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

// ============================================================================
// Strict Visitor & Schema Generator
// ============================================================================

struct StrictObjectVisitor {
    strict_empty_objects: bool,
}

impl Visitor for StrictObjectVisitor {
    fn visit_schema_object(&mut self, schema: &mut SchemaObject) {
        if let Some(obj) = &mut schema.object {
            if (!obj.properties.is_empty() || self.strict_empty_objects)
                && obj.additional_properties.is_none()
            {
                obj.additional_properties = Some(Box::new(Schema::Bool(false)));
            }
        }
        visit_schema_object(self, schema);
    }
}

fn make_generator() -> SchemaGenerator {
    let mut settings = SchemaSettings::draft07();
    settings.inline_subschemas = true;
    SchemaGenerator::new(settings)
}

fn strict_schema_for<T: JsonSchema>(strict_empty_objects: bool) -> RootSchema {
    let gen = make_generator();
    let mut root = gen.into_root_schema_for::<T>();
    let mut visitor = StrictObjectVisitor {
        strict_empty_objects,
    };
    visitor.visit_root_schema(&mut root);
    root
}

fn open_object_schema() -> RootSchema {
    let mut root = RootSchema::default();
    root.schema.instance_type = Some(SingleOrVec::Single(Box::new(InstanceType::Object)));
    let obj = root.schema.object();
    obj.additional_properties = Some(Box::new(Schema::Bool(true)));
    root
}

fn set_num_bounds(root: &mut RootSchema, prop: &str, min: Option<f64>, max: Option<f64>) {
    if let Some(obj) = &mut root.schema.object {
        if let Some(Schema::Object(so)) = obj.properties.get_mut(prop) {
            let num = so.number.get_or_insert_with(|| Box::new(NumberValidation::default()));
            if let Some(lo) = min {
                num.minimum = Some(lo);
            }
            if let Some(hi) = max {
                num.maximum = Some(hi);
            }
        }
    }
}

// ============================================================================
// Typed Argument Structs (`serde` + `schemars::JsonSchema`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct EmptyArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ToneMapArg {
    Aces,
    AcesFilmic,
    Filmic,
    Agx,
    AgxFilmic,
    Reinhard,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct LightConfigArg {
    direction: Option<[f32; 3]>,
    color: Option<[f32; 3]>,
    intensity: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct CameraOverrideArg {
    eye: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    up: Option<[f32; 3]>,
    fovy_deg: Option<f32>,
    znear: Option<f32>,
    zfar: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeRenderConfigArgs {
    taa: Option<bool>,
    skylight_samples: Option<u32>,
    reflection_samples: Option<u32>,
    rt_gi: Option<bool>,
    tone_map: Option<ToneMapArg>,
    exposure: Option<f32>,
    render_scale: Option<f32>,
    rcas_sharpness: Option<f32>,
    rt_denoise: Option<f32>,
    sun_angular_radius_deg: Option<f32>,
    ssr: Option<bool>,
    bounce_field: Option<bool>,
    ibl_intensity: Option<f32>,
    lod_bias: Option<f32>,
    vtex_budget_mb: Option<f32>,
    light: Option<LightConfigArg>,
    camera: Option<CameraOverrideArg>,
    studio_mode: Option<bool>,
    studio_assets: Option<String>,
    reset_history: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetRenderScaleArgs {
    render_scale: Option<f32>,
    rcas_sharpness: Option<f32>,
    rt_denoise: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetPointLightsArgs {
    lights: Option<Vec<Value>>,
    add: Option<Value>,
    clear: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeFlyCameraArgs {
    reset: Option<bool>,
    look_yaw: Option<f32>,
    look_pitch: Option<f32>,
    orbit_yaw: Option<f32>,
    orbit_pitch: Option<f32>,
    zoom_delta: Option<f32>,
    pan_x: Option<f32>,
    pan_y: Option<f32>,
    move_forward: Option<f32>,
    move_right: Option<f32>,
    move_up: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeRenderFrameArgs {
    frames: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeCapturePngArgs {
    frames: Option<u32>,
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeProfileGpuArgs {
    warmup: Option<u32>,
    frames: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeFramegenBenchmarkArgs {
    frames: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ImportConventionArg {
    Gltf,
    Unity,
    Unreal,
    Blender,
    Generic,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeLoadSponzaArgs {
    path: Option<String>,
    with_lights: Option<bool>,
    convention: Option<ImportConventionArg>,
    engine: Option<String>,
    flip_normal_y: Option<bool>,
    normalize_extent: Option<f32>,
    scale: Option<f32>,
    max_texture_dim: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeImportAssetArgs {
    path: String,
    convention: Option<ImportConventionArg>,
    engine: Option<String>,
    flip_normal_y: Option<bool>,
    normalize_extent: Option<f32>,
    scale: Option<f32>,
    max_texture_dim: Option<u32>,
    keep_camera: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeImportPackArgs {
    path: String,
    engine: Option<String>,
    convention: Option<ImportConventionArg>,
    flip_normal_y: Option<bool>,
    normalize_extent: Option<f32>,
    scale: Option<f32>,
    max_texture_dim: Option<u32>,
    keep_camera: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PortEngineArg {
    Auto,
    Godot,
    Unity,
    Unreal,
    Bevy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePortGameArgs {
    path: Option<String>,
    source: Option<String>,
    engine: Option<PortEngineArg>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct PathRequiredArgs {
    path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetAtmosphereArgs {
    fog_density: Option<f32>,
    fog_height_falloff: Option<f32>,
    fog_color: Option<[f32; 3]>,
    bloom_intensity: Option<f32>,
    godray_strength: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetSpotLightsArgs {
    lights: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePhysicsStepArgs {
    dt: Option<f32>,
    steps: Option<u32>,
    reset: Option<bool>,
    spawn_bodies: Option<Vec<Value>>,
    #[serde(default)]
    backend: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeRaycastArgs {
    origin: Option<[f32; 3]>,
    direction: Option<[f32; 3]>,
    max_dist: Option<f32>,
    #[serde(default)]
    backend: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAudioMixArgs {
    preset: Option<String>,
    source_pos: Option<[f32; 3]>,
    listener_pos: Option<[f32; 3]>,
    frames: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AudioDeviceActionArg {
    Status,
    List,
    Open,
    Stop,
    Close,
    Headless,
    SetMasterVolume,
    Enumerate,
    Devices,
    TestTone,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAudioDeviceArgs {
    action: Option<AudioDeviceActionArg>,
    sample_rate: Option<u32>,
    sample_rate_hz: Option<u32>,
    channels: Option<u16>,
    prefer_headless: Option<bool>,
    volume: Option<f32>,
    device_name: Option<String>,
    frequency_hz: Option<f64>,
    gain: Option<f64>,
    duration_s: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAudioPlayArgs {
    preset: Option<String>,
    path: Option<String>,
    name: Option<String>,
    source_id: Option<u32>,
    gain: Option<f32>,
    volume: Option<f32>,
    pitch: Option<f32>,
    looping: Option<bool>,
    source_pos: Option<[f32; 3]>,
    listener_pos: Option<[f32; 3]>,
    bus: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAudioStopArgs {
    source_id: Option<u32>,
    all: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAudioImportArgs {
    path: String,
    name: Option<String>,
    streaming: Option<bool>,
    source_id: Option<u32>,
    pos: Option<[f32; 3]>,
    gain: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSpawnParticlesArgs {
    origin: Option<[f32; 3]>,
    count: Option<u32>,
    step_dt: Option<f32>,
    clear: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGenerateLodArgs {
    target_ratio: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetWeatherArgs {
    preset: Option<String>,
    hour: Option<f32>,
    latitude_deg: Option<f32>,
    transition_seconds: Option<f32>,
    step_dt: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetCinematicPostArgs {
    dof_focus_distance: Option<f32>,
    dof_aperture: Option<f32>,
    motion_blur_strength: Option<f32>,
    motion_blur_max_px: Option<f32>,
    damage_vignette: Option<f32>,
    scope_zoom_mask: Option<f32>,
    night_vision: Option<f32>,
    thermal_vision: Option<f32>,
    local_fog_volumes: Option<Vec<Value>>,
    decals: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetPlatformTargetArgs {
    target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSolveIkMotionArgs {
    root: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    pole: Option<[f32; 3]>,
    upper_len: Option<f32>,
    lower_len: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SceneGraphActionArg {
    Inspect,
    Spawn,
    Add,
    Transform,
    SetTransform,
    Reparent,
    Delete,
    Remove,
    Select,
    SetMaterialPreset,
    Undo,
    Redo,
    SpawnPrefab,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSceneGraphArgs {
    action: Option<SceneGraphActionArg>,
    id: Option<u64>,
    name: Option<String>,
    kind: Option<String>,
    parent: Option<u64>,
    pos: Option<[f32; 3]>,
    position: Option<[f32; 3]>,
    rot: Option<[f32; 3]>,
    rotation: Option<[f32; 3]>,
    scale: Option<[f32; 3]>,
    material_preset: Option<String>,
    preset: Option<String>,
    prefab: Option<String>,
    tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BlueprintActionArg {
    Inspect,
    AddNode,
    Connect,
    HotReload,
    Compile,
    Tick,
    HotReloadAndTick,
    ToScriptSource,
    FromScriptSource,
    CompileBytecode,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeBlueprintGraphArgs {
    action: Option<BlueprintActionArg>,
    kind: Option<String>,
    id: Option<u32>,
    node_id: Option<u32>,
    from: Option<u32>,
    to: Option<u32>,
    branch_match: Option<bool>,
    event: Option<String>,
    action_name: Option<String>,
    trigger_event: Option<String>,
    dt: Option<f32>,
    condition: Option<bool>,
    vars: Option<BTreeMap<String, f32>>,
    params: Option<Value>,
    source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SequencerActionArg {
    Inspect,
    AddCameraKey,
    AddWeatherCue,
    AddAudioCue,
    AddKeyframe,
    Scrub,
    Play,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSequencerArgs {
    action: Option<SequencerActionArg>,
    time: Option<f32>,
    pos: Option<[f32; 3]>,
    position: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    fov_deg: Option<f32>,
    aperture: Option<f32>,
    preset: Option<String>,
    sound: Option<String>,
    clip: Option<String>,
    volume: Option<f32>,
    track: Option<String>,
    name: Option<String>,
    duration: Option<f32>,
    fps: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum TerrainActionArg {
    Generate,
    Sculpt,
    ScatterFoliage,
    Clear,
    ImportHeightfield,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum TerrainBrushArg {
    Raise,
    Flatten,
    Smooth,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeTerrainFoliageArgs {
    action: Option<TerrainActionArg>,
    width: Option<u32>,
    depth: Option<u32>,
    seed: Option<u32>,
    foliage_count: Option<u32>,
    count: Option<u32>,
    brush: Option<TerrainBrushArg>,
    x: Option<f32>,
    z: Option<f32>,
    radius: Option<f32>,
    strength: Option<f32>,
    target_h: Option<f32>,
    heightfield_path: Option<String>,
    splatmap_path: Option<String>,
    height_scale: Option<f32>,
    world_size: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Vec2Or3Arg {
    Vec3([f32; 3]),
    Vec2([f32; 2]),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeCharacterAiArgs {
    dt: Option<f32>,
    speed: Option<f32>,
    facs: Option<BTreeMap<String, f32>>,
    lip_sync_time: Option<f32>,
    phonemes: Option<Vec<Value>>,
    ground_y: Option<f32>,
    desired_move: Option<Vec2Or3Arg>,
    move_vec: Option<Vec2Or3Arg>,
    #[serde(rename = "move")]
    move_alias: Option<Vec2Or3Arg>,
    observer_pos: Option<[f32; 3]>,
    observer_fwd: Option<[f32; 3]>,
    target_pos: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePhysicsAdvancedArgs {
    dt: Option<f32>,
    steps: Option<u32>,
    throttle: Option<f32>,
    steer_angle: Option<f32>,
    brake: Option<f32>,
    ccd_start: Option<[f32; 3]>,
    ccd_end: Option<[f32; 3]>,
    ccd_radius: Option<f32>,
    shard_count: Option<u32>,
    seed: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGpuParticlesArgs {
    count: Option<u32>,
    emitter_origin: Option<[f32; 3]>,
    origin: Option<[f32; 3]>,
    gravity: Option<f32>,
    wind: Option<[f32; 3]>,
    curl_strength: Option<f32>,
    floor_y: Option<f32>,
    size: Option<f32>,
    clear: Option<bool>,
    splash_x: Option<f32>,
    splash_z: Option<f32>,
    splash_radius: Option<f32>,
    splash_strength: Option<f32>,
    water_steps: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAudioAcousticsArgs {
    samples: Option<u32>,
    pan: Option<f32>,
    distance: Option<f32>,
    occlusion: Option<f32>,
    source_pos: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeNetcodeSimArgs {
    ticks: Option<u32>,
    move_x: Option<f32>,
    move_z: Option<f32>,
    interest_radius: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum HudFocusDirArg {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeUiHudArgs {
    locale: Option<String>,
    #[schemars(description = "Colorblind mode (none, protanopia, deuteranopia, tritanopia; unknown values fall back to none).")]
    colorblind_mode: Option<String>,
    font_scale: Option<f32>,
    move_focus: Option<HudFocusDirArg>,
    add_node: Option<Value>,
    viewport: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeCookPackageArgs {
    output_dir: Option<String>,
    output_path: Option<String>,
    target: Option<String>,
    texture_dim: Option<u32>,
    encrypt: Option<bool>,
    title_key: Option<String>,
    key_hex: Option<String>,
    encryption_key: Option<String>,
    cook_scene: Option<bool>,
    validate_orm: Option<bool>,
    #[serde(default)]
    provenance: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAssetRegistryArgs {
    action: Option<String>,
    asset_id: Option<String>,
    uuid: Option<String>,
    path: Option<String>,
    root: Option<String>,
    kind: Option<String>,
    import_settings: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeHotReloadArgs {
    action: Option<String>,
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NarrativeLoadStoryArgs {
    path: String,
    format: Option<String>,
    knot: Option<String>,
    node: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NarrativeChooseArgs {
    choice_index: Option<i64>,
    index: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NarrativeGetStateArgs {
    knot: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeNarrativeArgs {
    action: String,
    path: Option<String>,
    format: Option<String>,
    knot: Option<String>,
    node: Option<String>,
    choice_index: Option<i64>,
    index: Option<i64>,
    quest_id: Option<String>,
    status: Option<String>,
    from: Option<String>,
    to: Option<String>,
    locale: Option<String>,
    key: Option<String>,
    text: Option<String>,
    value: Option<Value>,
    title: Option<String>,
    objectives: Option<Vec<String>>,
    data: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeQuestArgs {
    action: Option<String>,
    quest_id: Option<String>,
    title: Option<String>,
    status: Option<String>,
    from: Option<String>,
    to: Option<String>,
    objectives: Option<Vec<String>>,
    path: Option<String>,
    format: Option<String>,
    knot: Option<String>,
    node: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeLocaleArgs {
    action: Option<String>,
    format: Option<String>,
    path: Option<String>,
    locale: Option<String>,
    key: Option<String>,
    text: Option<String>,
    data: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVoGenerateArgs {
    text: Option<String>,
    ink_path: Option<String>,
    input_audio: Option<String>,
    output_wav: Option<String>,
    output_json: Option<String>,
    output_dir: Option<String>,
    voice: Option<String>,
    target_lufs: Option<f32>,
    fps: Option<f32>,
    load_into_anim_editor: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAgentBuildGameArgs {
    prompt: Option<String>,
    genre: Option<String>,
    biome: Option<String>,
    weather: Option<String>,
    time_of_day: Option<f32>,
    foliage_count: Option<u32>,
    particle_count: Option<u32>,
    light_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeShooterStepArgs {
    dt_s: Option<f32>,
    steps: Option<u32>,
    player_pos: Option<[f32; 3]>,
    ads: Option<bool>,
    grenade_pos: Option<[f32; 3]>,
    grenade_radius: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeFireWeaponArgs {
    muzzle_pos: Option<[f32; 3]>,
    aim_dir: Option<[f32; 3]>,
    rounds: Option<u32>,
    reload: Option<bool>,
    rtt_s: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSurvivalStepArgs {
    dt_s: Option<f32>,
    steps: Option<u32>,
    player_pos: Option<[f32; 3]>,
    sprinting: Option<bool>,
    weather_preset: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SurvivalBuildActionArg {
    Place,
    Damage,
    ChunkDelta,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSurvivalBuildArgs {
    action: Option<SurvivalBuildActionArg>,
    cell: Option<[i32; 3]>,
    kind: Option<String>,
    tier: Option<String>,
    rotation: Option<u8>,
    damage: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeHumanAiStepArgs {
    dt_s: Option<f32>,
    steps: Option<u32>,
    weather_rain: Option<f32>,
    weather_snow: Option<f32>,
    ambient_temp_c: Option<f32>,
    sound_pos: Option<[f32; 3]>,
    sound_kind: Option<String>,
    sound_loudness: Option<f32>,
    threat_pos: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGeneratePbrBuildingArgs {
    kind: Option<String>,
    origin: Option<[f32; 3]>,
    yaw: Option<f32>,
    width: Option<f32>,
    depth: Option<f32>,
    height: Option<f32>,
    segments: Option<u32>,
    layers: Option<u32>,
    texture_dim: Option<u32>,
    upload_gpu: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSpawnPhotorealItemArgs {
    material: Option<String>,
    texture_dim: Option<u32>,
    seed: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVrConfigureArgs {
    preset: Option<String>,
    ipd_mm: Option<f32>,
    foveated_rendering: Option<bool>,
    barrel_distortion: Option<bool>,
    chromatic_aberration: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVrStepArgs {
    dt_s: Option<f32>,
    head_pos: Option<[f32; 3]>,
    head_yaw: Option<f32>,
    head_pitch: Option<f32>,
    gaze_ndc: Option<[f32; 2]>,
    left_hand_pos: Option<[f32; 3]>,
    right_hand_pos: Option<[f32; 3]>,
    trigger: Option<f32>,
    grip: Option<f32>,
    locomotion_speed: Option<f32>,
    recoil_kick: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVrRenderStereoArgs {
    mode: Option<String>,
    show_fovea_ring: Option<bool>,
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeUltraRenderConfigArgs {
    preset: Option<String>,
    path_tracer: Option<bool>,
    pt_bounces: Option<u32>,
    pt_spp: Option<u32>,
    volumetric_rt: Option<bool>,
    vol_density: Option<f32>,
    vol_sun_boost: Option<f32>,
    rtao: Option<bool>,
    rtao_rays: Option<u32>,
    rt_reflections: Option<bool>,
    rt_reflections_rays: Option<u32>,
    contact_shadows: Option<bool>,
    cinema_post: Option<bool>,
    auto_exposure: Option<bool>,
    dof_enabled: Option<bool>,
    focus_distance_m: Option<f32>,
    aperture_fstop: Option<f32>,
    motion_blur_enabled: Option<bool>,
    ssss_strength: Option<f32>,
    agx_punch: Option<f32>,
    bloom_intensity: Option<f32>,
    tone_map: Option<ToneMapArg>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetGraphicsPresetArgs {
    preset: Option<String>,
    atmosphere: Option<bool>,
    upscaler: Option<String>,
    quality: Option<String>,
    frame_gen: Option<String>,
    rt_reflections: Option<bool>,
    auto_exposure: Option<bool>,
    dof: Option<bool>,
    focus_distance_m: Option<f32>,
    aperture_fstop: Option<f32>,
    motion_blur: Option<bool>,
    ssss_strength: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGraphicsCapabilitiesArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeLoadTemplateArgs {
    template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeExportStandaloneArgs {
    output_dir: String,
    game_name: Option<String>,
    encrypt: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeMeshletStreamingStatsArgs {
    budget_mb: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NativePluginsReloadArgs {
    /// Folder holding plugin folders (`<dir>/<id>/aether-plugin.json`); default `plugins`.
    dir: Option<String>,
    /// A single loose native library to add (needs `allow_unsigned` in the project settings).
    dll_path: Option<String>,
    /// Hot-reload only this plugin id (state is preserved); default: every plugin whose binary changed.
    id: Option<String>,
    /// Project folder holding `aether-plugins.json` (enable/disable, grants, trust store) and the lockfile.
    project_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NativePluginsToggleArgs {
    /// Plugin id from `native_plugins_list`.
    id: String,
    /// Project folder whose `aether-plugins.json` records the choice.
    project_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NativePluginCallArgs {
    /// Tool name from `tools` in `native_plugins_list`.
    tool: String,
    /// JSON arguments passed to the tool.
    args: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AnimEditorActionArg {
    Inspect,
    LoadPreset,
    CreateClip,
    SetKeyframe,
    DeleteKeyframe,
    MirrorPose,
    AddNotify,
    RemoveNotify,
    AddState,
    AddTransition,
    SetParam,
    SetBlendspace,
    SetIk,
    SetFacs,
    LoadFacsTrack,
    Retarget,
    Evaluate,
    MotionMatch,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AnimInterpArg {
    Step,
    Linear,
    Cubic,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeWaterSystemArgs {
    action: Option<String>,
    preset: Option<String>,
    x: Option<f32>,
    z: Option<f32>,
    time_s: Option<f32>,
    steps: Option<u32>,
    dt: Option<f32>,
    add_default_river: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePcgGraphArgs {
    action: Option<String>,
    preset: Option<String>,
    seed: Option<u64>,
    max_spawn: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeWorldPartitionArgs {
    action: Option<String>,
    entity_id: Option<u32>,
    position: Option<[f32; 3]>,
    velocity: Option<[f32; 3]>,
    lookahead_s: Option<f32>,
    data_layer: Option<String>,
    state: Option<String>,
    cell_x: Option<i32>,
    cell_z: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSubstrateMaterialArgs {
    action: Option<String>,
    preset: Option<String>,
    viewmode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeNiagaraVfxArgs {
    action: Option<String>,
    preset: Option<String>,
    steps: Option<u32>,
    dt: Option<f32>,
    apply_gpu: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeChaosDestructionArgs {
    action: Option<String>,
    preset: Option<String>,
    point: Option<[f32; 3]>,
    radius: Option<f32>,
    impulse: Option<f32>,
    steps: Option<u32>,
    dt: Option<f32>,
    throttle: Option<f32>,
    brake: Option<f32>,
    steer: Option<f32>,
    handbrake: Option<bool>,
    max_spawn: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeChaosSceneArgs {
    action: Option<String>,
    index: Option<u32>,
    material: Option<String>,
    pattern: Option<String>,
    anchor: Option<String>,
    field: Option<String>,
    half_extents: Option<[f32; 3]>,
    brick_size: Option<[f32; 3]>,
    origin: Option<[f32; 3]>,
    point: Option<[f32; 3]>,
    pieces: Option<u32>,
    steps: Option<u32>,
    seed: Option<u64>,
    radius: Option<f32>,
    amount: Option<f32>,
    lifetime: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeMetahumanCreatorArgs {
    action: Option<String>,
    archetype: Option<String>,
    expression: Option<String>,
    seed: Option<u64>,
    name: Option<String>,
    blend_t: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeHairGroomArgs {
    action: Option<String>,
    preset: Option<String>,
    steps: Option<u32>,
    dt: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeControlRigArgs {
    action: Option<String>,
    preset: Option<String>,
    ground_y: Option<f32>,
    iterations: Option<u32>,
    vel_xz: Option<[f32; 2]>,
    yaw_rad: Option<f32>,
    crouch: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeCinematicsMrqArgs {
    action: Option<String>,
    preset: Option<String>,
    time_s: Option<f32>,
    width: Option<u32>,
    height: Option<u32>,
    frames: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeMetasoundsDspArgs {
    action: Option<String>,
    preset: Option<String>,
    sample_rate: Option<u32>,
    duration_s: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGameplaySystemsArgs {
    action: Option<String>,
    ability_id: Option<String>,
    now_s: Option<f32>,
    dt: Option<f32>,
    tags: Option<Vec<String>>,
    crowd_count: Option<u32>,
    camera_xz: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeEtasNetworkArgs {
    action: Option<String>,
    client_id: Option<u32>,
    entity_id: Option<u32>,
    vel_mps: Option<[f32; 3]>,
    arrival_ns: Option<i64>,
    claimed_ns: Option<i64>,
    face: Option<u8>,
    i: Option<u32>,
    j: Option<u32>,
    item_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeInsightsProfilerArgs {
    action: Option<String>,
    frame_index: Option<u64>,
    entity_count: Option<u32>,
    preset_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeStarterVaultArgs {
    action: Option<String>,
    query: Option<String>,
    mesh: Option<String>,
    template: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePlatformExportArgs {
    action: Option<String>,
    target: Option<String>,
    project_name: Option<String>,
    bundle_id: Option<String>,
    version: Option<String>,
    output_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAnimEditorArgs {
    action: Option<AnimEditorActionArg>,
    preset: Option<String>,
    clip: Option<String>,
    name: Option<String>,
    duration: Option<f32>,
    bone: Option<String>,
    bone_index: Option<u32>,
    time: Option<f32>,
    time_s: Option<f32>,
    dt_s: Option<f32>,
    pos: Option<[f32; 3]>,
    position: Option<[f32; 3]>,
    rot_deg: Option<[f32; 3]>,
    rotation_deg: Option<[f32; 3]>,
    rot: Option<[f32; 3]>,
    scale: Option<[f32; 3]>,
    interp: Option<AnimInterpArg>,
    event: Option<String>,
    payload: Option<String>,
    id: Option<u32>,
    blend_space: Option<String>,
    looping: Option<bool>,
    speed: Option<f32>,
    from: Option<String>,
    to: Option<String>,
    param: Option<String>,
    op: Option<String>,
    threshold: Option<f32>,
    duration_s: Option<f32>,
    exit_time: Option<f32>,
    inertialize: Option<bool>,
    params: Option<BTreeMap<String, f32>>,
    value: Option<f32>,
    param_x: Option<String>,
    param_y: Option<String>,
    samples: Option<Vec<Value>>,
    enabled: Option<bool>,
    target: Option<[f32; 3]>,
    weight: Option<f32>,
    weights: Option<BTreeMap<String, f32>>,
    facs_array: Option<Vec<f32>>,
    channel: Option<String>,
    path: Option<String>,
    json: Option<String>,
    source_bones: Option<Vec<String>>,
    desired_velocity: Option<Vec<f64>>,
    sample_dt: Option<f64>,
    trajectory_weight: Option<f64>,
    pose_weight: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePickObjectArgs {
    x: i64,
    y: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GizmoModeArg {
    Translate,
    Rotate,
    Scale,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GizmoSpaceArg {
    World,
    Local,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSetGizmoArgs {
    mode: Option<GizmoModeArg>,
    entity_id: Option<Value>,
    space: Option<GizmoSpaceArg>,
    axis_mask: Option<String>,
    snap_increment: Option<f64>,
    active: Option<bool>,
    enabled: Option<bool>,
    visible: Option<bool>,
    position: Option<[f64; 3]>,
    scale: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGizmoDragArgs {
    entity_id: Option<Value>,
    mode: Option<GizmoModeArg>,
    axis: Option<String>,
    delta: Option<Value>,
    snap_increment: Option<f64>,
    space: Option<GizmoSpaceArg>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVisbufferConfigArgs {
    enabled: Option<bool>,
    micromesh: Option<bool>,
    meshlet_culling: Option<bool>,
    pixel_error: Option<f64>,
    reset_hiz: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVtexConfigArgs {
    udim: Option<bool>,
    bc6h: Option<bool>,
    bc7: Option<bool>,
    vram_budget_mb: Option<f64>,
    page_size: Option<u32>,
    border_px: Option<u32>,
    max_uploads_per_frame: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct UploadSkinningFrameArgs {
    entity_id: Option<Value>,
    bones: Option<Vec<[[f64; 4]; 4]>>,
    morph_weights: Option<Vec<f64>>,
    time_s: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeMaterialGraphArgs {
    name: Option<String>,
    shading_model: Option<String>,
    shader_model: Option<String>,
    graph: Option<Value>,
    nodes: Option<Vec<Value>>,
    edges: Option<Vec<Value>>,
    roughness: Option<f32>,
    ior: Option<f32>,
    clearcoat: Option<f32>,
    sss_strength: Option<f32>,
    targets: Option<Vec<String>>,
    target: Option<String>,
    entity_id: Option<Value>,
    bind_preview: Option<bool>,
    double_sided: Option<bool>,
    alpha_blend: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MotionMatchActionArg {
    Build,
    Query,
    Step,
    Reset,
    Inspect,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeMotionMatchingArgs {
    action: Option<MotionMatchActionArg>,
    desired_velocity: Option<Vec<f64>>,
    facing_dir: Option<Vec<f64>>,
    current_pos: Option<Vec<f64>>,
    current_vel: Option<Vec<f64>>,
    dt_s: Option<f64>,
    sample_dt: Option<f64>,
    trajectory_weight: Option<f64>,
    pose_weight: Option<f64>,
    empty_db: Option<bool>,
    bone_mask: Option<BTreeMap<String, f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum NavCarveActionArg {
    Bake,
    Carve,
    Uncarve,
    FindPath,
    Query,
    Clear,
    Inspect,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeNavmeshCarveArgs {
    action: Option<NavCarveActionArg>,
    obstacle_id: Option<u64>,
    min: Option<[f64; 3]>,
    max: Option<[f64; 3]>,
    bounds: Option<[f64; 3]>,
    center: Option<[f64; 3]>,
    pos: Option<[f64; 3]>,
    position: Option<[f64; 3]>,
    half_extents: Option<[f64; 3]>,
    start: Option<[f64; 3]>,
    goal: Option<[f64; 3]>,
    agent_radius: Option<f64>,
    agent_height: Option<f64>,
    agent_climb: Option<f64>,
    max_slope_deg: Option<f64>,
    entity_id: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PortProjectActionArg {
    PortDir,
    PortBundle,
    PortAetherport,
    CompanionScript,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePortProjectArgs {
    action: Option<PortProjectActionArg>,
    path: Option<String>,
    engine: Option<PortEngineArg>,
    files: Option<BTreeMap<String, String>>,
    apply_to_scene: Option<bool>,
    generate_parity: Option<bool>,
    parity_out_dir: Option<String>,
    use_ai_transpiler: Option<bool>,
    ai_provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAiAccountsArgs {
    #[schemars(description = "Account action (list, sign_in, sign_out, check_balance).")]
    action: Option<String>,
    #[schemars(description = "Provider id (coding: openai_codex, anthropic_claude, google_gemini, antigravity, local_ollama; asset/local: meshy, tripo, rodin, elevenlabs, skybox, forge3d_local, comfyui_local).")]
    provider: Option<String>,
    api_key: Option<String>,
    endpoint: Option<String>,
    model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AiGenModeArg {
    #[serde(rename = "text_to_3d")]
    TextTo3d,
    #[serde(rename = "image_to_3d")]
    ImageTo3d,
    TextToTexture,
    #[serde(rename = "pbr_texture")]
    PbrTexture,
    Sfx,
    HdriSkybox,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAiGenerateAssetArgs {
    #[schemars(description = "Asset provider id (meshy, tripo, rodin, elevenlabs, skybox, forge3d_local, comfyui_local, local_procedural).")]
    provider: Option<String>,
    prompt: String,
    mode: Option<AiGenModeArg>,
    image_url: Option<String>,
    auto_spawn: Option<bool>,
    wait_and_import: Option<bool>,
    download_and_import: Option<bool>,
    poll_timeout_s: Option<u32>,
    cache_dir: Option<String>,
    position: Option<[f32; 3]>,
    pos: Option<[f32; 3]>,
    name: Option<String>,
    tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAiPollAssetArgs {
    provider: Option<String>,
    task_id: Option<String>,
    poll_url: Option<String>,
    job_id: Option<String>,
    wait: Option<bool>,
    timeout_s: Option<u32>,
    import_gpu: Option<bool>,
    cache_dir: Option<String>,
    position: Option<[f32; 3]>,
    pos: Option<[f32; 3]>,
    name: Option<String>,
    tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAiAgentChatArgs {
    provider: Option<String>,
    prompt: Option<String>,
    auto_execute: Option<bool>,
    session_id: Option<String>,
    conversation_id: Option<String>,
    history: Option<Vec<Value>>,
    messages: Option<Vec<Value>>,
    max_tool_rounds: Option<u32>,
    transactional: Option<bool>,
    rollback_on_error: Option<bool>,
    abort: Option<bool>,
    action: Option<String>,
    model: Option<String>,
    system_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AiChatSessionActionArg {
    Create,
    List,
    Get,
    Clear,
    Delete,
    Abort,
    Rollback,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAiChatSessionArgs {
    action: Option<AiChatSessionActionArg>,
    session_id: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    system_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LicenseActionArg {
    Status,
    Activate,
    Deactivate,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeLicenseArgs {
    action: Option<LicenseActionArg>,
    lease_token: Option<String>,
    token: Option<String>,
}

// --- M3.2 Transaction, Diagnostic, Placement, Playtest, & .aether Tools ---

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct BeginTxArgs {
    label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum TxIdValueArg {
    Int(u64),
    Str(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct TxIdArgs {
    tx_id: TxIdValueArg,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticModeArg {
    Beauty,
    Albedo,
    LightingHeatmap,
    Depth,
    Wireframe,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DiagnosticViewArg {
    pub eye: Option<[f32; 3]>,
    pub pos: Option<[f32; 3]>,
    pub position: Option<[f32; 3]>,
    pub target: Option<[f32; 3]>,
    pub look_at: Option<[f32; 3]>,
    pub up: Option<[f32; 3]>,
    pub fovy_deg: Option<f32>,
    pub fov_deg: Option<f32>,
    pub label: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct CaptureDiagnosticArgs {
    mode: DiagnosticModeArg,
    eye: Option<[f32; 3]>,
    pos: Option<[f32; 3]>,
    position: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    look_at: Option<[f32; 3]>,
    up: Option<[f32; 3]>,
    fovy_deg: Option<f32>,
    fov_deg: Option<f32>,
    path: Option<String>,
    out_dir: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    camera: Option<Value>,
    views: Option<Vec<DiagnosticViewArg>>,
    angles: Option<Vec<DiagnosticViewArg>>,
    angle: Option<Value>,
    camera_angle: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct PlaceOnGroundArgs {
    entity_id: Option<u64>,
    actor_id: Option<u64>,
    target_id: Option<u64>,
    id: Option<u64>,
    actor: Option<String>,
    name: Option<String>,
    ray_start_height: Option<f32>,
    max_ray_distance: Option<f32>,
    search_radius: Option<f32>,
    offset_y: Option<f32>,
    align_to_normal: Option<bool>,
    ignore_entities: Option<Vec<u64>>,
    entity_bounds: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SnapAgainstWallArgs {
    entity_id: Option<u64>,
    actor_id: Option<u64>,
    target_id: Option<u64>,
    id: Option<u64>,
    actor: Option<String>,
    name: Option<String>,
    wall: Option<String>,
    direction: Option<[f32; 3]>,
    dir: Option<[f32; 3]>,
    wall_entity_id: Option<u64>,
    wall_id: Option<u64>,
    max_distance: Option<f32>,
    search_radius: Option<f32>,
    gap: Option<f32>,
    align_to_wall_normal: Option<bool>,
    keep_on_ground: Option<bool>,
    entity_bounds: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct FillRoomLayoutArgs {
    room_entity_id: Option<u64>,
    room_bounds_min: Option<[f32; 3]>,
    room_bounds_max: Option<[f32; 3]>,
    bounds_min: Option<[f32; 3]>,
    bounds_max: Option<[f32; 3]>,
    min: Option<[f32; 3]>,
    max: Option<[f32; 3]>,
    center: Option<[f32; 3]>,
    size: Option<[f32; 3]>,
    bounds: Option<[f32; 3]>,
    room: Option<String>,
    width: Option<f32>,
    depth: Option<f32>,
    theme: Option<String>,
    count: Option<u32>,
    layout_style: Option<String>,
    items: Option<Vec<aether_agent::RoomLayoutItemSpec>>,
    min_spacing: Option<f32>,
    walkable_corridor_width: Option<f32>,
    seed: Option<u64>,
    entity_bounds: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct KeepWalkableClearanceArgs {
    start: Option<[f32; 3]>,
    from: Option<[f32; 3]>,
    goal: Option<[f32; 3]>,
    end: Option<[f32; 3]>,
    to: Option<[f32; 3]>,
    min_clearance_radius: Option<f32>,
    min_width: Option<f32>,
    min_width_m: Option<f32>,
    clearance: Option<f32>,
    min_clearance: Option<f32>,
    min_clearance_m: Option<f32>,
    radius: Option<f32>,
    agent_height: Option<f32>,
    agent_climb: Option<f32>,
    max_slope_deg: Option<f32>,
    movable_entity_ids: Option<Vec<u64>>,
    auto_relocate: Option<bool>,
    entity_bounds: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct FrameCameraOnActorArgs {
    target_entity_id: Option<u64>,
    entity_id: Option<u64>,
    actor_id: Option<u64>,
    id: Option<u64>,
    actor: Option<String>,
    name: Option<String>,
    camera_entity_id: Option<u64>,
    azimuth_deg: Option<f32>,
    elevation_deg: Option<f32>,
    distance: Option<f32>,
    fill_ratio: Option<f32>,
    fov_deg: Option<f32>,
    avoid_occlusion: Option<bool>,
    set_active: Option<bool>,
    entity_bounds: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct AuditOverlapsArgs {
    entity_ids: Option<Vec<u64>>,
    ignore_parent_child: Option<bool>,
    tolerance: Option<f32>,
    check_triggers: Option<bool>,
    entity_bounds: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum GoalArg {
    Point([f32; 3]),
    Label(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct PlaytestCriticArgs {
    failures: Option<Vec<Value>>,
    check_navmesh: Option<bool>,
    check_nav_carving: Option<bool>,
    check_physics: Option<bool>,
    mode: Option<String>,
    spawn_point: Option<[f32; 3]>,
    spawn: Option<[f32; 3]>,
    start: Option<[f32; 3]>,
    goal_points: Option<Vec<[f32; 3]>>,
    goal: Option<GoalArg>,
    agent_radius: Option<f32>,
    agent_height: Option<f32>,
    crouch_height: Option<f32>,
    step_height: Option<f32>,
    max_slope_deg: Option<f32>,
    #[serde(default)]
    slope_deg: Option<f32>,
    check_crouch_clearance: Option<bool>,
    check_overlaps: Option<bool>,
    fall_kill_y: Option<f32>,
    entity_bounds: Option<Value>,
    scene: Option<String>,
    audit_scene: Option<bool>,
    image_path: Option<String>,
    screenshot_path: Option<String>,
    vlm: Option<bool>,
    check_visual: Option<bool>,
    provider: Option<String>,
    model: Option<String>,
    fallback_provider: Option<String>,
    prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GizmoActionArg {
    Configure,
    RayHit,
    Drag,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGizmoArgs {
    action: GizmoActionArg,
    mode: Option<String>,
    snap_increment: Option<f32>,
    origin: Option<[f32; 3]>,
    direction: Option<[f32; 3]>,
    delta: Option<[f32; 3]>,
    entity_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeVtexBindUdimArgs {
    tile: Option<u32>,
    u: Option<u32>,
    v: Option<u32>,
    entity_id: Option<u64>,
    texture_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ScriptActionArg {
    CompileAndReload,
    Call,
    Eval,
    Inspect,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeScriptArgs {
    action: ScriptActionArg,
    source: Option<String>,
    #[serde(rename = "fn")]
    fn_name: Option<String>,
    max_steps: Option<u32>,
    dt: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BtActionArg {
    Tick,
    ScoreUtility,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeBehaviorTreeArgs {
    action: BtActionArg,
    tree: Option<Value>,
    sensor: Option<Value>,
    actions: Option<Vec<Value>>,
    dt: Option<f32>,
}

// --- Typed Core `ToolRuntime` Tool Schemas ---

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct BootPlayableArgs {
    goal: Option<String>,
    scene: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct ClearArgs {
    all: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct DespawnArgs {
    id: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SetMaterialArgs {
    id: i32,
    material: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SetMoodArgs {
    mood: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SetCameraArgs {
    x: Option<f32>,
    y: Option<f32>,
    z: Option<f32>,
    yaw: Option<f32>,
    pitch: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SetQualityArgs {
    tier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct LoadSceneArgs {
    name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct RebuildNavArgs {
    #[serde(default)]
    backend: Option<String>,
    #[serde(default)]
    agent_radius: Option<f32>,
    #[serde(default)]
    agent_height: Option<f32>,
    #[serde(default)]
    agent_climb: Option<f32>,
    #[serde(default)]
    step_height: Option<f32>,
    #[serde(default)]
    max_slope_deg: Option<f32>,
    #[serde(default)]
    slope_deg: Option<f32>,
    #[serde(default)]
    cell_size: Option<f32>,
    #[serde(default)]
    cell_height: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NavmeshPathArgs {
    #[serde(default)]
    fx: Option<f32>,
    #[serde(default)]
    fy: Option<f32>,
    #[serde(default)]
    fz: Option<f32>,
    #[serde(default)]
    tx: Option<f32>,
    #[serde(default)]
    ty: Option<f32>,
    #[serde(default)]
    tz: Option<f32>,
    #[serde(default)]
    backend: Option<String>,
    #[serde(default)]
    extents: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeCrashTestArgs {
    #[serde(default)]
    dump_dir: Option<String>,
    #[serde(default)]
    dir: Option<String>,
    #[serde(default)]
    dry_run: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct DoorwayCutArg {
    wall: String,
    #[serde(default)]
    offset: Option<f32>,
    width: f32,
    height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeGreyboxArgs {
    action: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    size: Option<[f32; 3]>,
    #[serde(default)]
    width: Option<f32>,
    #[serde(default)]
    height: Option<f32>,
    #[serde(default)]
    depth: Option<f32>,
    #[serde(default)]
    steps: Option<u32>,
    #[serde(default)]
    span: Option<f32>,
    #[serde(default)]
    thickness: Option<f32>,
    #[serde(default)]
    radius: Option<f32>,
    #[serde(default)]
    segments: Option<u32>,
    #[serde(default)]
    wall_thickness: Option<f32>,
    #[serde(default)]
    doorways: Option<Vec<DoorwayCutArg>>,
    #[serde(default)]
    points: Option<Vec<[f32; 3]>>,
    #[serde(default)]
    position: Option<[f32; 3]>,
    #[serde(default)]
    rotation_deg: Option<[f32; 3]>,
    #[serde(default)]
    snap_grid: Option<f32>,
    #[serde(default)]
    uv_scale: Option<f32>,
    #[serde(default)]
    material: Option<String>,
    #[serde(default)]
    out_path: Option<String>,
    #[serde(default)]
    register_parry: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativePackAtlasArgs {
    #[serde(default)]
    input_dir: Option<String>,
    #[serde(default)]
    files: Option<Vec<String>>,
    output_png: String,
    #[serde(default)]
    output_manifest: Option<String>,
    #[serde(default)]
    max_dim: Option<u32>,
    #[serde(default)]
    padding: Option<u32>,
    #[serde(default)]
    extrude_px: Option<u32>,
    #[serde(default)]
    power_of_two: Option<bool>,
    #[serde(default)]
    register_meta: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeImportPtexArgs {
    path: String,
    #[serde(default)]
    assign_entity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeSaveSlotArgs {
    action: String,
    save_dir: String,
    #[serde(default)]
    slot_id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    playtime_secs: Option<f64>,
    #[serde(default)]
    custom_data: Option<BTreeMap<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeInputProfileArgs {
    action: String,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    action_name: Option<String>,
    #[serde(default)]
    source_kind: Option<String>,
    #[serde(default)]
    source_value: Option<String>,
    #[serde(default)]
    deadzone: Option<f32>,
    #[serde(default)]
    response_power: Option<f32>,
    #[serde(default)]
    gamepad_kind: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct NativeAiOrchestrateAssetArgs {
    source_kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    source_path: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    greybox_shape: Option<Value>,
    #[serde(default)]
    blender_normalize: Option<bool>,
    #[serde(default)]
    validate_gltf: Option<bool>,
    #[serde(default)]
    generate_lods: Option<bool>,
    #[serde(default)]
    register_parry_collider: Option<bool>,
    #[serde(default)]
    place_on_ground: Option<bool>,
    #[serde(default)]
    ai_provenance_origin: Option<String>,
    #[serde(default)]
    ai_tool: Option<String>,
    #[serde(default)]
    output_dir: Option<String>,
    #[serde(default)]
    simulate_stage_error: Option<String>,
    /// Asset class for the game-ready gate (`prop`, `hero`, `character`). Default `prop`.
    #[serde(default)]
    class: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SetControlModeArgs {
    mode: String,
    #[serde(default)]
    speed: Option<f32>,
}

// ============================================================================
// Tool Entry + Catalog + Deterministic Validator
// ============================================================================

struct ToolSchemaEntry {
    name: &'static str,
    description: String,
    schema: RootSchema,
    schema_json: Value,
}

pub struct McpDispatcher {
    entries: Vec<ToolSchemaEntry>,
    by_name: BTreeMap<String, usize>,
}

static GLOBAL_DISPATCHER: OnceLock<McpDispatcher> = OnceLock::new();

impl McpDispatcher {
    pub fn global() -> &'static Self {
        GLOBAL_DISPATCHER.get_or_init(Self::build)
    }

    pub fn tool_definitions() -> Vec<Value> {
        Self::global()
            .entries
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "description": e.description,
                    "inputSchema": e.schema_json,
                })
            })
            .collect()
    }

    pub fn schemas_resource_json() -> Value {
        let mut tools = serde_json::Map::new();
        for e in &Self::global().entries {
            tools.insert(e.name.to_string(), e.schema_json.clone());
        }
        json!({
            "ok": true,
            "schema_draft": "http://json-schema.org/draft-07/schema#",
            "tool_count": tools.len(),
            "tools": tools,
        })
    }

    pub fn validate_args(tool: &str, args: &Value) -> Result<(), String> {
        let disp = Self::global();
        let Some(&idx) = disp.by_name.get(tool) else {
            return Err(format!("unknown tool '{tool}'"));
        };
        let entry = &disp.entries[idx];
        let normalized = if args.is_null() {
            json!({})
        } else {
            args.clone()
        };
        validate_against_root(tool, &normalized, &entry.schema)
            .map_err(|err| format_domain_validation_error(tool, err))
    }

    pub fn dispatch(
        session: &mut NativeAgentSession,
        tool: &str,
        args: Value,
    ) -> Result<Value, String> {
        let pipeline_args = crate::pipeline_tools::is_pipeline_tool(tool).then(|| args.clone());
        if let Err(err) = Self::validate_args(tool, &args) {
            return match pipeline_args {
                Some(a) => crate::pipeline_tools::wrap_result(tool, &a, Err(err)),
                None => Err(err),
            };
        }
        let result = session.call_validated(tool, args);
        match pipeline_args {
            Some(a) => crate::pipeline_tools::wrap_result(tool, &a, result),
            None => result,
        }
    }

    fn build() -> Self {
        let mut entries: Vec<ToolSchemaEntry> = Vec::new();
        let mut seen: BTreeSet<&'static str> = BTreeSet::new();

        let mut push = |name: &'static str, desc: &str, root: RootSchema| {
            if !seen.insert(name) {
                return;
            }
            let schema_json =
                serde_json::to_value(&root).unwrap_or_else(|_| json!({ "type": "object" }));
            entries.push(ToolSchemaEntry {
                name,
                description: desc.to_string(),
                schema: root,
                schema_json,
            });
        };

        // 1. All 59 `native_*` host/GPU tools
        push(
            "native_list_tools",
            "List native GPU/host tools and protocol metadata.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "native_render_status",
            "Inspect live native GPU adapter, resolution, TAA, ray-tracing GI/reflections, ACES exposure, and unified world state.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "native_list_providers",
            "List compiled cross-platform and vendor upscaler/framegen providers (Aether TAA, Aether FrameGen 2x/3x/4x, DLSS, FSR, XeSS).",
            strict_schema_for::<EmptyArgs>(true),
        );
        {
            let mut s = strict_schema_for::<NativeRenderConfigArgs>(false);
            set_num_bounds(&mut s, "render_scale", Some(0.5), Some(1.0));
            push(
                "native_render_config",
                "Configure live TAA, HW RT skylight/reflections/GI, tone mapping, exposure, HDRI Studio mode, light, or camera.",
                s,
            );
        }
        {
            let mut s = strict_schema_for::<NativeSetRenderScaleArgs>(false);
            set_num_bounds(&mut s, "render_scale", Some(0.5), Some(1.0));
            set_num_bounds(&mut s, "rcas_sharpness", Some(0.0), Some(1.0));
            set_num_bounds(&mut s, "rt_denoise", Some(0.0), Some(1.0));
            push(
                "native_set_render_scale",
                "Configure AetherSR cross-platform temporal super-resolution render scale (0.5-1.0), RCAS sharpening (0.0-1.0), and RT denoiser (0.0-1.0).",
                s,
            );
        }
        push(
            "native_set_point_lights",
            "Configure dynamic GPU point lights with optional hardware ray-traced point shadows.",
            strict_schema_for::<NativeSetPointLightsArgs>(false),
        );
        push(
            "native_fly_camera",
            "Orbit, zoom, pan, or fly the live 3D camera by relative deltas.",
            strict_schema_for::<NativeFlyCameraArgs>(false),
        );
        {
            let mut s = strict_schema_for::<NativeRenderFrameArgs>(false);
            set_num_bounds(&mut s, "frames", Some(0.0), Some(1000.0));
            push(
                "native_render_frame",
                "Advance unified scene sync and render N GPU frames.",
                s,
            );
        }
        push(
            "native_capture_png",
            "Render and capture an RGBA8 PNG screenshot plus automated image quality telemetry gates.",
            strict_schema_for::<NativeCapturePngArgs>(false),
        );
        push(
            "native_profile_gpu",
            "Run hardware timestamp GPU frame profiling and report p50/p95 PBR and total pass timings.",
            strict_schema_for::<NativeProfileGpuArgs>(false),
        );
        {
            let mut s = strict_schema_for::<NativeFramegenBenchmarkArgs>(false);
            set_num_bounds(&mut s, "frames", Some(4.0), Some(60.0));
            push(
                "native_framegen_benchmark",
                "Benchmark Aether Compute Multi-FrameGen (2x and 4x) live on the active GPU.",
                s,
            );
        }
        push(
            "native_load_sponza",
            "Load the 262k-triangle Khronos Sponza atrium onto the unified GPU scene.",
            strict_schema_for::<NativeLoadSponzaArgs>(false),
        );
        push(
            "native_import_asset",
            "Import glTF/GLB/OBJ/FBX/STL/PLY meshes, TrenchBroom (.map), LDtk (.ldtk), Tiled (.tmj/.tmx) levels, or .wav, .flac, .ogg, .opus audio assets into UnifiedScene, AudioEngine, & GPU.",
            strict_schema_for::<NativeImportAssetArgs>(false),
        );
        push(
            "native_import_pack",
            "Scan a legally exported asset pack directory, refuse DRM binaries, and load onto GPU.",
            strict_schema_for::<NativeImportPackArgs>(false),
        );
        push(
            "native_port_game",
            "Parse and ingest Godot (.tscn), Unity (.unity YAML), Unreal (.t3d), or Bevy (.scn.ron) scenes into UnifiedScene.",
            strict_schema_for::<NativePortGameArgs>(false),
        );
        push(
            "native_save_project",
            "Save the current scene (.aether text or portable .aether.json) to disk.",
            strict_schema_for::<PathRequiredArgs>(false),
        );
        push(
            "native_load_project",
            "Load a .aether text scene or .aether.json project file into the live unified session.",
            strict_schema_for::<PathRequiredArgs>(false),
        );
        push(
            "native_set_atmosphere",
            "Configure volumetric exponential height fog, sun god-rays, and HDR bloom.",
            strict_schema_for::<NativeSetAtmosphereArgs>(false),
        );
        push(
            "native_set_spot_lights",
            "Configure dynamic Cook-Torrance GGX spotlights with cone falloff.",
            strict_schema_for::<NativeSetSpotLightsArgs>(false),
        );
        push(
            "native_physics_step",
            "Step the pure-Rust 3D rigid-body physics world and World Partition streamer.",
            strict_schema_for::<NativePhysicsStepArgs>(false),
        );
        push(
            "native_raycast",
            "Cast an exact analytic 3D ray against the physics world.",
            strict_schema_for::<NativeRaycastArgs>(false),
        );
        push(
            "native_audio_mix",
            "Synthesize procedural 3D spatial SFX, mix stereo frames, and encode RIFF/WAV.",
            strict_schema_for::<NativeAudioMixArgs>(false),
        );
        push(
            "native_audio_device",
            "Inspect, open, stop, or configure live OS WASAPI/cpal audio output device (with HeadlessNull fallback).",
            strict_schema_for::<NativeAudioDeviceArgs>(false),
        );
        push(
            "native_audio_play",
            "Play a procedural SfxPreset or imported .wav/.flac/.ogg/.opus clip through the live OS audio mixer.",
            strict_schema_for::<NativeAudioPlayArgs>(false),
        );
        push(
            "native_play_audio",
            "Alias for native_audio_play: play an SfxPreset or imported audio clip live.",
            strict_schema_for::<NativeAudioPlayArgs>(false),
        );
        push(
            "native_audio_stop",
            "Stop one or all active live audio playback sources.",
            strict_schema_for::<NativeAudioStopArgs>(false),
        );
        push(
            "native_audio_import",
            "Decode and import a .wav, .flac, .ogg, or .opus audio file into AudioEngine & cooking registry.",
            strict_schema_for::<NativeAudioImportArgs>(false),
        );
        push(
            "native_import_audio",
            "Alias for native_audio_import: decode and import .wav/.flac/.ogg/.opus audio.",
            strict_schema_for::<NativeAudioImportArgs>(false),
        );
        push(
            "native_audio_load",
            "Alias for native_audio_import: load and validate a .wav/.flac/.ogg/.opus audio asset.",
            strict_schema_for::<NativeAudioImportArgs>(false),
        );
        push(
            "native_spawn_particles",
            "Spawn and step GPU instanced emissive billboard particles.",
            strict_schema_for::<NativeSpawnParticlesArgs>(false),
        );
        push(
            "native_generate_lod",
            "Generate a simplified mesh LOD of the currently loaded scene and upload to GPU.",
            strict_schema_for::<NativeGenerateLodArgs>(false),
        );
        push(
            "native_set_weather",
            "Configure dynamic weather, astronomical time-of-day, clouds, and wetness/snow.",
            strict_schema_for::<NativeSetWeatherArgs>(false),
        );
        push(
            "native_set_cinematic_post",
            "Configure Bokeh DoF, Motion Blur, local fog volumes, and projected decals.",
            strict_schema_for::<NativeSetCinematicPostArgs>(false),
        );
        push(
            "native_set_platform_target",
            "Apply hardware budgets & rendering profiles for PC/Console targets.",
            strict_schema_for::<NativeSetPlatformTargetArgs>(false),
        );
        push(
            "native_solve_ik_and_motion",
            "Solve real-time two-bone analytical IK and Verlet secondary motion.",
            strict_schema_for::<NativeSolveIkMotionArgs>(false),
        );
        push(
            "native_scene_graph",
            "Inspect, spawn, transform, reparent, delete, select, undo/redo, or instantiate prefabs in the canonical UnifiedScene.",
            strict_schema_for::<NativeSceneGraphArgs>(false),
        );
        push(
            "native_blueprint_graph",
            "Inspect, author, connect, hot-reload, compile, and tick the LogicGraph visual scripting Blueprint system.",
            strict_schema_for::<NativeBlueprintGraphArgs>(false),
        );
        push(
            "native_sequencer",
            "Author camera keyframes, weather cues, and audio cues in the cinematic Sequencer.",
            strict_schema_for::<NativeSequencerArgs>(false),
        );
        push(
            "native_terrain_foliage",
            "Generate procedural heightmap terrain, import 16-bit PNG/EXR/RAW heightfield + RGBA splatmap, sculpt brushes, and scatter instanced foliage.",
            strict_schema_for::<NativeTerrainFoliageArgs>(false),
        );
        push(
            "native_water_system",
            "Configure Gerstner spectral ocean sea states, Catmull-Rom spline rivers, sample water height/normals/foam, and step Archimedes buoyancy.",
            strict_schema_for::<NativeWaterSystemArgs>(false),
        );
        push(
            "native_pcg_graph",
            "Evaluate deterministic Procedural Content Generation (PCG) node graphs (AlpineForest, SplineHighway, CityDistrict) and spawn instances into the scene.",
            strict_schema_for::<NativePcgGraphArgs>(false),
        );
        push(
            "native_world_partition",
            "Manage World Partition streaming cells, Data Layers, OFPA actor manifests, velocity-predicted loading, and multi-tier Auto-HLOD baking.",
            strict_schema_for::<NativeWorldPartitionArgs>(false),
        );
        push(
            "native_substrate_material",
            "Configure Substrate multi-lobe BSDF materials (Clearcoat, Burley SSS Skin, Marschner Hair, Charlie Cloth, Anisotropic, Iridescent) and viewport DebugViewMode.",
            strict_schema_for::<NativeSubstrateMaterialArgs>(false),
        );
        push(
            "native_niagara_vfx",
            "Load Niagara-class multi-emitter VFX presets, bridge to GPU compute particles, and step the 2D/3D Eulerian smoke/fire fluid solver.",
            strict_schema_for::<NativeNiagaraVfxArgs>(false),
        );
        push(
            "native_chaos_destruction",
            "Build and fracture 3D Voronoi structures, step tearable XPBD cloth, volumetric soft bodies, and Pacejka Chaos vehicles.",
            strict_schema_for::<NativeChaosDestructionArgs>(false),
        );
        push(
            "native_chaos_scene",
            "Chaos physics sandbox: fracture a box (uniform/brick/slice Voronoi) into a bonded destructible, set material presets, apply radial damage, spawn force/kill/strain fields, step the fixed-timestep solver and read stats plus the determinism hash.",
            strict_schema_for::<NativeChaosSceneArgs>(false),
        );
        push(
            "native_metahuman_creator",
            "Synthesize parametric MetaHuman DNA characters (24 bones, optical skin SSS, 52 FACS expressions) and spawn into scene.",
            strict_schema_for::<NativeMetahumanCreatorArgs>(false),
        );
        push(
            "native_hair_groom",
            "Simulate strand hair and fur grooms with scalp collision and pack GPU Marschner/Kajiya-Kay ribbon vertices.",
            strict_schema_for::<NativeHairGroomArgs>(false),
        );
        push(
            "native_control_rig",
            "Solve 24-bone Full-Body Control Rig FABRIK IK with foot-locking and query multi-clip Motion Matching poses.",
            strict_schema_for::<NativeControlRigArgs>(false),
        );
        push(
            "native_cinematics_mrq",
            "Evaluate multi-track Cinematic Sequencer timelines (camera cuts, cine lens, audio/VFX/FACS cues) and run offline Movie Render Queue AOV exports.",
            strict_schema_for::<NativeCinematicsMrqArgs>(false),
        );
        push(
            "native_metasounds_dsp",
            "Evaluate visual MetaSounds DSP node graphs (oscillators, biquads, ADSR, Schroeder reverb, granular, adaptive stems) to stereo PCM.",
            strict_schema_for::<NativeMetasoundsDspArgs>(false),
        );
        push(
            "native_gameplay_systems",
            "Drive Gameplay Ability System (GAS), visual StateTree/Behavior Trees, and 100k+ agent Mass Crowd SoA simulation.",
            strict_schema_for::<NativeGameplaySystemsArgs>(false),
        );
        push(
            "native_etas_network",
            "Drive Sentience-Interactive ETAS Protocol v11 tickless event-time authoritative multiplayer, authenticated datagrams, multi-shard handoffs, Hilbert zones, and idempotent custody.",
            strict_schema_for::<NativeEtasNetworkArgs>(false),
        );
        push(
            "native_insights_profiler",
            "Capture Unreal Insights-class CPU/GPU/VRAM frame telemetry and export Chrome Trace JSON or CSV.",
            strict_schema_for::<NativeInsightsProfilerArgs>(false),
        );
        push(
            "native_starter_vault",
            "Browse 12 procedural PBR/Substrate materials, generate/spawn 10 procedural meshes, and load 5 playable genre project templates.",
            strict_schema_for::<NativeStarterVaultArgs>(false),
        );
        push(
            "native_platform_export",
            "Run preflight checks and stage 1-click cross-platform exports for Windows, Linux, macOS, WebGPU/WASM, Android, and iOS.",
            strict_schema_for::<NativePlatformExportArgs>(false),
        );
        push(
            "native_character_ai",
            "Drive 52-channel FACS morphs, AnimStateMachine, foot IK, CharacterController, AiPerception, and BehaviorTree.",
            strict_schema_for::<NativeCharacterAiArgs>(false),
        );
        push(
            "native_physics_advanced",
            "Step JointSolver constraints, VehicleRig suspension, CCD sweeps, and box fracture.",
            strict_schema_for::<NativePhysicsAdvancedArgs>(false),
        );
        {
            let mut s = strict_schema_for::<NativeGpuParticlesArgs>(false);
            set_num_bounds(&mut s, "count", Some(0.0), Some(262_144.0));
            push(
                "native_gpu_particles",
                "Configure compute-driven GPU particles (up to 262,144) and step WaterWakeSim.",
                s,
            );
        }
        push(
            "native_audio_acoustics",
            "Run binaural HRTF spatialization, AcousticWorld occlusion, ReverbZone, and IMA-ADPCM.",
            strict_schema_for::<NativeAudioAcousticsArgs>(false),
        );
        push(
            "native_netcode_sim",
            "Simulate authoritative server ticks, client prediction, lag-comp rewind, and interest management.",
            strict_schema_for::<NativeNetcodeSimArgs>(false),
        );
        push(
            "native_ui_hud",
            "Build and lay out anchored HUD widgets, gamepad focus, LocaleTable, and ColorblindMode.",
            strict_schema_for::<NativeUiHudArgs>(false),
        );
        push(
            "native_cook_and_package",
            "Cook PBR textures to BC7 Mode 6, pack into .apak, and export standalone package.",
            strict_schema_for::<NativeCookPackageArgs>(false),
        );
        push(
            "native_live_profiler",
            "Return live CPU/GPU/VRAM telemetry, bindless/Hi-Z/VisBuffer/VTex/BLAS-refit metrics, and adapter info.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "native_agent_build_game",
            "One-shot playable game builder: terrain, foliage, UnifiedScene entities, lights, Blueprint, Sequencer, AI, HUD, and render.",
            strict_schema_for::<NativeAgentBuildGameArgs>(false),
        );
        push(
            "native_shooter_step",
            "Step tactical shooter ballistics, recoil, lag-comp timeline, and squad AI.",
            strict_schema_for::<NativeShooterStepArgs>(false),
        );
        push(
            "native_fire_weapon",
            "Fire or reload tactical weapon with ballistics and lag-compensated hit-reg.",
            strict_schema_for::<NativeFireWeaponArgs>(false),
        );
        push(
            "native_survival_step",
            "Step open-world survival thermoregulation, vitals, crafting, and wildlife AI.",
            strict_schema_for::<NativeSurvivalStepArgs>(false),
        );
        push(
            "native_survival_build",
            "Place or damage lattice base-building pieces with structural stability.",
            strict_schema_for::<NativeSurvivalBuildArgs>(false),
        );
        // Data-driven definitions, transactional inventory, and lattice building tools
        push(
            "defs_load",
            "Load and watch a content-pack directory of JSON definitions.",
            strict_schema_for::<crate::data_building_tools::DefsLoadArgs>(false),
        );
        push(
            "defs_list",
            "List loaded definition records, optionally filtered by kind, prefix, or tunability.",
            strict_schema_for::<crate::data_building_tools::DefsListArgs>(false),
        );
        push(
            "defs_get",
            "Get a full definition record by kind and stable string ID.",
            strict_schema_for::<crate::data_building_tools::DefsGetArgs>(false),
        );
        push(
            "defs_validate",
            "Validate a content-pack directory (or the currently loaded pack) with file/record/field errors.",
            strict_schema_for::<crate::data_building_tools::DefsValidateArgs>(false),
        );
        push(
            "defs_set_field",
            "Live-edit one field on a loaded definition record (validated before commit).",
            strict_schema_for::<crate::data_building_tools::DefsSetFieldArgs>(false),
        );
        push(
            "defs_reload",
            "Atomically hot-reload the watched content-pack directory (broken files rejected, old values kept).",
            strict_schema_for::<crate::data_building_tools::DefsReloadArgs>(false),
        );
        push(
            "defs_explain",
            "Explain which file, record, and live override a live definition value came from.",
            strict_schema_for::<crate::data_building_tools::DefsExplainArgs>(false),
        );
        push(
            "inventory_create",
            "Create a slot inventory container (player, crate, station, vehicle, drop bag).",
            strict_schema_for::<crate::data_building_tools::InventoryCreateArgs>(false),
        );
        push(
            "inventory_grant",
            "Atomically grant items into a container by stable item_id.",
            strict_schema_for::<crate::data_building_tools::InventoryGrantArgs>(false),
        );
        push(
            "inventory_transfer",
            "Atomically move, split, merge, transfer, drop, or pick up inventory items.",
            strict_schema_for::<crate::data_building_tools::InventoryTransferArgs>(false),
        );
        push(
            "inventory_inspect",
            "Inspect one container or all containers, weights, and world item totals.",
            strict_schema_for::<crate::data_building_tools::InventoryInspectArgs>(false),
        );
        push(
            "craft_execute",
            "Craft a recipe transactionally drawing inputs from containers within radius.",
            strict_schema_for::<crate::data_building_tools::CraftExecuteArgs>(false),
        );
        push(
            "build_preview",
            "Preview placement of a lattice building piece and report valid or exact failure reasons.",
            strict_schema_for::<crate::data_building_tools::BuildPlaceArgs>(false),
        );
        push(
            "build_place",
            "Place a lattice building piece or ghost, paying materials from inventories.",
            strict_schema_for::<crate::data_building_tools::BuildPlaceArgs>(false),
        );
        push(
            "build_upgrade",
            "Upgrade a placed building piece in place to a higher tier with atomic material swap.",
            strict_schema_for::<crate::data_building_tools::BuildUpgradeArgs>(false),
        );
        push(
            "build_damage",
            "Damage a building piece directly or simulate generic sky/intensity hazards.",
            strict_schema_for::<crate::data_building_tools::BuildDamageArgs>(false),
        );
        push(
            "build_repair",
            "Repair a damaged building piece paying proportional materials from inventories.",
            strict_schema_for::<crate::data_building_tools::BuildRepairArgs>(false),
        );
        push(
            "build_remove",
            "Demolish a placed building piece with 100% material refund and stability check.",
            strict_schema_for::<crate::data_building_tools::BuildRemoveArgs>(false),
        );
        push(
            "build_inspect_stability",
            "Inspect structural stability, storeys, cantilever, creaking timers, and shelter closure.",
            strict_schema_for::<crate::data_building_tools::BuildInspectStabilityArgs>(false),
        );
        push(
            "build_place_station",
            "Place a crafting/utility station (e.g. stove, workbench, repair core) checking placement rules.",
            strict_schema_for::<crate::data_building_tools::BuildPlaceStationArgs>(false),
        );
        push(
            "build_step",
            "Advance building creaking collapse timers into physics debris and material piles.",
            strict_schema_for::<crate::data_building_tools::BuildStepArgs>(false),
        );
        push(
            "native_human_ai_step",
            "Step human physiology, acoustic localization, shelter-seeking, and skeletal pose drivers.",
            strict_schema_for::<NativeHumanAiStepArgs>(false),
        );
        push(
            "native_generate_pbr_building",
            "Synthesize multi-material PBR architecture with tileable Albedo+Normal+MR maps.",
            strict_schema_for::<NativeGeneratePbrBuildingArgs>(false),
        );
        push(
            "native_spawn_photoreal_item",
            "Synthesize and inspect tileable photoreal PBR material texture sets.",
            strict_schema_for::<NativeSpawnPhotorealItemArgs>(false),
        );
        push(
            "native_vr_configure",
            "Configure OpenXR 1.1 VR headset preset, IPD, foveated rendering, and probe runtime.",
            strict_schema_for::<NativeVrConfigureArgs>(false),
        );
        push(
            "native_vr_step",
            "Step 6-DOF VR HMD prediction, stereo eyes, hand skeletons, and teleport arc.",
            strict_schema_for::<NativeVrStepArgs>(false),
        );
        push(
            "native_vr_render_stereo",
            "Render a dual-eye asymmetric OpenXR stereo pair through the GPU VR Optics Compositor.",
            strict_schema_for::<NativeVrRenderStereoArgs>(false),
        );
        push(
            "native_engine_introspect",
            "Return complete God-View snapshot of live engine state, camera, scene, animation, and schemas.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "native_ultra_render_config",
            "Configure Path Tracer, RT Glossy Reflections (SVGF), Volumetric RT God-Rays, RTAO, and CineCamera AgX Post.",
            strict_schema_for::<NativeUltraRenderConfigArgs>(false),
        );
        push(
            "native_set_graphics_preset",
            "Apply one-click graphics preset (ultra_cinema|path_tracer|high_rt|balanced|performance), Physical Sky, CineCamera post, and Upscaler/FrameGen.",
            strict_schema_for::<NativeSetGraphicsPresetArgs>(false),
        );
        push(
            "native_graphics_capabilities",
            "Inspect hardware ray tracing, active graphics preset, and detected DLSS 3.10 / FSR 2.4 / XeSS 3.0 / TSR upscaler SDKs.",
            strict_schema_for::<NativeGraphicsCapabilitiesArgs>(false),
        );
        push(
            "native_load_template",
            "Load a built-in starter game template (photoreal_showcase|fps_arena|third_person_action|open_world_survival|top_down_rpg).",
            strict_schema_for::<NativeLoadTemplateArgs>(false),
        );
        push(
            "native_export_standalone",
            "Package active UnifiedScene into a standalone game folder (.apak + aether-player binary + launcher + manifest).",
            strict_schema_for::<NativeExportStandaloneArgs>(false),
        );
        push(
            "native_meshlet_streaming_stats",
            "Query or configure virtualized 64KB Meshlet DAG LRU page streaming VRAM budget and residency stats.",
            strict_schema_for::<NativeMeshletStreamingStatsArgs>(false),
        );
        push(
            "native_plugins_list",
            "List plugins (static, native) with version, tier, state, granted capabilities, signature, tick and reload stats, plus the tools plugins registered.",
            strict_schema_for::<EmptyArgs>(false),
        );
        push(
            "native_plugins_reload",
            "Discover plugin folders and native .dll/.so/.dylib libraries, activate them in dependency order, and hot-reload (state preserved) one plugin by id or every plugin whose binary changed.",
            strict_schema_for::<NativePluginsReloadArgs>(false),
        );
        push(
            "native_plugins_enable",
            "Enable a plugin for the project (persisted in aether-plugins.json) and activate it and its dependencies.",
            strict_schema_for::<NativePluginsToggleArgs>(false),
        );
        push(
            "native_plugins_disable",
            "Disable a plugin for the project (persisted) and stop it together with every plugin that depends on it.",
            strict_schema_for::<NativePluginsToggleArgs>(false),
        );
        push(
            "native_plugin_call",
            "Run an agent tool that a plugin registered, with JSON arguments; the plugin may read and write the scene within its granted capabilities.",
            strict_schema_for::<NativePluginCallArgs>(false),
        );
        push(
            "native_anim_editor",
            "Control AAA Animation Editor (presets, keyframes, notifies, state machines, IK, 52 FACS, retargeting) and sync pose to GPU skinning.",
            strict_schema_for::<NativeAnimEditorArgs>(false),
        );
        push(
            "native_port_project",
            "Port Unity or Unreal project directory or uploaded bundle into Aether.",
            strict_schema_for::<NativePortProjectArgs>(false),
        );
        push(
            "native_ai_accounts",
            "Manage sign-in, masked credentials, and credit balances for 11 AI/asset providers.",
            strict_schema_for::<NativeAiAccountsArgs>(false),
        );
        push(
            "native_ai_generate_asset",
            "Generate 3D models, textures, skyboxes, or SFX via BYOK providers and optionally poll, download, and import to GPU/scene.",
            strict_schema_for::<NativeAiGenerateAssetArgs>(false),
        );
        push(
            "native_ai_poll_asset",
            "Poll an async BYOK asset generation job, download its artifact (.glb/.wav/.hdr), and optionally import it into UnifiedScene and GPU.",
            strict_schema_for::<NativeAiPollAssetArgs>(false),
        );
        push(
            "native_ai_agent_chat",
            "Run multi-turn stateful in-editor AI agentic chat with engine introspection, tool-call loop, and begin_tx/commit/rollback safety.",
            strict_schema_for::<NativeAiAgentChatArgs>(false),
        );
        push(
            "native_ai_chat_session",
            "Create, list, inspect, clear, abort, rollback, or delete persistent multi-turn agentic chat sessions.",
            strict_schema_for::<NativeAiChatSessionArgs>(false),
        );
        push(
            "native_license",
            "Inspect or activate a signed proprietary Aether Engine offline license lease.",
            strict_schema_for::<NativeLicenseArgs>(false),
        );
        push(
            "native_pick_object",
            "GPU Object-ID picking at pixel (x, y) returning resolved entity_id or null on miss.",
            strict_schema_for::<NativePickObjectArgs>(false),
        );
        push(
            "native_set_gizmo",
            "Configure the in-pass 3D editor transform gizmo (translate, rotate, scale, or none).",
            strict_schema_for::<NativeSetGizmoArgs>(false),
        );
        push(
            "native_gizmo_drag",
            "Apply a snapped or continuous 3D gizmo drag delta to the target entity inside a UnifiedScene transaction.",
            strict_schema_for::<NativeGizmoDragArgs>(false),
        );
        push(
            "native_gizmo",
            "Configure, ray-hit test, or drag the 3D editor transform gizmo safely.",
            strict_schema_for::<NativeGizmoArgs>(false),
        );
        push(
            "native_visbuffer_config",
            "Configure MicroMesh Cluster DAG LOD, Visibility Buffer R32Uint pass, and 2-pass Hi-Z culling.",
            strict_schema_for::<NativeVisbufferConfigArgs>(false),
        );
        push(
            "native_vtex_config",
            "Configure Bindless Virtual Texturing (UDIM, BC6H/BC7, VRAM budget) and stream UDIM resident pages.",
            strict_schema_for::<NativeVtexConfigArgs>(false),
        );
        push(
            "native_vtex_bind_udim",
            "Validate and bind a UDIM texture tile (1001..=1099 or u,v grid) in Bindless Virtual Texturing.",
            strict_schema_for::<NativeVtexBindUdimArgs>(false),
        );
        push(
            "native_script",
            "Compile, hot-reload, inspect, call, or fuel-guarded evaluate Aether bytecode scripts attached to UnifiedScene with live world/physics/game-var bindings.",
            strict_schema_for::<NativeScriptArgs>(false),
        );
        push(
            "native_behavior_tree",
            "Validate/tick BehaviorTree (with cycle detection) and score utility AI actions.",
            strict_schema_for::<NativeBehaviorTreeArgs>(false),
        );
        push(
            "upload_skinning_frame",
            "Upload bone palette and 52 ARKit blendshape morph weights for GPU compute skinning and dynamic BLAS refit.",
            strict_schema_for::<UploadSkinningFrameArgs>(false),
        );
        push(
            "native_material_graph",
            "Build and compile a MaterialGraph across WGSL/SPIR-V/HLSL/DXIL and optionally bind to a preview entity.",
            strict_schema_for::<NativeMaterialGraphArgs>(false),
        );
        push(
            "compile_material_graph",
            "Compile a MaterialGraph shader (SubsurfaceSkin, MarschnerHair, ClothSheen, Clearcoat, Water) to WGSL/HLSL/DXIL/SPIR-V.",
            strict_schema_for::<NativeMaterialGraphArgs>(false),
        );
        push(
            "native_motion_matching",
            "Build/query/step the Pose & Trajectory Motion Matching database safely with optional bone masks.",
            strict_schema_for::<NativeMotionMatchingArgs>(false),
        );
        push(
            "native_navmesh_carve",
            "Bake 3D Recast NavMesh, dynamically carve/uncarve AABB obstacles, and query carved 3D paths.",
            strict_schema_for::<NativeNavmeshCarveArgs>(false),
        );
        push(
            "native_nav_bake",
            "Bake 3D Recast NavMesh from UnifiedScene, carve dynamic obstacles, and find 3D paths.",
            strict_schema_for::<NativeNavmeshCarveArgs>(false),
        );
        push(
            "native_asset_registry",
            "Resolve, inspect, validate, register, or rebuild index for persistent 128-bit UUID .aether.meta sidecars.",
            strict_schema_for::<NativeAssetRegistryArgs>(false),
        );
        push(
            "native_asset_meta",
            "Alias for native_asset_registry: inspect, validate, or resolve .aether.meta UUID sidecars.",
            strict_schema_for::<NativeAssetRegistryArgs>(false),
        );
        push(
            "native_hot_reload",
            "Watch asset/shader directories via notify and inspect live debounced asset/WGSL hot-reload status.",
            strict_schema_for::<NativeHotReloadArgs>(false),
        );
        push(
            "hot_reload_status",
            "Alias for native_hot_reload: watch directories or poll hot-reload status.",
            strict_schema_for::<NativeHotReloadArgs>(false),
        );
        push(
            "narrative_load_story",
            "Load a compiled .ink.json or .yarn story into UnifiedScene.narrative and start the DialogueRunner.",
            strict_schema_for::<NarrativeLoadStoryArgs>(false),
        );
        push(
            "narrative_choose",
            "Select a dialogue choice by zero-based index in the active DialogueRunner.",
            strict_schema_for::<NarrativeChooseArgs>(false),
        );
        push(
            "narrative_get_state",
            "Return the current DialogueRunner node, speaker, text, choices, variables, and QuestGraph statuses.",
            strict_schema_for::<NarrativeGetStateArgs>(false),
        );
        push(
            "native_narrative",
            "Unified narrative authoring & runtime tool for .ink.json/.yarn stories, DialogueRunner stepping, QuestGraph, and LocaleTable.",
            strict_schema_for::<NativeNarrativeArgs>(false),
        );
        push(
            "native_quest",
            "Inspect, add, link (DAG cycle-checked), or advance quests in UnifiedScene.narrative.quests.",
            strict_schema_for::<NativeQuestArgs>(false),
        );
        push(
            "native_locale",
            "Inspect, switch, insert, import, or export LocaleTable entries as CSV or JSON.",
            strict_schema_for::<NativeLocaleArgs>(false),
        );
        push(
            "native_vo_generate",
            "Generate -20 LUFS local Kokoro-82M + faster-whisper VO WAV and 52-FACS lip-sync JSON via scripts/vo_facs_worker.py.",
            strict_schema_for::<NativeVoGenerateArgs>(false),
        );
        push(
            "native_crash_test",
            "Write deterministic sentry-minidump crash artifacts (.json with WorldHash/TxId/seed + .dmp) for crash-capture verification.",
            strict_schema_for::<NativeCrashTestArgs>(false),
        );
        push(
            "rebuild_nav",
            "Rebuild the navigation mesh using LaneBake or rerecast + polyanya.",
            strict_schema_for::<RebuildNavArgs>(false),
        );
        push(
            "navmesh_path",
            "Find a navigation mesh path from (fx, fy, fz) to (tx, ty, tz).",
            strict_schema_for::<NavmeshPathArgs>(false),
        );
        push(
            "native_greybox",
            "Build native Rust greybox/CSG brushes (box, ramp, stairs, arch, cylinder, room with doorways, spline), export GLB, and register parry3d colliders.",
            strict_schema_for::<NativeGreyboxArgs>(false),
        );
        push(
            "native_pack_atlas",
            "Pack PNG/WebP/TGA/JPEG UI icons or sprites into a MaxRects BSSF texture atlas PNG with border extrusion and UV JSON manifest.",
            strict_schema_for::<NativePackAtlasArgs>(false),
        );
        push(
            "native_import_ptex",
            "Import a Material Maker .ptex procedural PBR material graph into UnifiedScene.materials with .aether.meta UUID.",
            strict_schema_for::<NativeImportPtexArgs>(false),
        );
        push(
            "native_save_slot",
            "Atomically save, load, list, verify (SHA-256), or delete versioned game save slots bundling UnifiedScene, NarrativeState, and InputProfile.",
            strict_schema_for::<NativeSaveSlotArgs>(false),
        );
        push(
            "native_input_profile",
            "Inspect, rebind keyboard/mouse/gamepad actions, tune deadzone/response curve, or persist InputProfile JSON.",
            strict_schema_for::<NativeInputProfileArgs>(false),
        );
        push(
            "native_ai_orchestrate_asset",
            "1-click AI asset-to-scene orchestrator with 16 GB VRAM RT guard, glTF-Validator, the game-ready gate (normalize, topology, auto LOD, convex collision hulls, UV2, delight, rig), project rules, .aether.meta provenance with licence restrictions, and atomic rollback. Failures carry coded diagnostics with fixes.",
            strict_schema_for::<NativeAiOrchestrateAssetArgs>(false),
        );

        // 2. M3.2 Transactional, `.aether`, Undo/Redo, & Multi-Mode Diagnostic Capture Tools
        push(
            "begin_tx",
            "Begin an atomic transactional edit (supports nested savepoints) over UnifiedScene and host state.",
            strict_schema_for::<BeginTxArgs>(false),
        );
        push(
            "commit",
            "Commit the topmost active scene transaction and record a single grouped UndoEntry.",
            strict_schema_for::<TxIdArgs>(false),
        );
        push(
            "rollback",
            "Roll back an open scene transaction, atomically restoring UnifiedScene, world_hash, and GPU buffers.",
            strict_schema_for::<TxIdArgs>(false),
        );
        push(
            "capture_diagnostic",
            "Capture one or more diagnostic render modes (beauty, albedo, lighting_heatmap, depth, wireframe) across custom camera angles without mutating active camera state.",
            strict_schema_for::<CaptureDiagnosticArgs>(false),
        );
        push(
            "native_save_aether",
            "Save the canonical UnifiedScene to the diffable text-native .aether format.",
            strict_schema_for::<PathRequiredArgs>(false),
        );
        push(
            "native_load_aether",
            "Load a text-native .aether scene file into UnifiedScene and sync to GPU.",
            strict_schema_for::<PathRequiredArgs>(false),
        );
        push(
            "save_aether_scene",
            "Alias for native_save_aether: save UnifiedScene to a .aether text file.",
            strict_schema_for::<PathRequiredArgs>(false),
        );
        push(
            "load_aether_scene",
            "Alias for native_load_aether: load a .aether text file into UnifiedScene and sync to GPU.",
            strict_schema_for::<PathRequiredArgs>(false),
        );
        push(
            "unified_undo",
            "Deprecated: use ed_undo, the editor history that covers every editor command. This older stack only holds begin_tx/commit transactions, with their lights, sky and GPU state.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "unified_redo",
            "Deprecated: use ed_redo. Redoes the last unified_undo of the older transaction stack.",
            strict_schema_for::<EmptyArgs>(true),
        );

        // 3. Semantic Spatial Placement & Playtest Critic Tools (wired directly to UnifiedScene + GPU)
        push(
            "place_on_ground",
            "Drop an entity flush onto supporting floor/terrain geometry using physics raycast & BVH.",
            strict_schema_for::<PlaceOnGroundArgs>(false),
        );
        push(
            "snap_against_wall",
            "Snap an entity flush against the nearest or specified wall collider along a direction.",
            strict_schema_for::<SnapAgainstWallArgs>(false),
        );
        push(
            "fill_room_layout",
            "Populate a bounded room interior with non-overlapping furniture/props while preserving walkable NavMesh corridors.",
            strict_schema_for::<FillRoomLayoutArgs>(false),
        );
        {
            let mut s = strict_schema_for::<KeepWalkableClearanceArgs>(false);
            set_num_bounds(&mut s, "min_clearance_radius", Some(0.0), Some(100.0));
            set_num_bounds(&mut s, "min_width", Some(0.0), Some(100.0));
            set_num_bounds(&mut s, "min_width_m", Some(0.0), Some(100.0));
            set_num_bounds(&mut s, "clearance", Some(0.0), Some(100.0));
            set_num_bounds(&mut s, "min_clearance", Some(0.0), Some(100.0));
            set_num_bounds(&mut s, "min_clearance_m", Some(0.0), Some(100.0));
            set_num_bounds(&mut s, "radius", Some(0.0), Some(100.0));
            push(
                "keep_walkable_clearance",
                "Verify or clear a walkable Recast NavMesh3D corridor between start and goal/end.",
                s,
            );
        }
        push(
            "frame_camera_on_actor",
            "Frame the active viewport camera cleanly on a target actor/entity without occlusion.",
            strict_schema_for::<FrameCameraOnActorArgs>(false),
        );
        push(
            "audit_overlaps",
            "Audit all entities for collider interpenetration overlaps and report penetration depths.",
            strict_schema_for::<AuditOverlapsArgs>(false),
        );
        push(
            "playtest_critic",
            "Run closed-loop NavMesh3D/PhysicsWorld/CharacterController playtest verification and/or failure-to-repair plan generation.",
            strict_schema_for::<PlaytestCriticArgs>(false),
        );
        crate::agent_eyes::register_eyes_and_proof_schemas(&mut push);
        crate::ui_input_audio_tools::register_ui_input_audio_schemas(&mut push);
        crate::agent_world::register_world_tools_schemas(&mut push);

        // 4. Core typed `aether-agent` ToolRuntime tools
        push(
            "boot_playable",
            "Boot a playable 3D Aether world in one call from a high-level goal prompt or scene name.",
            strict_schema_for::<BootPlayableArgs>(false),
        );
        push(
            "spawn",
            "Spawn a 3D entity (monolith, crystal, orb, tower, knot, spire, arch, drone) in the live world.",
            strict_schema_for::<SpawnArgs>(false),
        );
        push(
            "observe",
            "Return compact token-minimal world entity state for agent reasoning.",
            strict_schema_for::<ObserveArgs>(false),
        );
        push(
            "set_transform",
            "Update an entity transform (position, yaw, scale) in the runtime world.",
            strict_schema_for::<SetTransformArgs>(false),
        );
        push(
            "despawn",
            "Despawn a runtime entity by ID.",
            strict_schema_for::<DespawnArgs>(false),
        );
        push(
            "clear",
            "Clear all runtime world entities.",
            strict_schema_for::<ClearArgs>(false),
        );
        push(
            "world_hash",
            "Return deterministic world hash over entity transforms and materials.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "undo_checkpoint",
            "Create a runtime world undo checkpoint with a label.",
            strict_schema_for::<UndoCheckpointArgs>(false),
        );
        push(
            "undo",
            "Restore the previous runtime world undo checkpoint. Not the editor history; scene edits are undone with ed_undo.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "undo_status",
            "Inspect runtime world undo checkpoint stack depth.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "sim_pause",
            "Pause or unpause runtime simulation stepping.",
            strict_schema_for::<SimPauseArgs>(false),
        );
        push(
            "sim_resume",
            "Resume runtime simulation stepping.",
            strict_schema_for::<EmptyArgs>(true),
        );
        push(
            "sim_step",
            "Advance the unified simulation by N seconds using a fixed-timestep accumulator (FIXED_DT = 1/60 s, carrying remainder between calls; input -> scripts & logic graph -> character controller & ParryPhysicsWorld -> gameplay state & ToolRuntime subsystems -> renderer sync).",
            strict_schema_for::<SimStepArgs>(false),
        );
        push(
            "set_control_mode",
            "Switch pawn control mode ('fly' or 'character') and optionally set declared horizontal player movement speed (m/s).",
            strict_schema_for::<SetControlModeArgs>(false),
        );
        push(
            "run_plan",
            "Plan or execute a multi-step sequence of agent tool calls.",
            strict_schema_for::<RunPlanArgs>(false),
        );
        push(
            "set_material",
            "Assign a named PBR material preset to a runtime entity.",
            strict_schema_for::<SetMaterialArgs>(false),
        );
        push(
            "set_mood",
            "Set the atmosphere/lighting mood preset.",
            strict_schema_for::<SetMoodArgs>(false),
        );
        push(
            "set_camera",
            "Set runtime world camera position and yaw/pitch.",
            strict_schema_for::<SetCameraArgs>(false),
        );
        push(
            "set_quality",
            "Set quality tier (auto, fast, balanced, ultra).",
            strict_schema_for::<SetQualityArgs>(false),
        );
        push(
            "load_scene",
            "Load a built-in named playable scene preset.",
            strict_schema_for::<LoadSceneArgs>(false),
        );
        push(
            "ping",
            "Lightweight liveness ping returning protocol version.",
            strict_schema_for::<EmptyArgs>(true),
        );

        // PIPELINE HOOK: see pipeline_tools.rs
        push(
            "asset_inspect",
            "Inspect one asset: triangles, vertices, materials, textures, LODs, bounds, import settings, derived key. Returns the same aether.asset.v1 document as `aether-asset inspect --json`.",
            strict_schema_for::<crate::pipeline_tools::AssetInspectArgs>(false),
        );
        push(
            "asset_validate",
            "Validate a project, folder or asset against the project rules (budgets, naming, PBR, mesh hygiene, references). Returns coded diagnostics with fixes.",
            strict_schema_for::<crate::pipeline_tools::AssetValidateArgs>(false),
        );
        push(
            "asset_fix",
            "Apply the auto fixes that validation names (drop degenerate triangles, rescale, rotate up axis, LODs, collision). dry_run shows the changes and writes nothing.",
            strict_schema_for::<crate::pipeline_tools::AssetFixArgs>(false),
        );
        push(
            "asset_plan",
            "List what import, validate and cook would do for a project, with content hashes and the set of changed assets.",
            strict_schema_for::<crate::pipeline_tools::AssetPlanArgs>(false),
        );
        push(
            "asset_gameready",
            "Run the game-ready gate on a mesh: normalize scale and pivot, topology report, budget LOD, convex collision hulls, lightmap UV2, baked-light check, rig check.",
            strict_schema_for::<crate::pipeline_tools::AssetGameReadyArgs>(false),
        );
        push(
            "asset_cook",
            "Cook a folder or asset into a verified pak with the aether-cook executable. Incremental: unchanged assets come from the derived-data cache.",
            strict_schema_for::<crate::pipeline_tools::AssetCookArgs>(false),
        );

        // QUEST HOOK: see quest_tools.rs
        push(
            "quest_snapshot",
            "Read the whole live quest world: flags, players, quests and Director, optionally with definitions and the edit schema.",
            strict_schema_for::<crate::quest_tools::QuestSnapshotArgs>(false),
        );

        push(
            "quest_edit",
            "Apply one live edit to flags, quests, the Director or the definitions of the session quest world, and optionally save definitions to files.",
            strict_schema_for::<crate::quest_tools::QuestEditArgs>(false),
        );

        push(
            "quest_load",
            "Load quest packs and Director tuning (project-relative .json files or inline JSON) into the session quest world; validated as a whole.",
            strict_schema_for::<crate::quest_tools::QuestLoadArgs>(false),
        );

        push(
            "quest_reload",
            "Re-read watched quest and Director files that changed; invalid files leave the running definitions untouched.",
            strict_schema_for::<EmptyArgs>(true),
        );

        push(
            "quest_inspect",
            "Read loaded quests, running instances with objective progress, and players of the session quest world.",
            strict_schema_for::<crate::quest_tools::QuestInspectArgs>(false),
        );

        push(
            "quest_advance",
            "Feed gameplay events and a simulated world into the session quest world and let time pass; returns quest, Director and flag changes.",
            strict_schema_for::<crate::quest_tools::QuestAdvanceArgs>(false),
        );

        push(
            "quest_control",
            "Start, advance, fail or reset a quest instance of the session quest world.",
            strict_schema_for::<crate::quest_tools::QuestControlArgs>(false),
        );

        push(
            "world_flags",
            "Read, write and diff typed world flags and counters of the session quest world.",
            strict_schema_for::<crate::quest_tools::WorldFlagsArgs>(false),
        );

        push(
            "director_inspect",
            "Read the encounter Director: tension groups, events, tracked agents.",
            strict_schema_for::<EmptyArgs>(true),
        );

        push(
            "director_control",
            "Request an encounter or set the Director tier, difficulty or tension.",
            strict_schema_for::<crate::quest_tools::DirectorControlArgs>(false),
        );

        push(
            "quest_save",
            "Save flags, quest progress and Director state of the session quest world to a .questsave file inside the project folder.",
            strict_schema_for::<crate::quest_tools::QuestFileArgs>(false),
        );

        push(
            "quest_restore",
            "Restore a .questsave file written by quest_save; the same definitions must be loaded first.",
            strict_schema_for::<crate::quest_tools::QuestFileArgs>(false),
        );

        // Every editor command, as `ed_<name>`, with a schema derived from the command registry.
        for spec in crate::editor_commands::all() {
            let name: &'static str = Box::leak(
                format!("{}{}", crate::editor_commands::TOOL_PREFIX, spec.name).into_boxed_str(),
            );
            let schema: RootSchema =
                serde_json::from_value(crate::editor_commands::args_schema(spec))
                    .expect("editor command schema");
            push(name, &format!("Editor: {}", spec.doc), schema);
        }

        // 5. All remaining unique `ToolRuntime` tools from `aether_agent::NATIVE_DONE`
        for &tool_name in NATIVE_DONE {
            push(
                tool_name,
                &format!("Execute Aether Agent runtime tool '{tool_name}'."),
                open_object_schema(),
            );
        }

        let by_name = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.to_string(), i))
            .collect();

        Self { entries, by_name }
    }
}

// ============================================================================
// Deterministic RootSchema Validator (Draft-07)
// ============================================================================

fn format_domain_validation_error(tool: &str, err: String) -> String {
    if let Some(formatted) = crate::agent_eyes::format_eyes_validation_error(tool, err.clone()) {
        return formatted;
    }
    if let Some(formatted) = crate::agent_world::format_world_validation_error(tool, err.clone()) {
        return formatted;
    }
    if err.contains("at $.render_scale") {
        return format!("render scale out of range [0.5, 1.0]: {err}");
    }
    if err.contains("at $.tone_map") {
        return format!("invalid tone_map: {err}");
    }
    if err.contains("at $.action") {
        match tool {
            "native_scene_graph" => return format!("unknown native_scene_graph action: {err}"),
            "native_ai_accounts" => return format!("unknown native_ai_accounts action: {err}"),
            "native_survival_build" => return format!("unknown native_survival_build action: {err}"),
            "native_anim_editor" => return format!("unknown native_anim_editor action: {err}"),
            "native_blueprint_graph" => {
                return format!("unknown native_blueprint_graph action: {err}");
            }
            "native_terrain_foliage" => {
                return format!("unknown native_terrain_foliage action: {err}");
            }
            "native_port_project" => return format!("unknown native_port_project action: {err}"),
            _ => {}
        }
    }
    if tool == "native_terrain_foliage" && err.contains("at $.brush") {
        return format!("unknown terrain brush: {err}");
    }
    if tool == "native_port_project" && err.contains("at $.engine") {
        return format!("unsupported project engine hint: {err}");
    }
    err
}

fn validate_against_root(tool: &str, val: &Value, root: &RootSchema) -> Result<(), String> {
    if !val.is_object() {
        return Err(format!(
            "invalid arguments for tool '{tool}': expected JSON object"
        ));
    }
    validate_schema_object(tool, "$", val, &root.schema, &root.definitions)
}

fn validate_schema(
    tool: &str,
    path: &str,
    val: &Value,
    schema: &Schema,
    defs: &schemars::Map<String, Schema>,
) -> Result<(), String> {
    match schema {
        Schema::Bool(true) => Ok(()),
        Schema::Bool(false) => Err(format!("tool '{tool}' rejected value at {path}")),
        Schema::Object(so) => validate_schema_object(tool, path, val, so, defs),
    }
}

fn resolve_ref<'a>(
    reference: &str,
    defs: &'a schemars::Map<String, Schema>,
) -> Option<&'a Schema> {
    let key = reference
        .strip_prefix("#/definitions/")
        .or_else(|| reference.strip_prefix("#/$defs/"))?;
    defs.get(key)
}

fn matches_type(val: &Value, ty: InstanceType) -> bool {
    match ty {
        InstanceType::Null => val.is_null(),
        InstanceType::Boolean => val.is_boolean(),
        InstanceType::String => val.is_string(),
        InstanceType::Array => val.is_array(),
        InstanceType::Object => val.is_object(),
        InstanceType::Number => val.as_f64().is_some_and(f64::is_finite),
        InstanceType::Integer => {
            if val.is_i64() || val.is_u64() {
                true
            } else if let Some(f) = val.as_f64() {
                f.is_finite() && f.fract() == 0.0
            } else {
                false
            }
        }
    }
}

fn validate_schema_object(
    tool: &str,
    path: &str,
    val: &Value,
    so: &SchemaObject,
    defs: &schemars::Map<String, Schema>,
) -> Result<(), String> {
    if let Some(ref_str) = &so.reference {
        if let Some(target) = resolve_ref(ref_str, defs) {
            validate_schema(tool, path, val, target, defs)?;
        }
    }

    if let Some(sub) = &so.subschemas {
        if let Some(all_of) = &sub.all_of {
            for s in all_of {
                validate_schema(tool, path, val, s, defs)?;
            }
        }
        if let Some(any_of) = &sub.any_of {
            let mut matched = false;
            let mut last_err = None;
            for s in any_of {
                match validate_schema(tool, path, val, s, defs) {
                    Ok(()) => {
                        matched = true;
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !matched {
                return Err(last_err.unwrap_or_else(|| {
                    format!("tool '{tool}' validation failed anyOf at {path}")
                }));
            }
        }
        if let Some(one_of) = &sub.one_of {
            let mut ok_count = 0usize;
            for s in one_of {
                if validate_schema(tool, path, val, s, defs).is_ok() {
                    ok_count += 1;
                }
            }
            if ok_count != 1 {
                return Err(format!(
                    "tool '{tool}' expected exactly 1 oneOf match at {path} (got {ok_count})"
                ));
            }
        }
    }

    if let Some(inst) = &so.instance_type {
        let ok = match inst {
            SingleOrVec::Single(t) => matches_type(val, **t),
            SingleOrVec::Vec(ts) => ts.iter().any(|&t| matches_type(val, t)),
        };
        if !ok {
            return Err(format!(
                "tool '{tool}' invalid type at {path}: expected {inst:?}, got {val}"
            ));
        }
    }

    if let Some(enum_vals) = &so.enum_values {
        if !enum_vals.iter().any(|ev| ev == val) {
            return Err(format!(
                "tool '{tool}' invalid enum value at {path}: got {val}, expected one of {enum_vals:?}"
            ));
        }
    }

    if let Some(f) = val.as_f64() {
        if !f.is_finite() {
            return Err(format!("tool '{tool}' non-finite number at {path}"));
        }
        if let Some(num) = &so.number {
            if let Some(min) = num.minimum {
                if f < min {
                    return Err(format!(
                        "tool '{tool}' value {f} at {path} is below minimum {min}"
                    ));
                }
            }
            if let Some(max) = num.maximum {
                if f > max {
                    return Err(format!(
                        "tool '{tool}' value {f} at {path} exceeds maximum {max}"
                    ));
                }
            }
            if let Some(emin) = num.exclusive_minimum {
                if f <= emin {
                    return Err(format!(
                        "tool '{tool}' value {f} at {path} must be > {emin}"
                    ));
                }
            }
            if let Some(emax) = num.exclusive_maximum {
                if f >= emax {
                    return Err(format!(
                        "tool '{tool}' value {f} at {path} must be < {emax}"
                    ));
                }
            }
        }
    }

    if let (Some(arr), Some(arr_val)) = (val.as_array(), &so.array) {
        if let Some(min_i) = arr_val.min_items {
            if (arr.len() as u32) < min_i {
                return Err(format!(
                    "tool '{tool}' array at {path} has {} items, minimum is {min_i}",
                    arr.len()
                ));
            }
        }
        if let Some(max_i) = arr_val.max_items {
            if (arr.len() as u32) > max_i {
                return Err(format!(
                    "tool '{tool}' array at {path} has {} items, maximum is {max_i}",
                    arr.len()
                ));
            }
        }
        if let Some(items) = &arr_val.items {
            match items {
                SingleOrVec::Single(item_schema) => {
                    for (idx, item) in arr.iter().enumerate() {
                        validate_schema(tool, &format!("{path}[{idx}]"), item, item_schema, defs)?;
                    }
                }
                SingleOrVec::Vec(tuple_schemas) => {
                    for (idx, item) in arr.iter().enumerate() {
                        if let Some(ts) = tuple_schemas.get(idx) {
                            validate_schema(tool, &format!("{path}[{idx}]"), item, ts, defs)?;
                        }
                    }
                }
            }
        }
    }

    if let (Some(map), Some(obj_val)) = (val.as_object(), &so.object) {
        for req_key in &obj_val.required {
            if !map.contains_key(req_key) {
                return Err(format!(
                    "tool '{tool}' missing required field '{req_key}' at {path}"
                ));
            }
        }
        for (k, v) in map {
            let child_path = format!("{path}.{k}");
            if let Some(prop_schema) = obj_val.properties.get(k) {
                validate_schema(tool, &child_path, v, prop_schema, defs)?;
            } else if let Some(add_prop) = &obj_val.additional_properties {
                match add_prop.as_ref() {
                    Schema::Bool(false) => {
                        return Err(format!(
                            "tool '{tool}' unknown field '{k}' at {path} (additionalProperties=false)"
                        ));
                    }
                    Schema::Bool(true) => {}
                    Schema::Object(sub_so) => {
                        validate_schema_object(tool, &child_path, v, sub_so, defs)?;
                    }
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_validation_errors_and_new_tools_match_contracts() {
        let e_scale = McpDispatcher::validate_args("native_render_config", &json!({ "render_scale": 0.1 }))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(e_scale.contains("render scale"), "{e_scale}");

        let e_tm = McpDispatcher::validate_args("native_ultra_render_config", &json!({ "tone_map": "sepia" }))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(e_tm.contains("invalid tone_map"), "{e_tm}");

        let e_sg = McpDispatcher::validate_args("native_scene_graph", &json!({ "action": "bogus" }))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(e_sg.contains("unknown native_scene_graph action"), "{e_sg}");

        let e_brush = McpDispatcher::validate_args("native_terrain_foliage", &json!({ "action": "sculpt", "brush": "nuke" }))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(e_brush.contains("unknown terrain brush"), "{e_brush}");

        let e_eng = McpDispatcher::validate_args("native_port_project", &json!({ "action": "port_dir", "engine": "cryengine" }))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(e_eng.contains("unsupported project engine hint"), "{e_eng}");

        assert!(McpDispatcher::validate_args("native_render_frame", &json!({ "frames": 0 })).is_ok());
        assert!(McpDispatcher::validate_args("native_render_frame", &json!({ "frames": 999 })).is_ok());
        assert!(McpDispatcher::validate_args("native_render_frame", &json!({ "frames": 9999 })).is_err());

        assert!(McpDispatcher::validate_args("native_ui_hud", &json!({ "colorblind_mode": "ultraviolet" })).is_ok());
        assert!(McpDispatcher::validate_args("native_vr_render_stereo", &json!({ "mode": "bogus_mode" })).is_ok());

        assert!(McpDispatcher::validate_args("native_gizmo", &json!({ "action": "configure", "mode": "translate" })).is_ok());
        assert!(McpDispatcher::validate_args("native_vtex_bind_udim", &json!({ "tile": 1001 })).is_ok());
        assert!(McpDispatcher::validate_args("native_script", &json!({ "action": "eval", "source": "on tick { acc = 1; }" })).is_ok());
        assert!(McpDispatcher::validate_args("native_behavior_tree", &json!({ "action": "tick", "tree": {} })).is_ok());
        assert!(McpDispatcher::validate_args("native_audio_load", &json!({ "path": "test.wav" })).is_ok());
        assert!(McpDispatcher::validate_args("native_water_system", &json!({ "action": "configure_ocean", "preset": "storm" })).is_ok());
        assert!(McpDispatcher::validate_args("native_pcg_graph", &json!({ "action": "run_preset", "preset": "city", "seed": 7 })).is_ok());
        assert!(McpDispatcher::validate_args("native_world_partition", &json!({ "action": "bake_hlod", "cell_x": 0, "cell_z": 0 })).is_ok());
        assert!(McpDispatcher::validate_args("native_substrate_material", &json!({ "action": "set_viewmode", "viewmode": "world_normals" })).is_ok());
        assert!(McpDispatcher::validate_args("native_niagara_vfx", &json!({ "action": "step_fluid", "steps": 8 })).is_ok());
        assert!(McpDispatcher::validate_args("native_chaos_scene", &json!({ "action": "fracture", "pieces": 24, "material": "brick" })).is_ok());
        assert!(McpDispatcher::validate_args("native_chaos_scene", &json!({ "action": "step", "bogus": 1 })).is_err());
        assert!(McpDispatcher::validate_args("native_chaos_destruction", &json!({ "action": "apply_impact", "impulse": 500.0 })).is_ok());
        assert!(McpDispatcher::validate_args("native_metahuman_creator", &json!({ "action": "load_archetype", "archetype": "cyber" })).is_ok());
        assert!(McpDispatcher::validate_args("native_hair_groom", &json!({ "action": "step_sim", "steps": 5 })).is_ok());
        assert!(McpDispatcher::validate_args("native_control_rig", &json!({ "action": "solve_ik", "iterations": 6 })).is_ok());
        assert!(McpDispatcher::validate_args("native_cinematics_mrq", &json!({ "action": "evaluate", "time_s": 1.5 })).is_ok());
        assert!(McpDispatcher::validate_args("native_metasounds_dsp", &json!({ "action": "render_stereo", "duration_s": 0.25 })).is_ok());
        assert!(McpDispatcher::validate_args("native_gameplay_systems", &json!({ "action": "step_crowd", "crowd_count": 10000 })).is_ok());
        assert!(McpDispatcher::validate_args("native_etas_network", &json!({ "action": "ingest_and_resolve", "client_id": 1 })).is_ok());
        assert!(McpDispatcher::validate_args("native_insights_profiler", &json!({ "action": "capture_frame", "frame_index": 1 })).is_ok());
        assert!(McpDispatcher::validate_args("native_starter_vault", &json!({ "action": "list_materials" })).is_ok());
        assert!(McpDispatcher::validate_args("native_platform_export", &json!({ "action": "preflight", "target": "webgpu" })).is_ok());
    }
}
