use crate::pak_loader::{CookedHdrEnv, CookedMeshRecord, LoadedPak};
use aether_core::game_audio::cue::AudioProject;
use aether_core::game_audio::mixer::ConcurrencyRule;
use aether_core::game_audio::{GameAudioRuntime, PlayRequest};
use aether_core::script_api::{ScriptDiagnostic, SystemContext, SystemPhase};
use aether_core::physics_parry::ParryPhysicsWorld;
use aether_core::scene::LogicAction;
use aether_core::sim::{
    rebuild_parry_from_scene, resolve_player_entity, step_sim_tick, SimInput, SimRuntimeState,
    SimStepReport, FIXED_DT,
};
use aether_core::weather::WeatherPreset;
use aether_core::world_doc::{
    EntityId, LightKind, MaterialGraphDef, MaterialId, MaterialShaderModel, UnifiedScene,
};
use std::path::Path;
use aether_render::{
    compile_material_graph, HdrEnvironment, Light, MaterialCompileTarget, MaterialEdge,
    MaterialGraph, MaterialGraphHandle, MaterialNode, MaterialNodeKind, MaterialParam,
    MaterialShadingModel, MaterialExtras, PointLight, PsoDiskCache, RenderCameraDef,
    RenderEntityDesc, RenderMaterialDesc, RenderMaterialHandle, RenderMeshAsset, RenderMeshHandle,
    RenderSceneSnapshot, RenderTextureAsset, RenderTextureHandle, RenderWaterVolumeDesc,
    RenderWeatherDesc, Renderer, ShaderBytecodeKind, Vertex, VolumetricCloudsConfig,
    WeatherShaderState,
};
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

/// Environment variable naming the folder scripts are read from.
pub const SCRIPTS_DIR_ENV: &str = "AETHER_SCRIPTS_DIR";

pub struct RuntimeState {
    pub scene: UnifiedScene,
    pub parry: ParryPhysicsWorld,
    pub sim_state: SimRuntimeState,
    pub audio: Arc<Mutex<GameAudioRuntime>>,
    pub hdr_env: Option<CookedHdrEnv>,
    pub shader_keys: Vec<String>,
    meshes: BTreeMap<String, RenderMeshAsset>,
    textures: Vec<RenderTextureAsset>,
    texture_handles_by_name: BTreeMap<String, RenderTextureHandle>,
    registered_mat_graphs: BTreeMap<MaterialId, MaterialGraphHandle>,
    prev_world_matrices: BTreeMap<EntityId, [[f32; 4]; 4]>,
    pub render_alpha: f32,
    extra_tris: Vec<[Vec3; 3]>,
    time_s: f32,
    generation: u64,
    cam_eye: Vec3,
    cam_yaw: f32,
    cam_pitch: f32,
    cam_fov_deg: f32,
}

/// Concurrency group for one-shot sounds started by scripts.
const ONE_SHOT_GROUP: u16 = 60;
/// Most one-shot sounds that may play at once; the oldest is stopped first.
const MAX_ONE_SHOTS: u16 = 32;

impl RuntimeState {
    pub fn from_loaded_pak(pak: Option<&LoadedPak>) -> Self {
        let scene = pak
            .map(|p| p.scene.clone())
            .unwrap_or_else(default_empty_scene);
        Self::from_unified_scene(scene, pak)
    }

