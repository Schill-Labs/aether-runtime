//! Direct NGX Super Resolution on Aether's DX12 queue.
use crate::{dx12_upscale, TemporalFrame};
use std::error::Error;
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use wgpu::hal::api::Dx12;
use windows_core::Interface;

unsafe extern "C" {
    fn aether_dlss_create(
        dll_dir: *const u16,
        app_data: *const u16,
        device: *mut c_void,
        queue: *mut c_void,
        rw: u32,
        rh: u32,
        ow: u32,
        oh: u32,
        context: *mut *mut c_void,
    ) -> u32;
    fn aether_dlss_dispatch(
        context: *mut c_void,
        color: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
        output: *mut c_void,
        jitter_x: f32,
        jitter_y: f32,
        reset: u32,
    ) -> u32;
    fn aether_dlss_destroy(context: *mut c_void);
    fn aether_dlss_module_path(path: *mut u16, capacity: u32) -> u32;
}

pub struct NvidiaDlss {
    context: NonNull<c_void>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    input: [u32; 2],
    output: wgpu::Texture,
    // Preserve wgpu allocations if a failed native submission is still in flight.
    pending: Option<[wgpu::Texture; 3]>,
}

impl NvidiaDlss {
    pub fn open(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dll: &Path,
        app_data: &Path,
        input: [u32; 2],
        output: [u32; 2],
    ) -> Result<Self, Box<dyn Error>> {
        let info = device.adapter_info();
        if info.backend != wgpu::Backend::Dx12 || info.vendor != 0x10de {
            return Err("DLSS requires a supported NVIDIA DX12 GPU".into());
        }
        let max = device.limits().max_texture_dimension_2d;
        if input
            .into_iter()
            .zip(output)
            .any(|(i, o)| i == 0 || i > o || !(32..=max).contains(&o))
        {
            return Err("invalid DLSS image dimensions".into());
        }
        let dll = dll.canonicalize()?;
        if dll.file_name() != Some(OsStr::new("nvngx_dlss.dll")) || !dll.is_file() {
            return Err("expected the NVIDIA production nvngx_dlss.dll".into());
        }
        std::fs::create_dir_all(app_data)?;
        let dll_dir = wide(dll.parent().ok_or("missing DLSS library directory")?);
        let data_dir = wide(&app_data.canonicalize()?);
        let mut context = ptr::null_mut();
        {
            let native = unsafe { device.as_hal::<Dx12>() }.ok_or("missing DX12 device")?;
            check("initialize/create", unsafe {
                aether_dlss_create(
                    dll_dir.as_ptr(),
                    data_dir.as_ptr(),
                    native.raw_device().as_raw(),
                    native.raw_queue().as_raw(),
                    input[0],
                    input[1],
                    output[0],
                    output[1],
                    &mut context,
                )
            })?;
        }
        let context = NonNull::new(context).ok_or("NGX returned no context")?;
        Ok(Self {
            context,
            device: device.clone(),
            queue: queue.clone(),
            input,
            output: dx12_upscale::create_output(device, queue, output),
            pending: None,
        })
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    pub fn loaded_module(&self) -> Option<PathBuf> {
        let mut path = vec![0; 32_768];
        let len = unsafe { aether_dlss_module_path(path.as_mut_ptr(), path.len() as u32) } as usize;
        (0 < len && len < path.len()).then(|| PathBuf::from(OsString::from_wide(&path[..len])))
    }

    /// Run NGX on the renderer's direct queue and wait for completion.
    ///
    /// # Safety
    /// The frame's textures must be initialized by this device and queue. No other thread
    /// may submit work touching these textures or the output during dispatch.
    pub unsafe fn dispatch(&mut self, frame: TemporalFrame<'_>) -> Result<(), Box<dyn Error>> {
        if self.pending.is_some() {
            return Err("a prior DLSS submission failed".into());
        }
        if frame.device != &self.device || frame.queue != &self.queue {
            return Err("DLSS frame must use its initialization device and queue".into());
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
            return Err("invalid DLSS frame textures or jitter".into());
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
        check("evaluate/submit", unsafe {
            aether_dlss_dispatch(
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
            return Err("a prior DLSS submission failed".into());
        }
        dx12_upscale::capture_rgba16(&self.device, &self.queue, &self.output)
    }
}

impl Drop for NvidiaDlss {
    fn drop(&mut self) {
        unsafe { aether_dlss_destroy(self.context.as_ptr()) }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::path::{Component, Prefix};
    // NGX searches ordinary absolute Windows paths. Preserve other path kinds unchanged.
    let skip = match path.components().next() {
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)) => 4,
        _ => 0,
    };
    path.as_os_str()
        .encode_wide()
        .skip(skip)
        .chain([0])
        .collect()
}

#[cfg(test)]
#[test]
fn ngx_search_paths_normalize_verbatim_drive_prefixes() {
    let path = wide(Path::new(r"\\?\C:\Aether\SDK"));
    assert_eq!(path, wide(Path::new(r"C:\Aether\SDK")));
}

fn check(step: &str, status: u32) -> Result<(), Box<dyn Error>> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("NGX {step} failed (0x{status:08x})").into())
    }
}
