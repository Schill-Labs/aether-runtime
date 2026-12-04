use crate::pak_loader::{CookedHdrEnv, CookedMeshRecord, LoadedPak};
use aether_core::audio::{synth_sfx, AudioEngine, AudioSource, SfxPreset};
use aether_core::netcode::{ClientInput, NetSession};
use aether_core::scene::{LogicAction, LogicContext, LogicTrigger};
use aether_core::scripting::{CompiledScript, LogicContextHost};
use aether_core::weather::WeatherPreset;
use aether_core::world_doc::{
    EntityId, LightKind, MaterialGraphDef, MaterialId, MaterialShaderModel, MeshRef, UnifiedScene,
};
use aether_core::{BodyType, Collider, PhysicsWorld, RigidBody};
use std::net::SocketAddr;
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

pub struct RuntimeState {
    pub scene: UnifiedScene,
    pub physics: PhysicsWorld,
    pub audio: Arc<Mutex<AudioEngine>>,
    pub hdr_env: Option<CookedHdrEnv>,
    pub shader_keys: Vec<String>,
    meshes: BTreeMap<String, RenderMeshAsset>,
    textures: Vec<RenderTextureAsset>,
    texture_handles_by_name: BTreeMap<String, RenderTextureHandle>,
    registered_mat_graphs: BTreeMap<MaterialId, MaterialGraphHandle>,
    scripts: Vec<(EntityId, CompiledScript)>,
    time_s: f32,
    generation: u64,
    cam_eye: Vec3,
    cam_yaw: f32,
    cam_pitch: f32,
    cam_fov_deg: f32,
    pub net_session: Option<NetSession>,
    net_input_tick: u32,
    remote_avatars: BTreeMap<u32, EntityId>,
    interp_states: HashMap<u32, Vec3>,
}

impl RuntimeState {
    pub fn from_loaded_pak(pak: Option<&LoadedPak>) -> Self {
        let mut scene = pak
            .map(|p| p.scene.clone())
            .unwrap_or_else(default_empty_scene);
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
            for (idx, tex) in p.textures.iter().enumerate() {
                let handle = RenderTextureHandle((idx + 1) as u32);
                texture_handles_by_name.insert(tex.name.clone(), handle);
                textures.push(RenderTextureAsset {
                    handle,
                    width: tex.width,
                    height: tex.height,
                    rgba: tex.rgba.clone(),
                    srgb: tex.srgb,
                    generation: 1,
                });
            }
        }

