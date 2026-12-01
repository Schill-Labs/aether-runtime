//! Optional Windows DX12 adapter for the official AMD FSR SDK 2.4 loader.

use crate::Camera;
use std::error::Error;
use std::ffi::{c_char, c_void, CStr, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};
use wgpu::hal::api::Dx12;
use windows_core::Interface;

unsafe extern "C" {
    fn aether_fsr_create(
        path: *const u16,
        device: *mut c_void,
        queue: *mut c_void,
        render_width: u32,
        render_height: u32,
        output_width: u32,
        output_height: u32,
        result: *mut *mut c_void,
        provider: *mut *const c_char,
    ) -> u32;
    fn aether_fsr_dispatch(
        context: *mut c_void,
        color: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
        output: *mut c_void,
        render_width: u32,
        render_height: u32,
        output_width: u32,
        output_height: u32,
        parameters: *const f32,
        reset: u32,
    ) -> u32;
    fn aether_fsr_jitter(context: *mut c_void, frame: u32, result: *mut f32) -> u32;
    fn aether_fsr_destroy(context: *mut c_void);
}

pub struct UpscaleFrame<'a> {
    pub color: &'a wgpu::Texture,
    pub depth: &'a wgpu::Texture,
    pub motion_vectors: &'a wgpu::Texture,
    pub camera: Camera,
    pub jitter: [f32; 2],
    pub elapsed_ms: f32,
    pub reset: bool,
}

pub struct AmdFsr {
    context: NonNull<c_void>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    provider: String,
    input_size: [u32; 2],
    output: wgpu::Texture,
    // Match the DX12 allocator ring. Keep each wgpu allocation alive through its vendor fence.
    in_flight: [Option<[wgpu::Texture; 3]>; 3],
    submitted: usize,
}