    #[allow(dead_code)]
    pub fn from_aether_file(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let scene = UnifiedScene::from_aether_text(&text)
            .map_err(|e| format!("failed to parse '{}': {e}", path.display()))?;
        let mut runtime = Self::from_unified_scene(scene, None);
        // Script paths in the scene are relative to the folder the scene lives in, unless
        // AETHER_SCRIPTS_DIR names another one.
        if std::env::var_os(SCRIPTS_DIR_ENV).is_none() {
            if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                runtime.set_script_root(dir);
            }
        }
        Ok(runtime)
    }

    /// Folder that attached scripts (`source_path` on a script component) are read from. Every
    /// `.luau` file below it is loaded and hot-reloads when edited.
    pub fn set_script_root(&mut self, root: impl Into<std::path::PathBuf>) {
        self.sim_state.gameplay.set_script_root(root);
    }

    /// Supply a script from memory, for example from a pak entry.
    pub fn add_script_source(&mut self, path: &str, source: &str) -> Result<(), String> {
        self.sim_state
            .gameplay
            .add_source(path, source)
            .map_err(|e| e.to_string())
    }

    /// Script errors reported so far (newest last), each with its source location.
    pub fn script_diagnostics(&self) -> Vec<ScriptDiagnostic> {
        self.sim_state.gameplay.state.diagnostics.iter().cloned().collect()
    }

    pub fn from_unified_scene(mut scene: UnifiedScene, pak: Option<&LoadedPak>) -> Self {
        scene.propagate_transforms();

        let mut meshes = BTreeMap::new();
        let mut next_mesh_id = 1u32;

        // Register procedural primitive fallbacks so any scene reference resolves cleanly.
        for kind in [
            "primitive:cube",
            "primitive:orb",
            "primitive:sphere",
            "primitive:monolith",
            "primitive:crystal",
            "primitive:tower",
            "primitive:spire",
            "primitive:plane",
            "primitive:arch",
        ] {
            let (vertices, indices, texcoords, tangents) = build_primitive_geometry(kind);
            meshes.insert(
                kind.to_string(),
                RenderMeshAsset {
                    handle: RenderMeshHandle(next_mesh_id),
                    vertices,
                    indices,
                    texcoords,
                    tangents,
                    emission: [0.0; 3],
                    generation: 1,
                },
            );
            next_mesh_id += 1;
        }

        // Register procedural greybox brush meshes so host-saved greybox levels render accurately.
        for brush in &scene.greybox_brushes {
            if let Ok(gb) = aether_core::build_greybox_mesh(brush) {
                let vertices: Vec<Vertex> = gb
                    .positions
                    .iter()
                    .zip(gb.normals.iter())
                    .map(|(&position, &normal)| Vertex { position, normal })
                    .collect();
                let texcoords = if gb.uvs.len() == vertices.len() {
                    gb.uvs.clone()
                } else {
                    vec![[0.0, 0.0]; vertices.len()]
                };
                let tangents = vec![[1.0, 0.0, 0.0, 1.0]; vertices.len()];
                if !vertices.is_empty() && !gb.indices.is_empty() {
                    meshes.insert(
                        format!("greybox:{}", brush.id),
                        RenderMeshAsset {
                            handle: RenderMeshHandle(next_mesh_id),
                            vertices,
                            indices: gb.indices,
                            texcoords,
                            tangents,
                            emission: [0.0; 3],
                            generation: 1,
                        },
                    );
                    next_mesh_id += 1;
                }
            }
        }

        if let Some(p) = pak {
            for rec in &p.meshes {
                if let Some(asset) = cooked_record_to_asset(RenderMeshHandle(next_mesh_id), rec) {
                    meshes.insert(rec.name.clone(), asset);
                    next_mesh_id += 1;
                }
            }
        }

        let mut textures = Vec::new();
        let mut texture_handles_by_name = BTreeMap::new();
        if let Some(p) = pak {
            // Texture streaming budget hook: `AETHER_TEXTURE_BUDGET_MB` keeps only as many top mips
            // as fit (smaller textures first stay whole).
            let mut resident: Vec<Option<aether_render::compressed_tex::CompressedTexture>> =
                p.textures.iter().map(|t| t.compressed.as_deref().cloned()).collect();
            if let Some(mb) = std::env::var("AETHER_TEXTURE_BUDGET_MB").ok().and_then(|v| v.parse::<usize>().ok()) {
                let mut idxs: Vec<usize> = Vec::new();
                let mut list = Vec::new();
                for (i, r) in resident.iter_mut().enumerate() {
                    if let Some(c) = r.take() {
                        idxs.push(i);
                        list.push(c);
                    }
                }
                aether_render::compressed_tex::apply_texture_budget(&mut list, mb * 1024 * 1024);
                for (i, c) in idxs.into_iter().zip(list) {
                    resident[i] = Some(c);
                }
            }
            for (idx, tex) in p.textures.iter().enumerate() {
                let handle = RenderTextureHandle((idx + 1) as u32);
                texture_handles_by_name.insert(tex.name.clone(), handle);
                textures.push(RenderTextureAsset {
                    handle,
                    width: resident[idx].as_ref().map_or(tex.width, |c| c.width()),
                    height: resident[idx].as_ref().map_or(tex.height, |c| c.height()),
                    rgba: tex.rgba.clone(),
                    srgb: tex.srgb,
                    generation: 1,
                    compressed: resident[idx].take().map(std::sync::Arc::new),
                });
            }
        }

        // Build the single canonical ParryPhysicsWorld & SimRuntimeState shared with aether-host/playtest.
        let mut parry = ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
        let _ = rebuild_parry_from_scene(&scene, &mut parry, &[]);
        let mut sim_state = match &scene.sim_state {
            Some(ps) => SimRuntimeState::from_persisted(ps),
            None => SimRuntimeState::new(0),
        };
        sim_state.parry_dirty = false;
        let time_s = sim_state.elapsed;
        let render_alpha = (sim_state.accumulator / FIXED_DT).clamp(0.0, 1.0);

        // One audio runtime serves everything: pak clips, scene emitters, scripts and the UI.
        // Cooked `audio/*` pak entries are imported by name; a cooked `audio/project.json` (bus
        // layout, cues, music, soundscapes) is applied on top.
        let mut audio_rt = GameAudioRuntime::new(48_000);
        if let Some(p) = pak {
            audio_rt.import_pak_audio(
                p.audio
                    .iter()
                    .filter(|(n, _)| !n.ends_with(".json"))
                    .map(|(n, b)| (n.as_str(), b.as_slice())),
            );
            if let Some((_, json)) = p.audio.iter().find(|(n, _)| n == "audio/project.json") {
                let parsed = std::str::from_utf8(json)
                    .map_err(|e| e.to_string())
                    .and_then(|t| AudioProject::from_json(t).map_err(|e| e.to_string()));
                match parsed {
                    Ok(project) => {
                        if let Err(e) = audio_rt.apply_project(&project) {
                            eprintln!("[aether-audio] audio project rejected: {e}");
                        }
                    }
                    Err(e) => eprintln!("[aether-audio] audio/project.json unreadable: {e}"),
                }
            }
        }
        audio_rt.set_concurrency(ONE_SHOT_GROUP, MAX_ONE_SHOTS, ConcurrencyRule::StopOldest);
        let audio = Arc::new(Mutex::new(audio_rt));

        let mut shader_keys = Vec::new();
        if let Some(bundle) = pak.and_then(|p| p.shader_bundle.as_ref()) {
            for entry in &bundle.entries {
                if entry.kind == ShaderBytecodeKind::Wgsl {
                    if let Ok(wgsl) = std::str::from_utf8(&entry.bytecode) {
                        shader_keys.push(PsoDiskCache::shader_key(wgsl, &entry.name));
                    }
                }
            }
        }

        if let Some(dir) = std::env::var_os(SCRIPTS_DIR_ENV) {
            sim_state.gameplay.set_script_root(dir);
        }

        // Audio joins the fixed tick as a registered system (docs/scripting/SYSTEMS.md): emitters
        // that scripts or systems spawn start sounding in the tick they appear, in the Late slot.
        let tick_audio = audio.clone();
        if let Err(e) = sim_state.gameplay.register_system(
            "audio.scene_emitters",
            SystemPhase::Late,
            0,
            move |ctx: &mut SystemContext<'_>| {
                if let Ok(mut eng) = tick_audio.lock() {
                    eng.sync_scene_emitters(ctx.scene);
                }
                Ok(())
            },
        ) {
            eprintln!("[aether-audio] could not register audio system: {e}");
        }

        let (cam_eye, cam_target, cam_fov_deg) = resolve_initial_camera(&scene);
        let dir = (cam_target - cam_eye)
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z);
        let cam_yaw = dir.x.atan2(-dir.z);
        let cam_pitch = dir.y.clamp(-0.98, 0.98).asin();

        let prev_world_matrices: BTreeMap<EntityId, [[f32; 4]; 4]> = scene
            .entities
            .values()
            .map(|e| (e.id, e.world_matrix))
            .collect();

        Self {
            scene,
            parry,
            sim_state,
            audio,
            hdr_env: pak.and_then(|p| p.hdr_env.clone()),
            shader_keys,
            meshes,
            textures,
            texture_handles_by_name,
            registered_mat_graphs: BTreeMap::new(),
            prev_world_matrices,
            render_alpha,
            extra_tris: Vec::new(),
            time_s,
            generation: 1,
            cam_eye,
            cam_yaw,
            cam_pitch,
            cam_fov_deg,
        }
    }

    /// Swap in a whole new scene from outside the sim (editor viewport, loads). Render
    /// interpolation restarts at the new transforms, so nothing is drawn at a stale previous
    /// position, and the physics world is rebuilt from the new scene.
    pub fn replace_scene(&mut self, scene: UnifiedScene) {
        self.scene = scene;
        // Scripts belong to the old scene's entities; they re-attach from the new scene.
        self.sim_state.gameplay.reset_world_state();
        self.prev_world_matrices.clear();
        self.render_alpha = 1.0;
        let _ = rebuild_parry_from_scene(&self.scene, &mut self.parry, &[]);
    }

    pub fn has_player(&self) -> bool {
        resolve_player_entity(&self.scene, None, None).is_some()
    }

    #[allow(dead_code)]
    pub fn world_hash(&self) -> String {
        self.scene.deterministic_world_hash()
    }

    pub fn clear_registered_mat_graphs(&mut self) {
        self.registered_mat_graphs.clear();
    }

    pub fn upload_static_resources(&mut self, renderer: &mut Renderer, pak: Option<&LoadedPak>) {
        if let Some(env) = &self.hdr_env {
            let _ = renderer.set_hdr_environment(Some(HdrEnvironment {
                width: env.width,
                height: env.height,
                rgb: &env.rgb,
            }));
        }

        // Compile and register scene material graphs or bundle WGSL materials.
        let mut compiled_by_name = HashMap::new();
        if let Some(bundle) = pak.and_then(|p| p.shader_bundle.as_ref()) {
            for entry in &bundle.entries {
                if entry.kind == ShaderBytecodeKind::Wgsl {
                    if let Ok(wgsl) = std::str::from_utf8(&entry.bytecode) {
                        compiled_by_name.insert(entry.name.clone(), wgsl.to_string());
                    }
                }
            }
        }

        for mat in self.scene.materials.values() {
            if self.registered_mat_graphs.contains_key(&mat.id) {
                continue;
            }
            if !mat.graph_nodes.is_empty() || compiled_by_name.contains_key(&mat.name) {
                if let Some(graph) = lower_material_graph(mat) {
                    if let Ok(compiled) =
                        compile_material_graph(&graph, &[MaterialCompileTarget::Wgsl])
                    {
                        if let Ok(handle) = renderer.register_material_graph(compiled) {
                            self.registered_mat_graphs.insert(mat.id, handle);
                        }
                    }
                }
            }
        }
    }

    // [ag/ui] Sync player mouse/gamepad look yaw & pitch into runtime camera and audio listener.
    pub fn set_camera_orientation(&mut self, yaw: f32, pitch: f32) {
        if yaw.is_finite() {
            self.cam_yaw = yaw;
        }
        if pitch.is_finite() {
            self.cam_pitch = pitch.clamp(-1.45, 1.45);
        }
    }

    pub fn apply_camera_input(&mut self, dt: f32, forward: f32, right: f32, up: f32, sprint: bool) {
        let speed = if sprint { 10.0 } else { 4.5 } * dt;
        let fwd_dir = Vec3::new(
            self.cam_yaw.sin() * self.cam_pitch.cos(),
            self.cam_pitch.sin(),
            -self.cam_yaw.cos() * self.cam_pitch.cos(),
        )
        .normalize_or_zero();
        let right_dir = fwd_dir.cross(Vec3::Y).normalize_or_zero();
        self.cam_eye += fwd_dir * (forward * speed);
        self.cam_eye += right_dir * (right * speed);
        self.cam_eye.y += up * speed;
    }

    pub fn current_camera(&self) -> RenderCameraDef {
        let dir = Vec3::new(
            self.cam_yaw.sin() * self.cam_pitch.cos(),
            self.cam_pitch.sin(),
            -self.cam_yaw.cos() * self.cam_pitch.cos(),
        )
        .normalize_or_zero();
        RenderCameraDef {
            eye: self.cam_eye.to_array(),
            target: (self.cam_eye + dir * 4.0).to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: self.cam_fov_deg,
            znear: 0.1,
            zfar: 1000.0,
        }
    }

    pub fn step(&mut self, dt: f32) {
        let _ = self.step_with_input(dt, &SimInput::default());
    }

    /// Advance the player runtime using the single canonical fixed-timestep simulator
    /// (`aether_core::sim::step_sim_tick` at `FIXED_DT = 1/60 s`) with an accumulator,
    /// snapshotting previous transforms before each tick for smooth render interpolation.
    pub fn step_with_input(&mut self, frame_dt: f32, input: &SimInput) -> Result<SimStepReport, String> {
        let clamped = if frame_dt.is_finite() {
            frame_dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        if clamped > 0.0 {
            self.sim_state.accumulator += clamped;
        }

        const MAX_TICKS_PER_FRAME: u32 = 16;
        let mut total = SimStepReport {
            elapsed: self.sim_state.elapsed,
            outcome: self.sim_state.outcome,
            ..Default::default()
        };
        let mut ticks_run = 0u32;

        while self.sim_state.accumulator + 1.0e-5 >= FIXED_DT && ticks_run < MAX_TICKS_PER_FRAME {
            self.sim_state.accumulator = (self.sim_state.accumulator - FIXED_DT).max(0.0);

            // Snapshot transforms immediately before this fixed tick for render interpolation
            self.prev_world_matrices.clear();
            for ent in self.scene.entities.values() {
                self.prev_world_matrices.insert(ent.id, ent.world_matrix);
            }

            let rep = step_sim_tick(
                &mut self.scene,
                &mut self.parry,
                &self.extra_tris,
                &mut self.sim_state,
                input,
                FIXED_DT,
            )?;

            for action in &rep.emitted_actions {
                if let LogicAction::SetWeather { preset } = action {
                    if let Some(p) = WeatherPreset::from_name(preset) {
                        let mut ws = self.scene.weather.to_weather_system();
                        ws.target = p.target_profile();
                        ws.step(0.1, Vec3::ZERO);
                        self.scene.weather =
                            aether_core::world_doc::WeatherState::from_weather_system(&ws);
                    }
                }
                if let LogicAction::PlaySound { preset } = action {
                    self.play_one_shot(preset);
                }
            }

            total.ticks += rep.ticks;
            total.elapsed = rep.elapsed;
            total.contacts += rep.contacts;
            total.scripts_executed += rep.scripts_executed;
            total.luau_scripts_ticked += rep.luau_scripts_ticked;
            total.script_errors += rep.script_errors;
            total.logic_graph_nodes_executed += rep.logic_graph_nodes_executed;
            total.player_id = rep.player_id;
            total.player_pos = rep.player_pos;
            total.outcome = rep.outcome;
            total.emitted_actions.extend(rep.emitted_actions);
            ticks_run += 1;
        }

        self.time_s = self.sim_state.elapsed;
        self.render_alpha = (self.sim_state.accumulator / FIXED_DT).clamp(0.0, 1.0);
        self.scene.sim_state = Some(self.sim_state.to_persisted());

        if let Ok(mut eng) = self.audio.lock() {
            let dir = Vec3::new(
                self.cam_yaw.sin() * self.cam_pitch.cos(),
                self.cam_pitch.sin(),
                -self.cam_yaw.cos() * self.cam_pitch.cos(),
            )
            .normalize_or_zero();
            let right = dir.cross(Vec3::Y).normalize_or_zero();
            eng.listener.position = self.cam_eye.to_array();
            eng.listener.forward = dir.to_array();
            eng.listener.right = right.to_array();
        }

        self.scene.propagate_transforms();
        self.generation += 1;
        Ok(total)
    }

    /// Start a sound requested by a script (`aether.play_sound`) at the listener. The name is a
    /// clip from the pak (or a built-in preset); an unknown name is reported through the audio
    /// runtime's error list instead of playing a substitute.
    fn play_one_shot(&mut self, clip: &str) {
        let Ok(mut engine) = self.audio.lock() else {
            return;
        };
        let _ = engine.play(PlayRequest {
            clip: clip.to_string(),
            bus: "sfx".into(),
            group: ONE_SHOT_GROUP,
            priority: 5,
            ..PlayRequest::default()
        });
    }

    pub fn build_render_snapshot(&self) -> RenderSceneSnapshot {
        let mut dir_light = Some(Light {
            direction: Vec3::new(0.45, 0.78, 0.42).normalize().to_array(),
            color: [1.0, 0.96, 0.90],
            intensity: 3.2,
        });
        let mut point_lights = Vec::new();
        let mut water_volumes = Vec::new();

        for ent in self.scene.entities.values() {
            if !ent.visible {
                continue;
            }
            let m = Mat4::from_cols_array_2d(&ent.world_matrix);
            let (_, rot, _) = m.to_scale_rotation_translation();
            let world_pos = [ent.world_matrix[3][0], ent.world_matrix[3][1], ent.world_matrix[3][2]];
            let world_fwd = (rot * Vec3::NEG_Z).normalize_or_zero().to_array();

            if let Some(l) = &ent.light {
                match l.kind {
                    LightKind::Directional => {
                        let toward = (-Vec3::from_array(world_fwd)).normalize_or_zero().to_array();
                        dir_light = Some(Light {
                            direction: toward,
                            color: l.color,
                            intensity: l.intensity,
                        });
                    }
                    LightKind::Point | LightKind::Area => {
                        point_lights.push(PointLight::point(
                            world_pos,
                            l.color,
                            l.intensity,
                            l.radius,
                            l.cast_shadows,
                        ));
                    }
                    LightKind::Spot => {
                        point_lights.push(PointLight::spot(
                            world_pos,
                            world_fwd,
                            l.outer_cone_deg,
                            l.color,
                            l.intensity,
                            l.radius,
                            l.cast_shadows,
                        ));
                    }
                }
            }

            if let Some(wv) = &ent.water_volume {
                water_volumes.push(RenderWaterVolumeDesc {
                    entity_id: ent.id.0,
                    bounds_min: [
                        world_pos[0] - wv.half_extents[0],
                        world_pos[1] - wv.half_extents[1],
                        world_pos[2] - wv.half_extents[2],
                    ],
                    bounds_max: [
                        world_pos[0] + wv.half_extents[0],
                        world_pos[1] + wv.half_extents[1],
                        world_pos[2] + wv.half_extents[2],
                    ],
                    wave_scale: wv.wave_scale,
                    wave_speed: wv.wave_speed,
                    absorption: wv.absorption,
                    ior: wv.ior,
                    color_tint: [0.16, 0.45, 0.58],
                });
            }
        }

        for pl in &self.scene.point_lights {
            if let (Some(dir), Some(cone)) = (pl.direction, pl.outer_cone_deg) {
                point_lights.push(PointLight::spot(
                    pl.position,
                    dir,
                    cone,
                    pl.color,
                    pl.intensity,
                    pl.radius,
                    pl.cast_shadows,
                ));
            } else {
                point_lights.push(PointLight::point(
                    pl.position,
                    pl.color,
                    pl.intensity,
                    pl.radius,
                    pl.cast_shadows,
                ));
            }
        }

        let albedo_tex = self.texture_handles_by_name.get("textures/albedo.bc7").copied();
        let normal_tex = self.texture_handles_by_name.get("textures/normal.bc7").copied();
        let orm_tex = self.texture_handles_by_name.get("textures/orm.bc7").copied();

        let mut materials = Vec::with_capacity(self.scene.materials.len() + 1);
        materials.push(RenderMaterialDesc {
            handle: RenderMaterialHandle(0),
            base_color_tex: albedo_tex,
            normal_tex,
            metallic_roughness_tex: orm_tex,
            generation: 1,
            ..Default::default()
        });
        for mat in self.scene.materials.values() {
            let ior = if (mat.ior - 1.5).abs() < 1e-4
                && mat.water_strength == 0.0
                && mat.clearcoat == 0.0
            {
                0.0
            } else {
                mat.ior
            };
            let tex_lookup = |slot: &str, fallback: Option<RenderTextureHandle>| {
                mat.textures
                    .get(slot)
                    .and_then(|k| self.texture_handles_by_name.get(k).copied())
                    .or(fallback)
            };
            materials.push(RenderMaterialDesc {
                handle: RenderMaterialHandle(mat.id.0 as u32),
                base_color_factor: mat.base_color,
                emissive_factor: mat.emissive,
                metallic: mat.metallic,
                roughness: mat.roughness,
                normal_scale: if mat.detail_bump > 0.0 {
                    mat.detail_bump
                } else {
                    1.0
                },
                alpha_cutoff: mat.alpha_cutoff,
                double_sided: mat.double_sided,
                alpha_blend: mat.alpha_blend,
                base_color_tex: tex_lookup("base_color", albedo_tex),
                metallic_roughness_tex: tex_lookup("metallic_roughness", orm_tex),
                emissive_tex: tex_lookup("emissive", None),
                normal_tex: tex_lookup("normal", normal_tex),
                extras: MaterialExtras {
                    sss_color: mat.sss_color,
                    sss_strength: mat.sss_strength,
                    sss_wrap: mat.sss_wrap,
                    clearcoat: mat.clearcoat,
                    clearcoat_roughness: mat.clearcoat_roughness,
                    ior,
                    hair_strength: mat.hair_strength,
                    hair_primary_shift: mat.hair_primary_shift,
                    hair_secondary_shift: mat.hair_secondary_shift,
                    hair_scatter: mat.hair_scatter,
                    water_strength: mat.water_strength,
                    water_wave_scale: mat.water_wave_scale,
                    water_wave_speed: mat.water_wave_speed,
                    water_absorption: mat.water_absorption,
                    sheen_strength: mat.sheen_strength,
                    detail_bump: mat.detail_bump,
                },
                generation: 1,
            });
        }

        let mut used_mesh_keys = BTreeSet::new();
        let mut render_entities = Vec::new();
        for ent in self.scene.entities.values() {
            if ent.water_volume.is_some() {
                continue;
            }
            let Some(mref) = &ent.mesh else {
                continue;
            };
            let mesh_key = if self.meshes.contains_key(&mref.asset_path) {
                mref.asset_path.clone()
            } else {
                "primitive:cube".to_string()
            };
            let mesh_handle = self
                .meshes
                .get(&mesh_key)
                .map(|m| m.handle)
                .unwrap_or(RenderMeshHandle(1));
            used_mesh_keys.insert(mesh_key);
            let mat_handle = ent
                .material
                .map(|id| RenderMaterialHandle(id.0 as u32))
                .unwrap_or(RenderMaterialHandle(0));

            let prev_mat_arr = self.prev_world_matrices.get(&ent.id).copied();
            let interp_transform = if let Some(prev_arr) = prev_mat_arr {
                if self.render_alpha < 0.999 {
                    let prev_m = Mat4::from_cols_array_2d(&prev_arr);
                    let curr_m = Mat4::from_cols_array_2d(&ent.world_matrix);
                    let (ps, pr, pt) = prev_m.to_scale_rotation_translation();
                    let (cs, cr, ct) = curr_m.to_scale_rotation_translation();
                    let a = self.render_alpha.clamp(0.0, 1.0);
                    Mat4::from_scale_rotation_translation(
                        ps.lerp(cs, a),
                        pr.slerp(cr, a),
                        pt.lerp(ct, a),
                    )
                    .to_cols_array_2d()
                } else {
                    ent.world_matrix
                }
            } else {
                ent.world_matrix
            };

            render_entities.push(RenderEntityDesc {
                id: ent.id.0,
                transform: interp_transform,
                prev_transform: prev_mat_arr,
                mesh: mesh_handle,
                material: mat_handle,
                visible: ent.visible,
                cast_shadows: mref.cast_shadows,
                generation: self.generation,
            });
        }

        let meshes: Vec<RenderMeshAsset> = self
            .meshes
            .iter()
            .filter(|(k, _)| used_mesh_keys.contains(*k))
            .map(|(_, m)| m.clone())
            .collect();

        let ws = &self.scene.weather;
        RenderSceneSnapshot {
            scene_generation: self.generation,
            camera: Some(self.current_camera()),
            directional_light: dir_light,
            point_lights,
            dynamic_lights: Vec::new(),
            meshes,
            textures: self.textures.clone(),
            materials,
            entities: render_entities,
            weather: Some(RenderWeatherDesc {
                time_s: self.time_s,
                wetness: ws.surface_wetness,
                snow_coverage: ws.snow_coverage,
                wind_strength: ws.wind_speed,
                fog_density: ws.fog_density,
                fog_height_falloff: ws.fog_height_falloff,
                fog_color: ws.fog_color,
                bloom_intensity: 0.22,
                godray_strength: 0.15,
                clouds: VolumetricCloudsConfig {
                    coverage: ws.cloud_coverage,
                    density: ws.cloud_density,
                    ..VolumetricCloudsConfig::default()
                },
            }),
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes,
        }
    }

    pub fn sync_to_renderer(&self, renderer: &mut Renderer) {
        let ws = &self.scene.weather;
        renderer.set_weather_state(WeatherShaderState {
            time_sec: self.time_s,
            rain_intensity: ws.rain_intensity,
            wetness: ws.surface_wetness,
            puddle_coverage: ws.puddle_level,
            snow_accumulation: ws.snow_coverage,
            snow_height_min: -1.0e5,
            wind_strength: ws.wind_speed,
            wind_direction: ws.wind_direction_xz,
            gust_strength: ws.gust_strength,
            ripple_scale: 1.0,
        });

        let snapshot = self.build_render_snapshot();
        let _ = renderer.try_sync_scene_snapshot(&snapshot);
        for ent in self.scene.entities.values() {
            if let Some(mid) = ent.material {
                if let Some(&mg_handle) = self.registered_mat_graphs.get(&mid) {
                    renderer.assign_entity_material_graph(ent.id.0, Some(mg_handle));
                }
            }
        }
    }
}

