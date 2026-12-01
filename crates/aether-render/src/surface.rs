use crate::{
    Camera, Light, MeshInstance, RenderError, Renderer, TemporalFrame, TemporalInstance,
    MAX_INSTANCES,
};

/// Fixed-size surface driven by the same device and queue as the PBR passes.
pub struct SurfaceRenderer<'window> {
    renderer: Renderer,
    surface: wgpu::Surface<'window>,
    config: wgpu::SurfaceConfiguration,
    adapter: wgpu::AdapterInfo,
}

impl<'window> SurfaceRenderer<'window> {
    pub async fn open(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        Self::open_inner(instance, surface, width, height, None).await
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
        Self::open_inner(instance, surface, width, height, Some(render_extent)).await
    }

    async fn open_inner(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
        render_extent: Option<[u32; 2]>,
    ) -> Result<Self, RenderError> {
        let (width, height) = (width.max(1), height.max(1));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or(RenderError::Surface("adapter cannot present"))?;
        config.format = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(wgpu::TextureFormat::is_srgb)
            .ok_or(RenderError::Surface("no sRGB surface format"))?;
        config.present_mode = wgpu::PresentMode::Fifo;
        let [render_width, render_height] = render_extent.unwrap_or([width, height]);
        let renderer = Renderer::on_adapter(
            render_width,
            render_height,
            &adapter,
            config.format,
            render_extent.is_some(),
        )
        .await?;
        let presentation = Self {
            renderer,
            config,
            surface,
            adapter: adapter.get_info(),
        };
        presentation.configure()?;
        Ok(presentation)
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn device_queue(&self) -> (&wgpu::Device, &wgpu::Queue) {
        let gpu = self.renderer.gpu.as_ref().unwrap();
        (&gpu.device, &gpu.queue)
    }

    pub fn set_scene(&mut self, camera: Camera, instances: &[MeshInstance]) {
        self.renderer.set_camera(camera);
        self.renderer.set_instances(instances);
        if let Some(temporal) = &mut self.renderer.gpu.as_mut().unwrap().temporal {
            temporal.set_ordered_ids(self.renderer.instances.len());
        }
    }

    pub fn set_light(&mut self, light: Light) {
        self.renderer.set_light(light);
    }

    /// Replace the scene while preserving prior transforms of objects with matching IDs.
    pub fn set_temporal_scene(
        &mut self,
        camera: Camera,
        instances: &[TemporalInstance],
    ) -> Result<(), RenderError> {
        if instances.len() > MAX_INSTANCES as usize {
            return Err(RenderError::Temporal("too many instances".into()));
        }
        self.renderer
            .gpu
            .as_mut()
            .unwrap()
            .temporal
            .as_mut()
            .ok_or_else(temporal_disabled)?
            .set_ids(instances)?;
        self.renderer.set_camera(camera);
        self.renderer.instances.clear();
        self.renderer
            .instances
            .extend(instances.iter().map(|instance| instance.mesh));
        Ok(())
    }

    /// Projection offset in render pixels, positive right/down. Motion excludes this offset.
    pub fn set_temporal_jitter(&mut self, jitter: [f32; 2]) -> Result<(), RenderError> {
        if !jitter.iter().all(|value| value.is_finite()) {
            return Err(RenderError::Temporal("jitter must be finite".into()));
        }
        self.renderer
            .gpu
            .as_mut()
            .unwrap()
            .temporal
            .as_mut()
            .ok_or_else(temporal_disabled)?
            .jitter = jitter;
        Ok(())
    }

    /// Clear prior transforms after a scene change, camera cut, or provider failure.
    pub fn reset_temporal_history(&mut self) {
        if let Some(temporal) = &mut self.renderer.gpu.as_mut().unwrap().temporal {
            temporal.reset();
        }
    }

    /// Returns true after a successful acquire, draw submission and present call.
    pub fn present(&mut self) -> Result<bool, RenderError> {
        self.present_after(true, |_, _| Ok(()))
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

    fn present_temporal(
        &mut self,
        draw_post: bool,
        after_draw: impl FnOnce(TemporalFrame<'_>, &wgpu::TextureView) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        if self.renderer.gpu.as_ref().unwrap().temporal.is_none() {
            return Err(temporal_disabled());
        }
        self.present_after(draw_post, |renderer, output_view| {
            let gpu = renderer.gpu.as_ref().unwrap();
            let temporal = gpu.temporal.as_ref().unwrap();
            after_draw(
                TemporalFrame {
                    device: &gpu.device,
                    queue: &gpu.queue,
                    color: &temporal.color,
                    depth: &gpu.pbr.depth_tex,
                    motion_vectors: &temporal.motion,
                    width: renderer.width,
                    height: renderer.height,
                    camera: renderer.camera,
                    jitter: temporal.jitter,
                    reset: temporal.reset,
                },
                output_view,
            )
        })
    }

    fn present_after(
        &mut self,
        draw_post: bool,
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
        self.renderer.upload_and_draw(Some(&view), draw_post);
        if let Err(error) = after_draw(&self.renderer, &view) {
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

fn temporal_disabled() -> RenderError {
    RenderError::Temporal("surface was opened without temporal inputs".into())
}
