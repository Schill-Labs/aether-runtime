use crate::{
    AtmosphereConfig, Camera, CinemaPostConfig, ClearColor, GraphicsPreset, HdrEnvironment,
    IndexedMaterial, IndexedMesh, Light, MeshInstance, OpaqueBaseColor, PathTracerConfig,
    PbrTextureSet, PointLight, RenderError, Renderer, RtReflectionsConfig, RtaoConfig,
    TemporalFrame, TemporalInstance, ToneMap, UpscalerConfig, VolumetricRtConfig,
};

/// Swapchain presentation mode preference for `SurfaceRenderer`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresentModePreference {
    #[default]
    Auto,
    Immediate,
    Mailbox,
    Fifo,
}

/// Negotiate the optimal `wgpu::PresentMode` against surface capabilities.
pub fn negotiate_present_mode(
    supported: &[wgpu::PresentMode],
    pref: PresentModePreference,
) -> wgpu::PresentMode {
    let has = |m: wgpu::PresentMode| supported.contains(&m);
    let fallback = || supported.first().copied().unwrap_or(wgpu::PresentMode::Fifo);
    match pref {
        PresentModePreference::Auto | PresentModePreference::Immediate => {
            if has(wgpu::PresentMode::Immediate) {
                wgpu::PresentMode::Immediate
            } else if has(wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else if has(wgpu::PresentMode::FifoRelaxed) {
                wgpu::PresentMode::FifoRelaxed
            } else if has(wgpu::PresentMode::Fifo) || supported.is_empty() {
                wgpu::PresentMode::Fifo
            } else {
                fallback()
            }
        }
        PresentModePreference::Mailbox => {
            if has(wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else if has(wgpu::PresentMode::Fifo) || supported.is_empty() {
                wgpu::PresentMode::Fifo
            } else {
                fallback()
            }
        }
        PresentModePreference::Fifo => wgpu::PresentMode::Fifo,
    }
}

/// Fixed-size surface driven by the same device and queue as the PBR passes.
pub struct SurfaceRenderer<'window> {
    renderer: Renderer,
    surface: wgpu::Surface<'window>,
    config: wgpu::SurfaceConfiguration,
    supported_present_modes: Vec<wgpu::PresentMode>,
    adapter: wgpu::AdapterInfo,
    has_temporal_color: bool,
}

impl<'window> SurfaceRenderer<'window> {
    pub async fn open(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        Self::open_pbr(instance, surface, width, height, false).await
    }

    /// Present the PBR scene with optional hardware ray-traced sun shadows on indexed meshes.
    pub async fn open_pbr(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
    ) -> Result<Self, RenderError> {
        Self::open_pbr_with_present_mode(
            instance,
            surface,
            width,
            height,
            ray_traced_shadows,
            PresentModePreference::Auto,
        )
        .await
    }

    /// Present the PBR scene with optional hardware ray-traced sun shadows and explicit present mode preference.
    pub async fn open_pbr_with_present_mode(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
        present_mode: PresentModePreference,
    ) -> Result<Self, RenderError> {
        Self::open_inner(
            instance,
            surface,
            [width, height],
            false,
            ray_traced_shadows,
            present_mode,
            |_, _, output| Ok((output, ())),
        )
        .await
        .map(|(renderer, ())| renderer)
    }

    /// Present the PBR scene with native temporal antialiasing enabled.
    pub async fn open_pbr_taa(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
    ) -> Result<Self, RenderError> {
        Self::open_pbr_taa_with_present_mode(
            instance,
            surface,
            width,
            height,
            ray_traced_shadows,
            PresentModePreference::Auto,
        )
        .await
    }

    /// Present the PBR scene with native temporal antialiasing and explicit present mode preference.
    pub async fn open_pbr_taa_with_present_mode(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
        present_mode: PresentModePreference,
    ) -> Result<Self, RenderError> {
        let (mut presentation, ()) = Self::open_inner(
            instance,
            surface,
            [width, height],
            true,
            ray_traced_shadows,
            present_mode,
            |_, _, output| Ok((output, ())),
        )
        .await?;
        presentation.set_temporal_aa(true)?;
        Ok(presentation)
    }

    /// Open a temporal PBR surface renderer (with optional hardware ray queries) for custom compositors like AetherFrameGen.
    pub async fn open_temporal_pbr(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
    ) -> Result<Self, RenderError> {
        Self::open_temporal_pbr_with_present_mode(
            instance,
            surface,
            width,
            height,
            ray_traced_shadows,
            PresentModePreference::Auto,
        )
        .await
    }

    /// Open a temporal PBR surface renderer with explicit present mode preference.
    pub async fn open_temporal_pbr_with_present_mode(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
        present_mode: PresentModePreference,
    ) -> Result<Self, RenderError> {
        Self::open_inner(
            instance,
            surface,
            [width, height],
            true,
            ray_traced_shadows,
            present_mode,
            |_, _, output| Ok((output, ())),
        )
        .await
        .map(|(renderer, ())| renderer)
    }

    /// Open a temporal renderer with independent render and presentation dimensions.
    pub async fn open_temporal(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        render_extent: [u32; 2],
    ) -> Result<Self, RenderError> {
        if render_extent.contains(&0) {
            return Err(RenderError::Temporal(
                "render extent must be nonzero".into(),
            ));
        }
        Self::open_temporal_with(instance, surface, [width, height], |_, _, _| {
            Ok((render_extent, ()))
        })
        .await
        .map(|(renderer, ())| renderer)
    }

    /// Let the temporal consumer negotiate an input extent on the presentation device.
    pub async fn open_temporal_with<T>(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        output: [u32; 2],
        setup: impl FnOnce(&wgpu::Device, &wgpu::Queue, [u32; 2]) -> Result<([u32; 2], T), RenderError>,
    ) -> Result<(Self, T), RenderError> {
        Self::open_inner(
            instance,
            surface,
            output,
            true,
            false,
            PresentModePreference::Auto,
            setup,
        )
        .await
    }

    async fn open_inner<T>(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        [width, height]: [u32; 2],
        temporal: bool,
        ray_traced_shadows: bool,
        present_mode: PresentModePreference,
        setup: impl FnOnce(&wgpu::Device, &wgpu::Queue, [u32; 2]) -> Result<([u32; 2], T), RenderError>,
    ) -> Result<(Self, T), RenderError> {
        let (width, height) = (width.max(1), height.max(1));
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
        {
            Ok(a) => a,
            Err(_) => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: true,
                    apply_limit_buckets: false,
                })
                .await
                .map_err(|_| RenderError::NoAdapter)?,
        };
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or(RenderError::Surface("adapter cannot present"))?;
        let caps = surface.get_capabilities(&adapter);
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or(RenderError::Surface("no supported surface format"))?;
        let supported_present_modes = caps.present_modes;
        config.present_mode = negotiate_present_mode(&supported_present_modes, present_mode);
        let (device, queue) = Renderer::request_device(&adapter, ray_traced_shadows, false).await?;
        let (extent, consumer) = setup(&device, &queue, [width, height])?;
        if extent.contains(&0) {
            return Err(RenderError::Temporal(
                "render extent must be nonzero".into(),
            ));
        }
        let renderer =
            Renderer::on_device(extent[0], extent[1], device, queue, config.format, temporal)?;
        let presentation = Self {
            renderer,
            config,
            supported_present_modes,
            surface,
            adapter: adapter.get_info(),
            has_temporal_color: false,
        };
        presentation.configure()?;
        Ok((presentation, consumer))
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// Current surface pixel dimensions `(width, height)`.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Resize the swapchain surface and underlying GPU renderer in place, preserving
    /// the device, queue, bindless scene, terrain, foliage, and skinning state.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        let width = width.max(1);
        let height = height.max(1);
        if self.config.width == width && self.config.height == height {
            return Ok(());
        }
        let (old_width, old_height) = (self.config.width, self.config.height);
        self.config.width = width;
        self.config.height = height;
        if let Err(err) = self.configure() {
            self.config.width = old_width;
            self.config.height = old_height;
            return Err(err);
        }
        self.renderer.resize(width, height);
        self.has_temporal_color = false;
        self.reset_temporal_history();
        Ok(())
    }

    /// Set the caller-supplied frame delta time in seconds for foliage wind,
    /// GPU particles, cinema post, and native upscaler dispatch.
    pub fn set_frame_dt(&mut self, dt_s: f32) {
        self.renderer.set_frame_dt(dt_s);
    }

    /// Return the current frame delta time in seconds.
    pub fn frame_dt(&self) -> f32 {
        self.renderer.frame_dt()
    }

    /// Set the explicit authoritative scene animation time in seconds.
    pub fn set_scene_time(&mut self, time_s: f32) {
        self.renderer.set_scene_time(time_s);
    }

    /// Return the current scene animation time in seconds.
    pub fn scene_time(&self) -> f32 {
        self.renderer.scene_time()
    }

    /// Upload or clear the heightfield terrain mesh.
    pub fn set_terrain(&mut self, terrain: Option<&crate::terrain::TerrainSystem>) {
        self.renderer.set_terrain(terrain);
    }

    /// Upload or clear GPU-instanced wind-swaying foliage.
    pub fn set_foliage(&mut self, instances: &[crate::terrain::FoliageInstance]) {
        self.renderer.set_foliage(instances);
    }

    /// Configure volumetric clouds.
    pub fn set_volumetric_clouds(&mut self, config: crate::VolumetricCloudsConfig) {
        self.renderer.set_volumetric_clouds(config);
    }

    /// Sync a scene snapshot (reusing unchanged static meshes and textures).
    pub fn try_sync_scene_snapshot(
        &mut self,
        snapshot: &crate::RenderSceneSnapshot,
    ) -> Result<crate::BindlessSyncStats, RenderError> {
        self.renderer.try_sync_scene_snapshot(snapshot)
    }

    /// Update a single entity's world transform and visibility in place in O(1).
    pub fn update_entity_transform(
        &mut self,
        entity_id: crate::RenderEntityId,
        transform: [[f32; 4]; 4],
        visible: bool,
    ) -> bool {
        self.renderer
            .update_entity_transform(entity_id, transform, visible)
    }

    /// Register a skinned character mesh for GPU compute skinning.
    pub fn register_skinned_mesh(
        &mut self,
        desc: &crate::skinning_rt::SkinnedMeshDesc,
    ) -> Result<crate::skinning_rt::SkinnedMeshHandle, RenderError> {
        self.renderer.register_skinned_mesh(desc)
    }

    /// Unregister a previously registered skinned character mesh.
    pub fn unregister_skinned_mesh(&mut self, entity_id: u64) -> bool {
        self.renderer.unregister_skinned_mesh(entity_id)
    }

    /// Upload per-frame bone matrices and morph weights for a skinned character.
    pub fn upload_skinning_frame(
        &mut self,
        upload: &crate::skinning_rt::SkinningUpload,
    ) -> Result<crate::skinning_rt::SkinningStats, RenderError> {
        self.renderer.upload_skinning_frame(upload)
    }

    /// Slice-based convenience wrapper for `upload_skinning_frame`.
    pub fn upload_skinning_frame_slices(
        &mut self,
        entity_id: u64,
        bones: &[[[f32; 4]; 4]],
        morph_weights: &[f32; crate::skinning_rt::MAX_ARKIT_MORPHS],
    ) -> Result<crate::skinning_rt::SkinningStats, RenderError> {
        self.renderer
            .upload_skinning_frame_slices(entity_id, bones, morph_weights)
    }

    pub fn present_mode(&self) -> wgpu::PresentMode {
        self.config.present_mode
    }

    pub fn supported_present_modes(&self) -> &[wgpu::PresentMode] {
        &self.supported_present_modes
    }

    pub fn set_present_mode(
        &mut self,
        pref: PresentModePreference,
    ) -> Result<wgpu::PresentMode, RenderError> {
        let negotiated = negotiate_present_mode(&self.supported_present_modes, pref);
        self.config.present_mode = negotiated;
        self.configure()?;
        Ok(negotiated)
    }

    pub fn device_queue(&self) -> (&wgpu::Device, &wgpu::Queue) {
        self.renderer.device_queue().unwrap()
    }

    pub fn set_scene(&mut self, camera: Camera, instances: &[MeshInstance]) {
        self.renderer.set_camera(camera);
        self.renderer.set_instances(instances);
    }

    pub fn set_light(&mut self, light: Light) {
        self.renderer.set_light(light);
    }

    pub fn set_point_lights(&mut self, lights: &[PointLight]) {
        self.renderer.set_point_lights(lights);
    }

    pub fn set_particles(&mut self, particles: &[crate::ParticleGpu]) {
        self.renderer.set_particles(particles);
    }

    pub fn point_lights(&self) -> &[PointLight] {
        self.renderer.point_lights()
    }

    pub fn set_render_scale(&mut self, scale: f32) -> Result<(), RenderError> {
        self.renderer.set_render_scale(scale)
    }

    pub fn render_scale(&self) -> f32 {
        self.renderer.render_scale()
    }

    pub fn render_size(&self) -> (u32, u32) {
        self.renderer.render_size()
    }

    pub fn set_rcas_sharpness(&mut self, sharpness: f32) {
        self.renderer.set_rcas_sharpness(sharpness);
    }

    pub fn set_rt_denoise(&mut self, strength: f32) {
        self.renderer.set_rt_denoise(strength);
    }

    pub fn set_atmosphere(
        &mut self,
        fog_density: f32,
        fog_height_falloff: f32,
        fog_color: [f32; 3],
        bloom_intensity: f32,
        godray_strength: f32,
    ) {
        self.renderer.set_atmosphere(
            fog_density,
            fog_height_falloff,
            fog_color,
            bloom_intensity,
            godray_strength,
        );
    }

    pub fn set_sun_angular_radius(&mut self, degrees: f32) -> Result<(), RenderError> {
        self.renderer.set_sun_angular_radius(degrees)
    }

    pub fn set_ray_traced_skylight(&mut self, enabled: bool) -> Result<(), RenderError> {
        self.renderer.set_ray_traced_skylight(enabled)
    }

    pub fn set_ray_traced_skylight_samples(&mut self, samples: u32) -> Result<(), RenderError> {
        self.renderer.set_ray_traced_skylight_samples(samples)
    }

    pub fn set_ray_traced_reflections(&mut self, samples: u32) -> Result<(), RenderError> {
        self.renderer.set_ray_traced_reflections(samples)
    }

    pub fn set_ray_traced_gi(&mut self, enabled: bool) -> Result<(), RenderError> {
        self.renderer.set_ray_traced_gi(enabled)
    }

    pub fn set_tone_map(&mut self, mode: ToneMap) {
        self.renderer.set_tone_map(mode);
    }

    pub fn apply_graphics_preset(&mut self, preset: GraphicsPreset) {
        self.renderer.apply_graphics_preset(preset);
    }

    pub fn graphics_preset(&self) -> GraphicsPreset {
        self.renderer.graphics_preset()
    }

    pub fn set_upscaler_config(&mut self, cfg: UpscalerConfig) {
        self.renderer.set_upscaler_config(cfg);
    }

    pub fn upscaler_telemetry(&self) -> crate::RuntimeUpscalerTelemetry {
        self.renderer.upscaler_telemetry()
    }

    pub fn meshlet_streaming_stats(&self) -> crate::MeshletStreamingStats {
        self.renderer.meshlet_streaming_stats()
    }

    pub fn set_cinema_post_config(&mut self, cfg: CinemaPostConfig) {
        self.renderer.set_cinema_post_config(cfg);
    }

    pub fn set_rtao_config(&mut self, cfg: RtaoConfig) {
        self.renderer.set_rtao_config(cfg);
    }

    pub fn set_volumetric_rt_config(&mut self, cfg: VolumetricRtConfig) {
        self.renderer.set_volumetric_rt_config(cfg);
    }

    pub fn set_rt_reflections_config(&mut self, cfg: RtReflectionsConfig) {
        self.renderer.set_rt_reflections_config(cfg);
    }

    pub fn set_path_tracer_config(&mut self, cfg: PathTracerConfig) {
        self.renderer.set_path_tracer_config(cfg);
    }

    pub fn set_restir_gi_enabled(&mut self, enabled: bool) {
        self.renderer.set_restir_gi_enabled(enabled);
    }

    pub fn set_atmosphere_config(&mut self, cfg: AtmosphereConfig) {
        self.renderer.set_atmosphere_config(cfg);
    }

    pub fn set_visbuffer_enabled(&mut self, enabled: bool) {
        self.renderer.set_visbuffer_enabled(enabled);
    }

    #[cfg(feature = "cook")]
    pub fn configure_virtual_texturing(
        &mut self,
        config: crate::VTexBudgetConfig,
    ) -> Result<(), RenderError> {
        self.renderer.configure_virtual_texturing(config)
    }

    pub fn set_exposure(&mut self, exposure: f32) -> Result<(), RenderError> {
        self.renderer.set_exposure(exposure)
    }

    pub fn set_clear(&mut self, clear: ClearColor) {
        self.renderer.set_clear(clear);
    }

    pub fn set_hdr_environment(
        &mut self,
        map: Option<HdrEnvironment<'_>>,
    ) -> Result<(), RenderError> {
        self.renderer.set_hdr_environment(map)
    }

    pub fn set_environment_yaw(&mut self, degrees: f32) -> Result<(), RenderError> {
        self.renderer.set_environment_yaw(degrees)
    }

    pub fn set_ibl_intensity(&mut self, intensity: f32) {
        self.renderer.set_ibl_intensity(intensity);
    }

    pub fn set_ssr(&mut self, enabled: bool) {
        self.renderer.set_ssr(enabled);
    }

    pub fn set_bounce_field(&mut self, enabled: bool) {
        self.renderer.set_bounce_field(enabled);
    }

    pub fn set_indexed_meshes(&mut self, meshes: &[IndexedMesh]) -> Result<(), RenderError> {
        self.renderer.set_indexed_meshes(meshes)
    }

    pub fn set_textured_indexed_meshes(
        &mut self,
        meshes: &[IndexedMesh],
        base_colors: &[Option<OpaqueBaseColor<'_>>],
    ) -> Result<(), RenderError> {
        self.renderer
            .set_textured_indexed_meshes(meshes, base_colors)
    }

    pub fn set_material_indexed_meshes(
        &mut self,
        meshes: &[IndexedMesh],
        materials: &[Option<PbrTextureSet<'_>>],
    ) -> Result<(), RenderError> {
        self.renderer.set_material_indexed_meshes(meshes, materials)
    }

    pub fn set_indexed_materials(
        &mut self,
        meshes: &[IndexedMesh],
        materials: &[Option<IndexedMaterial<'_>>],
    ) -> Result<(), RenderError> {
        self.renderer.set_indexed_materials(meshes, materials)
    }

    pub fn indexed_texture_count(&self) -> usize {
        self.renderer.indexed_texture_count()
    }

    /// Replace the scene while preserving prior transforms of objects with matching IDs.
    pub fn set_temporal_scene(
        &mut self,
        camera: Camera,
        instances: &[TemporalInstance],
    ) -> Result<(), RenderError> {
        self.renderer.set_temporal_scene(camera, instances)
    }

    /// Projection offset in render pixels, positive right/down. Motion excludes this offset.
    pub fn set_temporal_jitter(&mut self, jitter: [f32; 2]) -> Result<(), RenderError> {
        self.renderer.set_temporal_jitter(jitter)
    }

    /// Enable or disable native temporal antialiasing on a temporal surface renderer.
    pub fn set_temporal_aa(&mut self, enabled: bool) -> Result<(), RenderError> {
        self.renderer.set_temporal_aa(enabled)
    }

    /// Clear prior transforms after a scene change, camera cut, or provider failure.
    pub fn reset_temporal_history(&mut self) {
        self.renderer.reset_temporal_history();
    }

    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    pub fn renderer_mut(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    /// Returns true after a successful acquire, draw submission and present call.
    pub fn present(&mut self) -> Result<bool, RenderError> {
        self.present_after(Some(true), |_, _| Ok(()))
    }

    /// Draw the 3D frame, then run a post-3D overlay callback (e.g. game UI/HUD) on the same
    /// acquired swapchain view before presenting.
    pub fn present_with_overlay(
        &mut self,
        overlay: impl FnOnce(
            &wgpu::Device,
            &wgpu::Queue,
            &wgpu::TextureView,
            wgpu::TextureFormat,
            u32,
            u32,
        ) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let format = self.config.format;
        let width = self.config.width;
        let height = self.config.height;
        self.present_after(Some(true), |renderer, view| {
            let (device, queue) = renderer
                .device_queue()
                .ok_or(RenderError::Surface("renderer has no GPU device"))?;
            overlay(device, queue, view, format, width, height)
        })
    }

    /// Give the consumer access to the submitted temporal inputs and the acquired output view.
    /// The callback may enqueue work on the same queue before presentation.
    pub fn present_with(
        &mut self,
        after_draw: impl FnOnce(TemporalFrame<'_>, &wgpu::TextureView) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        self.present_temporal(true, after_draw)
    }

    /// The callback writes the final surface image instead of the built-in post pass.
    pub fn present_composited(
        &mut self,
        compose: impl FnOnce(TemporalFrame<'_>, &wgpu::TextureView) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        self.present_temporal(false, compose)
    }

    /// Present the last rendered temporal color again through a new surface view.
    /// This does not record scene geometry or advance motion history.
    pub fn present_last_composited(
        &mut self,
        compose: impl FnOnce(TemporalFrame<'_>, &wgpu::TextureView) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        if !self.has_temporal_color {
            return Err(RenderError::Surface("no temporal image has been rendered"));
        }
        self.present_after(None, |renderer, view| {
            compose(renderer.temporal_frame()?, view)
        })
    }

    fn present_temporal(
        &mut self,
        draw_post: bool,
        after_draw: impl FnOnce(TemporalFrame<'_>, &wgpu::TextureView) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        self.renderer.temporal_frame()?;
        self.present_after(Some(draw_post), |renderer, output_view| {
            after_draw(renderer.temporal_frame()?, output_view)
        })
    }

    fn present_after(
        &mut self,
        draw: Option<bool>,
        after_draw: impl FnOnce(&Renderer, &wgpu::TextureView) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        use wgpu::CurrentSurfaceTexture as Acquire;
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            Acquire::Success(frame) => (frame, false),
            Acquire::Suboptimal(frame) => (frame, true),
            Acquire::Timeout | Acquire::Occluded => return Ok(false),
            Acquire::Outdated => {
                self.reset_temporal_history();
                self.configure()?;
                return Ok(false);
            }
            Acquire::Lost => return Err(RenderError::Surface("window surface lost")),
            Acquire::Validation => {
                return Err(RenderError::Surface("frame acquire validation failed"))
            }
        };
        let view = frame.texture.create_view(&Default::default());
        if let Some(draw_post) = draw {
            self.renderer.upload_and_draw(Some(&view), draw_post);
            self.has_temporal_color = self
                .renderer
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.temporal.is_some());
        }
        if let Err(error) = after_draw(&self.renderer, &view) {
            self.has_temporal_color = false;
            self.reset_temporal_history();
            return Err(error);
        }
        drop(view);
        self.renderer.gpu.as_ref().unwrap().queue.present(frame);
        if reconfigure {
            self.reset_temporal_history();
            self.configure()?;
        }
        Ok(true)
    }

    pub fn wait_idle(&self, timeout: std::time::Duration) -> Result<(), wgpu::PollError> {
        self.renderer
            .gpu
            .as_ref()
            .unwrap()
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(timeout),
            })?;
        Ok(())
    }

    fn configure(&self) -> Result<(), RenderError> {
        let (device, _) = self.device_queue();
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        self.surface.configure(device, &self.config);
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(RenderError::SurfaceConfiguration(error.to_string()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiate_present_mode_handles_all_preferences_and_fallbacks() {
        let full = [
            wgpu::PresentMode::Fifo,
            wgpu::PresentMode::FifoRelaxed,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
        ];
        assert_eq!(
            negotiate_present_mode(&full, PresentModePreference::Auto),
            wgpu::PresentMode::Immediate
        );
        assert_eq!(
            negotiate_present_mode(&full, PresentModePreference::Immediate),
            wgpu::PresentMode::Immediate
        );
        assert_eq!(
            negotiate_present_mode(&full, PresentModePreference::Mailbox),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(
            negotiate_present_mode(&full, PresentModePreference::Fifo),
            wgpu::PresentMode::Fifo
        );

        // Fallbacks when primary preference is absent
        assert_eq!(
            negotiate_present_mode(
                &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Mailbox],
                PresentModePreference::Auto
            ),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(
            negotiate_present_mode(
                &[wgpu::PresentMode::Fifo, wgpu::PresentMode::FifoRelaxed],
                PresentModePreference::Immediate
            ),
            wgpu::PresentMode::FifoRelaxed
        );
        assert_eq!(
            negotiate_present_mode(
                &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate],
                PresentModePreference::Mailbox
            ),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            negotiate_present_mode(
                &[wgpu::PresentMode::Fifo, wgpu::PresentMode::FifoRelaxed],
                PresentModePreference::Mailbox
            ),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            negotiate_present_mode(
                &[wgpu::PresentMode::Immediate, wgpu::PresentMode::FifoRelaxed, wgpu::PresentMode::Fifo],
                PresentModePreference::Mailbox
            ),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            negotiate_present_mode(&[wgpu::PresentMode::Fifo], PresentModePreference::Mailbox),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            negotiate_present_mode(&[], PresentModePreference::Auto),
            wgpu::PresentMode::Fifo
        );
    }
}