fn default_empty_scene() -> UnifiedScene {
    let mut scene = UnifiedScene::new("RuntimeScene");
    let eid = scene.spawn("DefaultActor");
    if let Some(ent) = scene.entities.get_mut(&eid) {
        ent.transform.translation = [0.0, 0.5, 0.0];
        ent.mesh = Some(aether_core::world_doc::MeshRef::default());
    }
    scene.propagate_transforms();
    scene
}

fn resolve_initial_camera(scene: &UnifiedScene) -> (Vec3, Vec3, f32) {
    if let Some(cam) = &scene.camera_override {
        return (
            Vec3::from_array(cam.eye),
            Vec3::from_array(cam.target),
            cam.fovy_deg,
        );
    }
    if let Some(cam_id) = scene.active_camera {
        if let Some(ent) = scene.entities.get(&cam_id) {
            let eye = Vec3::new(
                ent.world_matrix[3][0],
                ent.world_matrix[3][1],
                ent.world_matrix[3][2],
            );
            let m = Mat4::from_cols_array_2d(&ent.world_matrix);
            let (_, rot, _) = m.to_scale_rotation_translation();
            let fwd = (rot * Vec3::NEG_Z).normalize_or_zero();
            let fov = ent.camera.map(|c| c.fov_deg).unwrap_or(55.0);
            return (eye, eye + fwd * 6.0, fov);
        }
    }
    (Vec3::new(0.0, 3.0, 8.5), Vec3::new(0.0, 0.8, 0.0), 52.0)
}

