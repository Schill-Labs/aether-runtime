//! AMD FSR Frame Generation on a native DX12 queue, without swapchain hooks.
use crate::{dx12_upscale, TemporalFrame};
use glam::Vec3;
use std::error::Error;
use std::ffi::{c_char, c_void, CStr, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};
use wgpu::hal::api::Dx12;
use windows_core::Interface;

unsafe extern "C" {
    fn aether_framegen_create(
        path: *const u16,
        device: *mut c_void,
        queue: *mut c_void,
        width: u32,
        height: u32,
        result: *mut *mut c_void,
        provider: *mut *const c_char,
        version_id: *mut u64,
    ) -> u32;
    fn aether_framegen_dispatch(
        context: *mut c_void,
        color: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
        output: *mut c_void,
        frame_id: u64,
        reset: u32,
        camera: *const f32,
    ) -> u32;
    fn aether_framegen_destroy(context: *mut c_void);
}

pub struct AmdFrameGeneration {
    context: NonNull<c_void>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    provider: String,
    version_id: u64,
    size: [u32; 2],
    frame_id: u64,
    output: wgpu::Texture,
    pending: Option<[wgpu::Texture; 3]>,
}

impl AmdFrameGeneration {
    /// Open manual generation with scene-linear HDR color at the depth and motion extent.
    pub fn open(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        loader: &Path,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn Error>> {
        let max = device.limits().max_texture_dimension_2d;
        if size.into_iter().any(|axis| axis == 0 || axis > max) {
            return Err("invalid frame-generation dimensions".into());
        }
        let loader = loader.canonicalize()?;
        if loader.file_name() != Some(OsStr::new("amd_fidelityfx_loader_dx12.dll"))
            || !loader
                .with_file_name("amd_fidelityfx_framegeneration_dx12.dll")
                .is_file()
        {
            return Err("place the AMD frame-generation DLL next to its DX12 loader".into());
        }
        let path: Vec<u16> = loader.as_os_str().encode_wide().chain([0]).collect();
        let mut context = ptr::null_mut();
        let mut provider = ptr::null();
        let mut version_id = 0;
        {
            let native =
                unsafe { device.as_hal::<Dx12>() }.ok_or("frame generation requires DX12")?;
            check("initialize", unsafe {
                aether_framegen_create(
                    path.as_ptr(),
                    native.raw_device().as_raw(),
                    native.raw_queue().as_raw(),
                    size[0],
                    size[1],
                    &mut context,
                    &mut provider,
                    &mut version_id,
                )
            })?;
        }
        let context = NonNull::new(context).ok_or("AMD returned no frame-generation context")?;
        let provider = unsafe { CStr::from_ptr(provider) }
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            context,
            device: device.clone(),
            queue: queue.clone(),
            provider,
            version_id,
            size,
            frame_id: 0,
            output: dx12_upscale::create_output(device, queue, size),
            pending: None,
        })
    }

    pub fn provider(&self) -> (&str, u64) {
        (&self.provider, self.version_id)
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Submit a real frame in sequence and wait for the SDK's output. A reset
    /// initializes history and may produce output equivalent to the source frame.
    ///
    /// # Safety
    /// Textures must be initialized by this device and queue. Do not use them or the
    /// output on another queue or concurrently during the dispatch.
    pub unsafe fn dispatch(
        &mut self,
        frame: TemporalFrame<'_>,
        elapsed_ms: f32,
    ) -> Result<(), Box<dyn Error>> {
        if self.pending.is_some() {
            return Err("a prior frame-generation submission failed".into());
        }
        if frame.device != &self.device || frame.queue != &self.queue {
            return Err("frame generation must use its initialization device and queue".into());
        }
        let inputs = [frame.color, frame.depth, frame.motion_vectors];
        let formats = [
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureFormat::Rg16Float,
        ];
        if frame.color == &self.output
            || inputs.into_iter().zip(formats).any(|(texture, format)| {
                [texture.width(), texture.height()] != self.size
                    || texture.format() != format
                    || texture.dimension() != wgpu::TextureDimension::D2
                    || texture.sample_count() != 1
                    || texture.depth_or_array_layers() != 1
                    || !texture
                        .usage()
                        .contains(wgpu::TextureUsages::TEXTURE_BINDING)
            })
        {
            return Err("invalid frame-generation inputs".into());
        }
        let camera = frame.camera;
        let forward =
            (Vec3::from_array(camera.target) - Vec3::from_array(camera.eye)).normalize_or_zero();
        let right = forward
            .cross(Vec3::from_array(camera.up))
            .normalize_or_zero();
        let up = right.cross(forward);
        let mut params = [0.0; 18];
        params[..6].copy_from_slice(&[
            frame.jitter[0],
            frame.jitter[1],
            elapsed_ms,
            camera.znear,
            camera.zfar,
            camera.fovy_deg.to_radians(),
        ]);
        params[6..9].copy_from_slice(&camera.eye);
        params[9..12].copy_from_slice(&up.to_array());
        params[12..15].copy_from_slice(&right.to_array());
        params[15..18].copy_from_slice(&forward.to_array());
        if !params.iter().all(|value| value.is_finite())
            || elapsed_ms <= 0.0
            || camera.znear <= 0.0
            || camera.zfar <= camera.znear
            || camera.fovy_deg <= 0.0
            || camera.fovy_deg >= 180.0
            || up == Vec3::ZERO
        {
            return Err("invalid frame-generation camera or timing".into());
        }
        let next = self.frame_id.checked_add(1).ok_or("frame ID exhausted")?;

        dx12_upscale::prepare_dispatch(&self.device, &self.queue, inputs, &self.output);
        let [color, depth, motion, output] = [inputs[0], inputs[1], inputs[2], &self.output]
            .map(|texture| unsafe { texture.as_hal::<Dx12>() });
        let raw = |texture: &wgpu::hal::dx12::Texture| unsafe { texture.raw_resource().as_raw() };
        let (Some(color), Some(depth), Some(motion), Some(output)) = (color, depth, motion, output)
        else {
            return Err("expected native DX12 frame-generation textures".into());
        };
        self.pending = Some(inputs.map(wgpu::Texture::clone));
        check("dispatch", unsafe {
            aether_framegen_dispatch(
                self.context.as_ptr(),
                raw(&color),
                raw(&depth),
                raw(&motion),
                raw(&output),
                self.frame_id,
                u32::from(frame.reset || self.frame_id == 0),
                params.as_ptr(),
            )
        })?;
        self.pending = None;
        self.frame_id = next;
        Ok(())
    }

    /// Capture an input color or the generated output on this device.
    pub fn capture_rgba16(&self, color: &wgpu::Texture) -> Result<Vec<u8>, Box<dyn Error>> {
        if self.pending.is_some()
            || color.format() != wgpu::TextureFormat::Rgba16Float
            || [color.width(), color.height()] != self.size
            || color.dimension() != wgpu::TextureDimension::D2
            || color.sample_count() != 1
            || color.depth_or_array_layers() != 1
            || !color.usage().contains(wgpu::TextureUsages::COPY_SRC)
        {
            return Err("invalid frame-generation readback".into());
        }
        dx12_upscale::capture_rgba16(&self.device, &self.queue, color)
    }
}

impl Drop for AmdFrameGeneration {
    fn drop(&mut self) {
        unsafe { aether_framegen_destroy(self.context.as_ptr()) }
    }
}

fn check(step: &str, status: u32) -> Result<(), Box<dyn Error>> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("AMD frame generation {step} failed (0x{status:08x})").into())
    }
}
