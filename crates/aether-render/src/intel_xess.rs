//! Intel XeSS Super Resolution on Aether's DX12 queue.
use crate::{dx12_upscale, TemporalFrame};
use std::error::Error;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};
use wgpu::hal::api::Dx12;
use windows_core::Interface;

unsafe extern "C" {
    fn aether_xess_create(
        dll: *const u16,
        device: *mut c_void,
        queue: *mut c_void,
        width: u32,
        height: u32,
        context: *mut *mut c_void,
        input: *mut u32,
        version: *mut u16,
    ) -> i32;
    fn aether_xess_dispatch(
        context: *mut c_void,
        color: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
        output: *mut c_void,
        jitter_x: f32,
        jitter_y: f32,
        reset: u32,
    ) -> i32;
    fn aether_xess_destroy(context: *mut c_void);
}

pub struct IntelXess {
    context: NonNull<c_void>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    input: [u32; 2],
    version: [u16; 3],
    output: wgpu::Texture,
    // Preserve wgpu allocations if a failed native submission is still in flight.
    pending: Option<[wgpu::Texture; 3]>,
}

impl IntelXess {
    /// Open XeSS Performance mode using the supplied Intel x64 SDK DLL.
    pub fn open(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dll: &Path,
        output: [u32; 2],
    ) -> Result<Self, Box<dyn Error>> {
        if device.adapter_info().backend != wgpu::Backend::Dx12 {
            return Err("XeSS requires a compatible DX12 device".into());
        }
        let max = device.limits().max_texture_dimension_2d;
        if output.into_iter().any(|axis| axis == 0 || axis > max) {
            return Err("invalid XeSS output dimensions".into());
        }
        let dll = dll.canonicalize()?;
        if dll.file_name() != Some(OsStr::new("libxess.dll")) || !dll.is_file() {
            return Err("expected the Intel SDK libxess.dll".into());
        }
        let path: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
        let mut context = ptr::null_mut();
        let mut input = [0; 2];
        let mut version = [0; 3];
        {
            let native = unsafe { device.as_hal::<Dx12>() }.ok_or("missing DX12 device")?;
            check("initialize", unsafe {
                aether_xess_create(
                    path.as_ptr(),
                    native.raw_device().as_raw(),
                    native.raw_queue().as_raw(),
                    output[0],
                    output[1],
                    &mut context,
                    input.as_mut_ptr(),
                    version.as_mut_ptr(),
                )
            })?;
        }
        let context = NonNull::new(context).ok_or("XeSS returned no context")?;
        Ok(Self {
            context,
            device: device.clone(),
            queue: queue.clone(),
            input,
            version,
            output: dx12_upscale::create_output(device, queue, output),
            pending: None,
        })
    }

    /// SDK-selected render size for this output extent and quality mode.
    pub fn input_extent(&self) -> [u32; 2] {
        self.input
    }

    pub fn version(&self) -> [u16; 3] {
        self.version
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Run XeSS and wait for its DX12 submission. The SDK converts Aether's
    /// previous-minus-current vectors to its own sign convention.
    ///
    /// # Safety
    /// The frame's textures must be initialized by this device and queue. Do not submit
    /// other work touching these textures or the output concurrently with dispatch.
    pub unsafe fn dispatch(&mut self, frame: TemporalFrame<'_>) -> Result<(), Box<dyn Error>> {
        if self.pending.is_some() {
            return Err("a prior XeSS submission failed".into());
        }
        if frame.device != &self.device || frame.queue != &self.queue {
            return Err("XeSS frame must use its initialization device and queue".into());
        }
        let inputs = [frame.color, frame.depth, frame.motion_vectors];
        let formats = [
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureFormat::Rg16Float,
        ];
        if inputs.into_iter().zip(formats).any(|(texture, format)| {
            [texture.width(), texture.height()] != self.input
                || texture.format() != format
                || texture.dimension() != wgpu::TextureDimension::D2
                || texture.sample_count() != 1
                || texture.depth_or_array_layers() != 1
                || !texture
                    .usage()
                    .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        }) || !frame.jitter.iter().all(|j| j.is_finite() && j.abs() <= 0.5)
        {
            return Err("invalid XeSS frame textures or jitter".into());
        }

        dx12_upscale::prepare_dispatch(&self.device, &self.queue, inputs, &self.output);
        let [color, depth, motion, output] = [inputs[0], inputs[1], inputs[2], &self.output]
            .map(|texture| unsafe { texture.as_hal::<Dx12>() });
        let raw = |texture: &wgpu::hal::dx12::Texture| unsafe { texture.raw_resource().as_raw() };
        let (Some(color), Some(depth), Some(motion), Some(output)) = (color, depth, motion, output)
        else {
            return Err("expected native DX12 frame textures".into());
        };
        self.pending = Some(inputs.map(wgpu::Texture::clone));
        check("execute", unsafe {
            aether_xess_dispatch(
                self.context.as_ptr(),
                raw(&color),
                raw(&depth),
                raw(&motion),
                raw(&output),
                frame.jitter[0],
                frame.jitter[1],
                u32::from(frame.reset),
            )
        })?;
        self.pending = None;
        Ok(())
    }

    pub fn capture_rgba16(&self) -> Result<Vec<u8>, Box<dyn Error>> {
        if self.pending.is_some() {
            return Err("a prior XeSS submission failed".into());
        }
        dx12_upscale::capture_rgba16(&self.device, &self.queue, &self.output)
    }
}

impl Drop for IntelXess {
    fn drop(&mut self) {
        unsafe { aether_xess_destroy(self.context.as_ptr()) }
    }
}

fn check(step: &str, status: i32) -> Result<(), Box<dyn Error>> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("XeSS {step} failed ({status}, 0x{status:08x})").into())
    }
}