        // Seed physics bodies from UnifiedScene entities + a ground plane at y = 0.
        let mut physics = PhysicsWorld::new([0.0, -9.81, 0.0]);
        physics.add_body(RigidBody::static_body(
            0,
            [0.0, 0.0, 0.0],
            Collider::Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.0,
            },
        ));
        for ent in scene.entities.values() {
            if let Some(phys) = &ent.physics {
                let pos = [
                    ent.world_matrix[3][0],
                    ent.world_matrix[3][1],
                    ent.world_matrix[3][2],
                ];
                let collider = match phys.collider_shape.to_ascii_lowercase().as_str() {
                    "sphere" => Collider::Sphere {
                        radius: phys.radius.max(0.05),
                    },
                    "capsule" => Collider::Capsule {
                        radius: phys.radius.max(0.05),
                        half_height: phys.half_extents[1].max(0.1),
                    },
                    _ => Collider::Box {
                        half_extents: phys.half_extents,
                    },
                };
                let body_id = u32::try_from(ent.id.0).unwrap_or(u32::MAX);
                let mut rb = match phys.body_type.to_ascii_lowercase().as_str() {
                    "dynamic" => RigidBody::dynamic(body_id, pos, phys.mass.max(0.1), collider),
                    "kinematic" => RigidBody::kinematic(body_id, pos, collider),
                    _ => RigidBody::static_body(body_id, pos, collider),
                };
                rb.restitution = phys.restitution;
                rb.friction = phys.friction;
                rb.is_trigger = phys.is_trigger;
                physics.add_body(rb);
            }
        }

        // Seed audio engine with spatial sources from scene entities.
        let mut audio_engine = AudioEngine::new(48_000);
        for ent in scene.entities.values() {
            if let Some(a) = &ent.audio {
                let preset = match a.clip_or_preset.to_ascii_lowercase().as_str() {
                    "impact" => SfxPreset::Impact,
                    "fire" | "fire_crackle" => SfxPreset::FireCrackle,
                    "whoosh" => SfxPreset::Whoosh,
                    "footstep" => SfxPreset::Footstep,
                    _ => SfxPreset::Chime,
                };
                let pos = [
                    ent.world_matrix[3][0],
                    ent.world_matrix[3][1],
                    ent.world_matrix[3][2],
                ];
                let mut src = AudioSource::new(
                    u32::try_from(ent.id.0).unwrap_or(1),
                    pos,
                    synth_sfx(preset, 48_000),
                    48_000,
                );
                src.volume = a.volume;
                src.pitch = a.pitch;
                src.min_dist = a.min_dist;
                src.max_dist = a.max_dist;
                src.looping = a.looping;
                src.playing = false;
                audio_engine.add_source(src);
            }
        }

        // Initialize any inline scripts attached to entities.
        let mut scripts = Vec::new();
        for ent in scene.entities.values() {
            if let Some(sc) = &ent.script {
                if sc.enabled {
                    let src = "on tick {\n  emit_event(\"player_tick\")\n}\n";
                    if let Ok(mut compiled) = CompiledScript::from_source(src) {
                        for (k, v) in &sc.vars {
                            compiled.vm.vars.insert(k.clone(), *v);
                        }
                        scripts.push((ent.id, compiled));
                    }
                }
            }
        }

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

        let (cam_eye, cam_target, cam_fov_deg) = resolve_initial_camera(&scene);
        let dir = (cam_target - cam_eye)
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z);
        let cam_yaw = dir.x.atan2(-dir.z);
        let cam_pitch = dir.y.clamp(-0.98, 0.98).asin();

        Self {
            scene,
            physics,
            audio: Arc::new(Mutex::new(audio_engine)),
            hdr_env: pak.and_then(|p| p.hdr_env.clone()),
            shader_keys,
            meshes,
            textures,
            texture_handles_by_name,
            registered_mat_graphs: BTreeMap::new(),
            scripts,
            time_s: 0.0,
            generation: 1,
            cam_eye,
            cam_yaw,
            cam_pitch,
            cam_fov_deg,
            net_session: None,
            net_input_tick: 0,
            remote_avatars: BTreeMap::new(),
            interp_states: HashMap::new(),
        }
    }

    pub fn connect_multiplayer(
        &mut self,
        server_addr: SocketAddr,
        _player_name: &str,
    ) -> Result<(), String> {
        let mut session = NetSession::new(0, 60.0);
        let bind_addr: SocketAddr = "0.0.0.0:0".parse().unwrap();
        session
            .connect_udp(bind_addr, server_addr)
            .map_err(|e| format!("multiplayer UDP connect failed: {e}"))?;
        self.net_session = Some(session);
        self.net_input_tick = 0;
        Ok(())
    }

    pub fn step_multiplayer(&mut self, dt: f32, move_x: f32, move_z: f32, jump: bool) {
        let Some(session) = self.net_session.as_mut() else {
            return;
        };
        let _ = session.poll_network();
        if session.is_connected() {
            self.net_input_tick = self.net_input_tick.wrapping_add(1).max(1);
            let _ = session.send_input(ClientInput {
                tick: self.net_input_tick,
                move_x,
                move_z,
                jump,
            });
            let _ = session.poll_network();
        }
        let local_id = session.local_entity_id;
        let snapshot: Vec<aether_core::ReplicatedEntity> =
            session.entities.values().copied().collect();
        let active_ids: BTreeSet<u32> = snapshot.iter().map(|e| e.id).collect();
        let alpha = (dt * 12.0).clamp(0.05, 1.0);

        // Despawn remote avatars that disconnected or left interest area.
        let stale: Vec<u32> = self
            .remote_avatars
            .keys()
            .copied()
            .filter(|id| !active_ids.contains(id))
            .collect();
        for rid in stale {
            if let Some(eid) = self.remote_avatars.remove(&rid) {
                self.scene.delete(eid);
            }
            self.interp_states.remove(&rid);
        }

        for rep in snapshot {
            if rep.id == local_id {
                let target_eye = Vec3::new(rep.pos.x, rep.pos.y + 1.6, rep.pos.z + 4.0);
                self.cam_eye = self.cam_eye.lerp(target_eye, alpha);
                continue;
            }
            let smoothed = {
                let cur = self.interp_states.entry(rep.id).or_insert(rep.pos);
                *cur = cur.lerp(rep.pos, alpha);
                *cur
            };
            let direct_eid = EntityId(u64::from(rep.id));
            if let Some(ent) = self.scene.entities.get_mut(&direct_eid) {
                ent.transform.translation = smoothed.to_array();
                continue;
            }
            let avatar_eid = if let Some(&eid) = self.remote_avatars.get(&rep.id) {
                eid
            } else {
                let mat_id = self.scene.alloc_material(format!("RemoteAvatarMat_{}", rep.id));
                if let Some(m) = self.scene.materials.get_mut(&mat_id) {
                    m.base_color = [0.18, 0.78, 0.96, 1.0];
                    m.metallic = 0.25;
                    m.roughness = 0.28;
                    m.emissive = [0.15, 0.45, 0.65];
                }
                let eid = self.scene.spawn(format!("RemotePlayer_{}", rep.id));
                if let Some(ent) = self.scene.entities.get_mut(&eid) {
                    ent.transform.scale = [0.7, 1.7, 0.7];
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:cube".to_string(),
                        ..Default::default()
                    });
                    ent.material = Some(mat_id);
                }
                self.remote_avatars.insert(rep.id, eid);
                eid
            };
            if let Some(ent) = self.scene.entities.get_mut(&avatar_eid) {
                ent.transform.translation = smoothed.to_array();
            }
        }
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
        self.time_s += dt;
        self.physics.step(dt);

        // Sync dynamic rigid-body positions back into UnifiedScene.
        for body in self.physics.bodies() {
            if body.body_type == BodyType::Dynamic {
                let eid = EntityId(u64::from(body.id));
                if let Some(ent) = self.scene.entities.get_mut(&eid) {
                    ent.transform.translation = body.position;
                }
            }
        }

        // Execute Tick scripts cleanly.
        let mut collected_actions = Vec::new();
        for (_eid, script) in &mut self.scripts {
            let mut ctx = LogicContext::default();
            let mut host = LogicContextHost::new(&mut ctx);
            if script.run_trigger(&LogicTrigger::Tick, &mut host).is_ok() {
                collected_actions.extend(ctx.actions);
            }
        }
        for action in collected_actions {
            match action {
                LogicAction::SetTransform { entity, delta_pos } => {
                    if let Some(ent) = self.scene.entities.get_mut(&EntityId(u64::from(entity))) {
                        ent.transform.translation[0] += delta_pos[0];
                        ent.transform.translation[1] += delta_pos[1];
                        ent.transform.translation[2] += delta_pos[2];
                    }
                }
                LogicAction::ApplyImpulse { entity, impulse } => {
                    if let Some(rb) = self.physics.body_mut(entity) {
                        rb.velocity[0] += impulse[0] * rb.inv_mass;
                        rb.velocity[1] += impulse[1] * rb.inv_mass;
                        rb.velocity[2] += impulse[2] * rb.inv_mass;
                    }
                }
                LogicAction::SetWeather { preset } => {
                    if let Some(p) = WeatherPreset::from_name(&preset) {
                        let mut ws = self.scene.weather.to_weather_system();
                        ws.target = p.target_profile();
                        ws.step(0.1, Vec3::ZERO);
                        self.scene.weather = aether_core::world_doc::WeatherState::from_weather_system(&ws);
                    }
                }
                _ => {}
            }
        }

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

            render_entities.push(RenderEntityDesc {
                id: ent.id.0,
                transform: ent.world_matrix,
                prev_transform: None,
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