fn cooked_record_to_asset(
    handle: RenderMeshHandle,
    rec: &CookedMeshRecord,
) -> Option<RenderMeshAsset> {
    if rec.vertices.is_empty() || rec.indices.is_empty() {
        return None;
    }
    let vertices: Vec<Vertex> = rec
        .vertices
        .iter()
        .map(|v| Vertex {
            position: v.position,
            normal: v.normal,
        })
        .collect();
    let texcoords = if rec.texcoords.len() == vertices.len() {
        rec.texcoords.clone()
    } else {
        vec![[0.0, 0.0]; vertices.len()]
    };
    let tangents = if rec.tangents.len() == vertices.len() {
        rec.tangents.clone()
    } else {
        vec![[1.0, 0.0, 0.0, 1.0]; vertices.len()]
    };
    Some(RenderMeshAsset {
        handle,
        vertices,
        indices: rec.indices.clone(),
        texcoords,
        tangents,
        emission: rec.emission,
        generation: 1,
    })
}

fn lower_material_graph(mat: &MaterialGraphDef) -> Option<MaterialGraph> {
    let shading_model = match mat.shader_model {
        MaterialShaderModel::StandardPbr => MaterialShadingModel::StandardPbr,
        MaterialShaderModel::SubsurfaceSkin => MaterialShadingModel::SubsurfaceSkin,
        MaterialShaderModel::SubsurfaceFoliage => MaterialShadingModel::SubsurfaceFoliage,
        MaterialShaderModel::MarschnerHair => MaterialShadingModel::MarschnerHair,
        MaterialShaderModel::ClothSheen => MaterialShadingModel::ClothSheen,
        MaterialShaderModel::Clearcoat => MaterialShadingModel::Clearcoat,
        MaterialShaderModel::Water => MaterialShadingModel::Water,
    };
    let mut nodes = Vec::new();
    let mut node_ids = BTreeSet::new();
    let mut output_id: Option<u32> = None;
    for n in &mat.graph_nodes {
        if node_ids.contains(&n.id) {
            continue;
        }
        let kind = match n.kind.as_str() {
            "ConstFloat" | "float" => MaterialNodeKind::ConstFloat(
                n.params.get("value").or_else(|| n.params.get("v")).copied().unwrap_or(0.5),
            ),
            "ConstVec3" | "vec3" => MaterialNodeKind::ConstVec3([
                n.params.get("x").or_else(|| n.params.get("r")).copied().unwrap_or(mat.base_color[0]),
                n.params.get("y").or_else(|| n.params.get("g")).copied().unwrap_or(mat.base_color[1]),
                n.params.get("z").or_else(|| n.params.get("b")).copied().unwrap_or(mat.base_color[2]),
            ]),
            "MaterialOutput" | "output" => {
                if output_id.is_some() {
                    continue;
                }
                output_id = Some(n.id);
                MaterialNodeKind::MaterialOutput { shading_model }
            }
            _ => continue,
        };
        node_ids.insert(n.id);
        nodes.push(MaterialNode { id: n.id, kind });
    }
    let resolved_output_id = output_id.unwrap_or_else(|| {
        let mut id = 9999_u32;
        while node_ids.contains(&id) {
            id = id.saturating_add(1);
        }
        node_ids.insert(id);
        nodes.push(MaterialNode {
            id,
            kind: MaterialNodeKind::MaterialOutput { shading_model },
        });
        id
    });
    let mut edges: Vec<MaterialEdge> = mat
        .graph_edges
        .iter()
        .filter(|e| node_ids.contains(&e.from_node) && node_ids.contains(&e.to_node))
        .map(|e| MaterialEdge {
            from_node: e.from_node,
            from_pin: e.from_slot.clone(),
            to_node: e.to_node,
            to_pin: e.to_slot.clone(),
        })
        .collect();
    if edges.is_empty() {
        let mut synth_id = node_ids.iter().copied().max().unwrap_or(0).saturating_add(1);
        while node_ids.contains(&synth_id) {
            synth_id = synth_id.saturating_add(1);
        }
        nodes.push(MaterialNode {
            id: synth_id,
            kind: MaterialNodeKind::ConstVec3([
                mat.base_color[0],
                mat.base_color[1],
                mat.base_color[2],
            ]),
        });
        edges.push(MaterialEdge {
            from_node: synth_id,
            from_pin: "value".to_string(),
            to_node: resolved_output_id,
            to_pin: "base_color".to_string(),
        });
    }
    let _ = MaterialParam::Float(0.0);
    Some(MaterialGraph {
        name: mat.name.clone(),
        shading_model,
        nodes,
        edges,
        double_sided: mat.double_sided,
        alpha_blend: mat.alpha_blend,
    })
}

