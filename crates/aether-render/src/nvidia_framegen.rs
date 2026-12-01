//! Query NVIDIA DLSS-G support and present temporal frames through Streamline on DX12.

use crate::TemporalFrame;
use glam::{Mat4, Vec3};
use std::ffi::{c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;
use windows_core::Interface;

unsafe extern "C" {
    fn aether_streamline_fg_probe(
        plugins: *const u16,
        device: *mut c_void,
        counters: *mut u32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
}

pub struct Capabilities {
    pub requirements: u32,
    pub streamline_version: [u32; 3],
    pub support_code: u32,
    pub support: String,
}

pub fn probe(
    device: &wgpu::Device,
    plugins: &Path,
) -> Result<Capabilities, Box<dyn std::error::Error>> {
    let wide = plugin_path(plugins)?;
    let native =
        unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("requires a DX12 device")?;
    let mut values = [0; 5];
    let mut message = [0u8; 256];
    let status = unsafe {
        aether_streamline_fg_probe(
            wide.as_ptr(),
            native.raw_device().as_raw(),
            values.as_mut_ptr(),
            message.as_mut_ptr().cast(),
            message.len(),
        )
    };
    let end = message
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(message.len());
    let support = String::from_utf8_lossy(&message[..end]).into_owned();
    if status != 0 {
        return Err(support.into());
    }
    Ok(Capabilities {
        requirements: values[0],
        streamline_version: values[1..4].try_into().unwrap(),
        support_code: values[4],
        support,
    })
}

fn plugin_path(plugins: &Path) -> std::io::Result<Vec<u16>> {
    // Streamline appends a forward slash to this path. Win32 extended paths
    // (returned by canonicalize) disable normal forward slash translation.
    let plugins = std::path::absolute(plugins)?;
    Ok(plugins.as_os_str().encode_wide().chain([0]).collect())
}

type NativeError = Box<dyn std::error::Error>;
type NativeResult<T> = Result<T, NativeError>;

#[repr(C)]
struct FrameConstants {
    projection: [f32; 16],
    inverse_projection: [f32; 16],
    clip_to_previous: [f32; 16],
    previous_to_clip: [f32; 16],
    camera: [f32; 3],
    up: [f32; 3],
    right: [f32; 3],
    forward: [f32; 3],
    near_plane: f32,
    far_plane: f32,
    fov: f32,
    aspect: f32,
    jitter: [f32; 2],
    reset: u32,
}

unsafe extern "C" {
    fn aether_streamline_fg_open(
        plugins: *const u16,
        device: *mut c_void,
        window: *mut c_void,
        width: u32,
        height: u32,
        error: *mut c_char,
        error_size: usize,
    ) -> *mut c_void;
    fn aether_streamline_fg_mark(
        state: *mut c_void,
        start: u32,
        index: u32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn aether_streamline_fg_present(
        state: *mut c_void,
        color: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
        frame: &FrameConstants,
        receipt: *mut u32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn aether_streamline_fg_close(state: *mut c_void);
}

#[derive(Debug)]
pub struct Presentation {
    pub status: u32,
    pub frames_presented: u32,
    pub dxgi_status: u32,
}

/// NVIDIA Streamline owns presentation on this window's DXGI swap chain.
pub struct Presenter {
    native: NonNull<c_void>,
    previous_view_projection: Option<Mat4>,
}

impl Presenter {
    /// # Safety
    /// The window must be a valid HWND on this thread and outlive the presenter.
    /// The device must also outlive this presenter.
    pub unsafe fn open(
        device: &wgpu::Device,
        plugins: &Path,
        window: *mut c_void,
        extent: [u32; 2],
    ) -> NativeResult<Self> {
        let wide = plugin_path(plugins)?;
        let device =
            unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("requires a DX12 device")?;
        let native = call(|error, len| {
            let ptr = unsafe {
                aether_streamline_fg_open(
                    wide.as_ptr(),
                    device.raw_device().as_raw(),
                    window,
                    extent[0],
                    extent[1],
                    error,
                    len,
                )
            };
            NonNull::new(ptr)
        })?;
        Ok(Self {
            native,
            previous_view_projection: None,
        })
    }

    pub fn begin_frame(&mut self, index: u32) -> NativeResult<()> {
        self.mark(1, index)
    }

    pub fn begin_render(&mut self) -> NativeResult<()> {
        self.mark(0, 0)
    }

    fn mark(&mut self, start: u32, index: u32) -> NativeResult<()> {
        call(|error, len| {
            (unsafe { aether_streamline_fg_mark(self.native.as_ptr(), start, index, error, len) }
                == 0)
                .then_some(())
        })
    }

    /// # Safety
    /// The inputs must come from this presenter's device on the render thread.
    /// The SDR color texture must match the swap chain's extent and RGBA8 layout.
    pub unsafe fn present(
        &mut self,
        frame: &TemporalFrame<'_>,
        sdr_color: &wgpu::Texture,
    ) -> NativeResult<Presentation> {
        let mut encoder = frame.device.create_command_encoder(&Default::default());
        encoder.transition_resources(
            std::iter::empty(),
            [
                (sdr_color, wgpu::TextureUses::COPY_SRC),
                (frame.depth, wgpu::TextureUses::RESOURCE),
                (frame.motion_vectors, wgpu::TextureUses::RESOURCE),
            ]
            .into_iter()
            .map(|(texture, state)| wgpu::TextureTransition {
                texture,
                selector: None,
                state,
            }),
        );
        let submission = frame.queue.submit([encoder.finish()]);
        frame.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(std::time::Duration::from_secs(5)),
        })?;
        let texture = |texture: &wgpu::Texture| {
            unsafe { texture.as_hal::<wgpu::hal::api::Dx12>() }
                .ok_or("requires DX12 frame textures")
        };
        let color = texture(sdr_color)?;
        let depth = texture(frame.depth)?;
        let motion = texture(frame.motion_vectors)?;
        let raw = |texture: &wgpu::hal::dx12::Texture| unsafe { texture.raw_resource().as_raw() };
        let (constants, projection) = self.constants(frame);
        let mut receipt = [0; 3];
        call(|error, len| {
            (unsafe {
                aether_streamline_fg_present(
                    self.native.as_ptr(),
                    raw(&color),
                    raw(&depth),
                    raw(&motion),
                    &constants,
                    receipt.as_mut_ptr(),
                    error,
                    len,
                )
            } == 0)
                .then_some(())
        })?;
        self.previous_view_projection = Some(projection);
        Ok(Presentation {
            status: receipt[0],
            frames_presented: receipt[1],
            dxgi_status: receipt[2],
        })
    }

    #[allow(deprecated)]
    fn constants(&self, frame: &TemporalFrame<'_>) -> (FrameConstants, Mat4) {
        let camera = frame.camera;
        let aspect = frame.width as f32 / frame.height as f32;
        let (view_projection, eye) = camera.view_proj(aspect);
        let fov = camera.fovy_deg.to_radians();
        let projection = Mat4::perspective_rh(fov, aspect, camera.znear, camera.zfar);
        let forward = (Vec3::from_array(camera.target) - eye).normalize();
        let right = forward.cross(Vec3::from_array(camera.up)).normalize();
        let reset = frame.reset || self.previous_view_projection.is_none();
        let previous = self
            .previous_view_projection
            .filter(|_| !reset)
            .unwrap_or(view_projection);
        let clip_to_previous = previous * view_projection.inverse();
        (
            FrameConstants {
                // Glam columns encode the transpose needed for Streamline's row vectors.
                projection: projection.to_cols_array(),
                inverse_projection: projection.inverse().to_cols_array(),
                clip_to_previous: clip_to_previous.to_cols_array(),
                previous_to_clip: clip_to_previous.inverse().to_cols_array(),
                camera: camera.eye,
                up: right.cross(forward).to_array(),
                right: right.to_array(),
                forward: forward.to_array(),
                near_plane: camera.znear,
                far_plane: camera.zfar,
                fov,
                aspect,
                jitter: frame.jitter,
                reset: u32::from(reset),
            },
            view_projection,
        )
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        unsafe { aether_streamline_fg_close(self.native.as_ptr()) };
    }
}

fn call<T>(action: impl FnOnce(*mut c_char, usize) -> Option<T>) -> NativeResult<T> {
    let mut error = [0u8; 256];
    action(error.as_mut_ptr().cast(), error.len()).ok_or_else(|| {
        let end = error.iter().position(|&b| b == 0).unwrap_or(error.len());
        String::from_utf8_lossy(&error[..end]).into_owned().into()
    })
}