impl AmdFsr {
    pub fn open(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        loader: &Path,
        input_size: [u32; 2],
        output_size: [u32; 2],
    ) -> Result<Self, Box<dyn Error>> {
        let max = device.limits().max_texture_dimension_2d;
        if input_size
            .into_iter()
            .zip(output_size)
            .any(|(input, output)| input == 0 || input > output || output > max)
        {
            return Err("invalid FSR image dimensions".into());
        }
        let loader = loader.canonicalize()?;
        if loader.file_name() != Some(OsStr::new("amd_fidelityfx_loader_dx12.dll")) {
            return Err("expected the AMD FSR DX12 loader DLL".into());
        }
        let path: Vec<u16> = loader.as_os_str().encode_wide().chain([0]).collect();
        let mut context = ptr::null_mut();
        let mut provider = ptr::null();
        {
            // The SDK retains the native device and queue through its context lifetime.
            let native = unsafe { device.as_hal::<Dx12>() }.ok_or("FSR requires a DX12 device")?;
            let status = unsafe {
                aether_fsr_create(
                    path.as_ptr(),
                    native.raw_device().as_raw(),
                    native.raw_queue().as_raw(),
                    input_size[0],
                    input_size[1],
                    output_size[0],
                    output_size[1],
                    &mut context,
                    &mut provider,
                )
            };
            check("create context", status)?;
        }
        let context = NonNull::new(context).expect("successful AMD context creation returned null");
        let provider = unsafe { CStr::from_ptr(provider) }
            .to_string_lossy()
            .into_owned();
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("AMD FSR linear HDR output"),
            size: wgpu::Extent3d {
                width: output_size[0],
                height: output_size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = output.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        // Mark the output initialized so wgpu will preserve the SDK's first write.
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        queue.submit([encoder.finish()]);
        Ok(Self {
            context,
            device: device.clone(),
            queue: queue.clone(),
            provider,
            input_size,
            output,
            in_flight: [None, None, None],
            submitted: 0,
        })
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Read the actual SDK output as tightly packed, top-to-bottom RGBA16F.
    pub fn capture_rgba16(&self) -> Result<Vec<u8>, Box<dyn Error>> {
        use std::{sync::mpsc, time::Duration};
        let extent = self.output.size();
        let row = extent.width * 8;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row = row.div_ceil(alignment) * alignment;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("FSR HDR capture"),
            size: u64::from(padded_row) * u64::from(extent.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: None,
                },
            },
            extent,
        );
        let submission = self.queue.submit([encoder.finish()]);
        let (send, receive) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = send.send(result);
            });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(10)),
        })?;
        receive.recv_timeout(Duration::from_secs(1))??;
        let data = buffer.slice(..).get_mapped_range()?;
        Ok(data
            .chunks_exact(padded_row as usize)
            .flat_map(|slice| &slice[..row as usize])
            .copied()
            .collect())
    }

    pub fn jitter(&mut self, frame: u32) -> Result<[f32; 2], Box<dyn Error>> {
        let mut offset = [0.0; 2];
        check("query jitter", unsafe {
            aether_fsr_jitter(self.context.as_ptr(), frame, offset.as_mut_ptr())
        })?;
        Ok(offset)
    }

    /// Runs the selected SDK provider on the renderer's DX12 queue.
    ///
    /// # Safety
    /// The textures must be initialized resources on this device. No other thread may
    /// submit commands touching them or the output concurrently with this dispatch.
    pub unsafe fn dispatch(&mut self, frame: UpscaleFrame<'_>) -> Result<(), Box<dyn Error>> {
        let inputs = [frame.color, frame.depth, frame.motion_vectors];
        let formats = [
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureFormat::Rg16Float,
        ];
        if inputs.into_iter().zip(formats).any(|(texture, format)| {
            [texture.width(), texture.height()] != self.input_size
                || texture.format() != format
                || texture.sample_count() != 1
                || texture.depth_or_array_layers() != 1
                || !texture
                    .usage()
                    .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        }) || !frame.elapsed_ms.is_finite()
            || frame.elapsed_ms <= 0.0
        {
            return Err("invalid FSR frame inputs".into());
        }
        let parameters = [
            frame.jitter[0],
            frame.jitter[1],
            frame.elapsed_ms,
            frame.camera.znear,
            frame.camera.zfar,
            frame.camera.fovy_deg.to_radians(),
        ];
        if !parameters.iter().all(|value| value.is_finite())
            || frame.camera.znear <= 0.0
            || frame.camera.zfar <= frame.camera.znear
            || !(0.0..std::f32::consts::PI).contains(&parameters[5])
        {
            return Err("invalid FSR camera or jitter".into());
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.transition_resources(
            std::iter::empty(),
            inputs
                .into_iter()
                .map(|texture| wgpu::TextureTransition {
                    texture,
                    selector: None,
                    state: wgpu::TextureUses::RESOURCE,
                })
                .chain([wgpu::TextureTransition {
                    texture: &self.output,
                    selector: None,
                    state: wgpu::TextureUses::STORAGE_READ_WRITE,
                }]),
        );
        self.queue.submit([encoder.finish()]);

        let [color, depth, motion, output] =
            [frame.color, frame.depth, frame.motion_vectors, &self.output]
                .map(|texture| unsafe { texture.as_hal::<Dx12>() });
        let raw = |texture: &wgpu::hal::dx12::Texture| unsafe { texture.raw_resource().as_raw() };
        let status = unsafe {
            aether_fsr_dispatch(
                self.context.as_ptr(),
                raw(color.as_deref().ok_or("DX12 color")?),
                raw(depth.as_deref().ok_or("DX12 depth")?),
                raw(motion.as_deref().ok_or("DX12 motion")?),
                raw(output.as_deref().ok_or("DX12 output")?),
                self.input_size[0],
                self.input_size[1],
                self.output.width(),
                self.output.height(),
                parameters.as_ptr(),
                u32::from(frame.reset),
            )
        };
        check("dispatch", status)?;
        self.in_flight[self.submitted % self.in_flight.len()] = Some(inputs.map(Clone::clone));
        self.submitted = self.submitted.wrapping_add(1);
        Ok(())
    }
}

impl Drop for AmdFsr {
    fn drop(&mut self) {
        unsafe { aether_fsr_destroy(self.context.as_ptr()) };
    }
}

fn check(operation: &str, status: u32) -> Result<(), Box<dyn Error>> {
    if status == 0 {
        return Ok(());
    }
    Err(format!("AMD FSR {operation} failed (0x{status:08x})").into())
}