type PrimitiveMeshTuple = (Vec<Vertex>, Vec<u32>, Vec<[f32; 2]>, Vec<[f32; 4]>);

fn build_primitive_geometry(kind: &str) -> PrimitiveMeshTuple {
    match kind {
        "primitive:orb" | "primitive:sphere" => build_uv_sphere(16, 12, 0.5),
        "primitive:crystal" => build_scaled_box([0.36, 0.72, 0.36]),
        "primitive:monolith" => build_scaled_box([0.45, 1.0, 0.25]),
        "primitive:tower" => build_scaled_box([0.65, 1.4, 0.65]),
        "primitive:spire" => build_scaled_box([0.42, 1.6, 0.42]),
        "primitive:plane" => build_scaled_box([1.0, 0.04, 1.0]),
        _ => build_scaled_box([0.5, 0.5, 0.5]),
    }
}

fn build_scaled_box(he: [f32; 3]) -> PrimitiveMeshTuple {
    type BoxFaceDef = ([f32; 3], [f32; 4], [[f32; 3]; 4]);
    let [hx, hy, hz] = he;
    let faces: [BoxFaceDef; 6] = [
        (
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
        ),
        (
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]],
        ),
        (
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 1.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0],
            [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]],
        ),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let mut uvs = Vec::with_capacity(24);
    let mut tangents = Vec::with_capacity(24);
    let face_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (fi, (n, t, corners)) in faces.into_iter().enumerate() {
        let base = (fi * 4) as u32;
        for (ci, pos) in corners.into_iter().enumerate() {
            vertices.push(Vertex {
                position: pos,
                normal: n,
            });
            uvs.push(face_uvs[ci]);
            tangents.push(t);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices, uvs, tangents)
}

