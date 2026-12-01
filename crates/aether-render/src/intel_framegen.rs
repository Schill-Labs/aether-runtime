//! Query Intel XeSS-FG (XeFG) support and present temporal frames through the XeFG DXGI proxy swap chain.

use crate::TemporalFrame;
use glam::{Mat4, Vec3};
use std::ffi::{c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;
use windows_core::Interface;

#[repr(C)]
struct FrameConstants {
    view: [f32; 16],
    projection: [f32; 16],
    jitter: [f32; 2],
    mv_scale: [f32; 2],
    reset: u32,
    frame_time_ms: f32,
}

unsafe extern "C" {
    fn aether_xefg_probe(
        bin_dir: *const u16,
        device: *mut c_void,
        counters: *mut u32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn aether_xefg_open(
        bin_dir: *const u16,
        device: *mut c_void,
        window: *mut c_void,
        width: u32,
        height: u32,
        error: *mut c_char,
        error_size: usize,
    ) -> *mut c_void;
    fn aether_xefg_mark(
        state: *mut c_void,
        start: u32,
        index: u32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn aether_xefg_present(
        state: *mut c_void,
        color: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
        frame: &FrameConstants,
        receipt: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn aether_xefg_close(state: *mut c_void);
}

type NativeError = Box<dyn std::error::Error>;
type NativeResult<T> = Result<T, NativeError>;

#[derive(Debug)]
pub struct Capabilities {
    pub version: [u32; 3],
    pub max_interpolations: u32,
    pub xell_loaded: bool,
}

#[derive(Debug)]
pub struct Presentation {
    pub result_code: i32,
    pub frames_presented: u32,
    pub frame_gen_enabled: bool,
    pub dxgi_status: u32,
}

pub fn probe(device: &wgpu::Device, bin_dir: &Path) -> NativeResult<Capabilities> {
    let wide = abs_wide_path(bin_dir)?;
    let native =
        unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("requires a DX12 device")?;
    let mut counters = [0u32; 5];
    call(|error, len| {
        (unsafe {
            aether_xefg_probe(
                wide.as_ptr(),
                native.raw_device().as_raw(),
                counters.as_mut_ptr(),
                error,
                len,
            )
        } == 0)
            .then_some(())
    })?;
    Ok(Capabilities {
        version: [counters[0], counters[1], counters[2]],
        max_interpolations: counters[3],
        xell_loaded: counters[4] != 0,
    })
}

/// Intel XeFG owns presentation on this window's DXGI proxy swap chain.
pub struct Presenter {
    native: NonNull<c_void>,
}

impl Presenter {
    /// # Safety
    /// The window must be a valid HWND on this thread and outlive the presenter.
    /// The device must also outlive this presenter.
    pub unsafe fn open(
        device: &wgpu::Device,
        bin_dir: &Path,
        window: *mut c_void,
        extent: [u32; 2],
    ) -> NativeResult<Self> {
        let wide = abs_wide_path(bin_dir)?;
        let device =
            unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("requires a DX12 device")?;
        let native = call(|error, len| {
            let ptr = unsafe {
                aether_xefg_open(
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
        Ok(Self { native })
    }

    pub fn begin_frame(&mut self, index: u32) -> NativeResult<()> {
        call(|error, len| {
            (unsafe { aether_xefg_mark(self.native.as_ptr(), 1, index, error, len) } == 0)
                .then_some(())
        })
    }

    pub fn begin_render(&mut self) -> NativeResult<()> {
        call(|error, len| {
            (unsafe { aether_xefg_mark(self.native.as_ptr(), 0, 0, error, len) } == 0)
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
        frame_time_ms: f32,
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

        #[allow(deprecated)]
        let (view, projection) = {
            let camera = frame.camera;
            let aspect = frame.width as f32 / frame.height as f32;
            let view = Mat4::look_at_rh(
                Vec3::from_array(camera.eye),
                Vec3::from_array(camera.target),
                Vec3::from_array(camera.up),
            );
            let proj = Mat4::perspective_rh(
                camera.fovy_deg.to_radians(),
                aspect,
                camera.znear,
                camera.zfar,
            );
            (view.transpose().to_cols_array(), proj.transpose().to_cols_array())
        };

        let constants = FrameConstants {
            view,
            projection,
            jitter: frame.jitter,
            mv_scale: [1.0, 1.0],
            reset: u32::from(frame.reset),
            frame_time_ms: frame_time_ms.max(0.1),
        };
        let mut receipt = [0i32; 4];
        call(|error, len| {
            (unsafe {
                aether_xefg_present(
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
        Ok(Presentation {
            result_code: receipt[0],
            frames_presented: receipt[1].max(0) as u32,
            frame_gen_enabled: receipt[2] != 0,
            dxgi_status: receipt[3] as u32,
        })
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        unsafe { aether_xefg_close(self.native.as_ptr()) };
    }
}

fn abs_wide_path(path: &Path) -> std::io::Result<Vec<u16>> {
    let abs = std::path::absolute(path)?;
    Ok(abs.as_os_str().encode_wide().chain([0]).collect())
}

fn call<T>(action: impl FnOnce(*mut c_char, usize) -> Option<T>) -> NativeResult<T> {
    let mut error = [0u8; 256];
    action(error.as_mut_ptr().cast(), error.len()).ok_or_else(|| {
        let end = error.iter().position(|&b| b == 0).unwrap_or(error.len());
        String::from_utf8_lossy(&error[..end]).into_owned().into()
    })
}