fn build_uv_sphere(sectors: u32, stacks: u32, radius: f32) -> PrimitiveMeshTuple {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut uvs = Vec::new();
    let mut tangents = Vec::new();
    for i in 0..=stacks {
        let v = i as f32 / stacks as f32;
        let phi = v * std::f32::consts::PI;
        for j in 0..=sectors {
            let u = j as f32 / sectors as f32;
            let theta = u * std::f32::consts::TAU;
            let nx = phi.sin() * theta.cos();
            let ny = phi.cos();
            let nz = phi.sin() * theta.sin();
            vertices.push(Vertex {
                position: [nx * radius, ny * radius, nz * radius],
                normal: [nx, ny, nz],
            });
            uvs.push([u, v]);
            tangents.push([-theta.sin(), 0.0, theta.cos(), 1.0]);
        }
    }
    let stride = sectors + 1;
    for i in 0..stacks {
        for j in 0..sectors {
            let a = i * stride + j;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    (vertices, indices, uvs, tangents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::world_doc::{LightDef, LightKind, UnifiedScene};

    /// Scene light components must reach the renderer snapshot: a directional light replaces the
    /// default sun (pointing toward the light), and point / spot lights carry position, cone and
    /// the shadow flag.
    #[test]
    fn scene_lights_are_extracted_into_the_render_snapshot() {
        let mut scene = UnifiedScene::default();
        let sun = scene.spawn("sun");
        let lamp = scene.spawn("lamp");
        let spot = scene.spawn("spot");
        {
            let e = scene.entities.get_mut(&sun).unwrap();
            // Rotate -90 degrees about X: forward (-Z) becomes straight down, so the sun is overhead.
            let q = glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
            e.transform.rotation = q.to_array();
            e.light = Some(LightDef {
                kind: LightKind::Directional,
                color: [1.0, 0.5, 0.25],
                intensity: 7.5,
                ..LightDef::default()
            });
            let e = scene.entities.get_mut(&lamp).unwrap();
            e.transform.translation = [2.0, 3.0, 4.0];
            e.light = Some(LightDef {
                kind: LightKind::Point,
                intensity: 20.0,
                radius: 9.0,
                cast_shadows: true,
                ..LightDef::default()
            });
            let e = scene.entities.get_mut(&spot).unwrap();
            e.transform.translation = [-1.0, 5.0, 0.0];
            e.light = Some(LightDef {
                kind: LightKind::Spot,
                outer_cone_deg: 40.0,
                radius: 12.0,
                cast_shadows: false,
                ..LightDef::default()
            });
        }
        let state = RuntimeState::from_unified_scene(scene, None);
        let snap = state.build_render_snapshot();
        let dir = snap.directional_light.expect("directional light");
        assert!((dir.intensity - 7.5).abs() < 1e-4 && dir.color == [1.0, 0.5, 0.25], "{dir:?}");
        assert!(dir.direction[1] > 0.99, "sun overhead points toward +Y: {:?}", dir.direction);
        assert_eq!(snap.point_lights.len(), 2, "{:?}", snap.point_lights);
        let point = snap.point_lights.iter().find(|l| l.outer_cone_cos <= -0.999).expect("point");
        assert_eq!(point.position, [2.0, 3.0, 4.0]);
        assert!(point.cast_shadows && (point.radius - 9.0).abs() < 1e-4);
        let spot = snap.point_lights.iter().find(|l| l.outer_cone_cos > -0.999).expect("spot");
        assert_eq!(spot.position, [-1.0, 5.0, 0.0]);
        assert!((spot.outer_cone_cos - 40.0_f32.to_radians().cos()).abs() < 1e-4 && !spot.cast_shadows);
    }
}
