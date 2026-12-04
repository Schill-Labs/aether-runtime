//! Pure-Rust AMD FidelityFX FSR 2.4+ DX12 upscaler loader (`amd_fidelityfx_loader_dx12.dll`).
//!
//! Loads the signed AMD FidelityFX loader DLL at runtime via Win32 `LoadLibraryExW` and
//! invokes the C-ABI `ffxCreateContext` / `ffxQuery` / `ffxDispatch` / `ffxDestroyContext`
//! directly on Aether's `wgpu` DX12 queue with zero C++ build-time SDK dependency.

use crate::dx12_com::{
    self, ComPtr, EventHandle, Library, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE,
    INFINITE, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use crate::{dx12_upscale, TemporalFrame};
use std::ffi::{c_char, c_void, CStr, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use wgpu::hal::api::Dx12;
use windows_core::Interface;

const FFX_API_RETURN_OK: u32 = 0;
const FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION: u64 = 6;
const FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12: u64 = 0x0000_0002;
const FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE: u64 = 0x0001_0000;
const FFX_API_DISPATCH_DESC_TYPE_UPSCALE: u64 = 0x0001_0001;
const FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTERPHASECOUNT: u64 = 0x0001_0004;
const FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE_VERSION: u64 = 0x0001_000b;

const FFX_UPSCALER_VERSION: u32 = (4 << 22) | (1 << 12) | 2;
const FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE: u32 = 1 << 0;
const FFX_UPSCALE_ENABLE_AUTO_EXPOSURE: u32 = 1 << 5;

const FFX_API_RESOURCE_TYPE_TEXTURE2D: u32 = 2;
const FFX_API_SURFACE_FORMAT_R16G16B16A16_FLOAT: u32 = 4;
const FFX_API_SURFACE_FORMAT_R16G16_FLOAT: u32 = 18;
const FFX_API_SURFACE_FORMAT_R32_FLOAT: u32 = 28;

const FFX_API_RESOURCE_USAGE_READ_ONLY: u32 = 0;
const FFX_API_RESOURCE_USAGE_UAV: u32 = 1 << 1;
const FFX_API_RESOURCE_USAGE_DEPTHTARGET: u32 = 1 << 2;

const FFX_API_RESOURCE_STATE_UNORDERED_ACCESS: u32 = 1 << 1;
const FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ: u32 = (1 << 2) | (1 << 3);

#[repr(C)]
#[derive(Clone, Copy)]
struct FfxApiHeader {
    ty: u64,
    p_next: *mut FfxApiHeader,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfxApiDimensions2D {
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfxApiFloatCoords2D {
    x: f32,
    y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfxApiResourceDescription {
    ty: u32,
    format: u32,
    width: u32,
    height: u32,
    depth: u32,
    mip_count: u32,
    flags: u32,
    usage: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FfxApiResource {
    resource: *mut c_void,
    description: FfxApiResourceDescription,
    state: u32,
}

impl Default for FfxApiResource {
    fn default() -> Self {
        Self {
            resource: ptr::null_mut(),
            description: FfxApiResourceDescription::default(),
            state: 0,
        }
    }
}

#[repr(C)]
struct FfxCreateContextDescUpscaleVersion {
    header: FfxApiHeader,
    version: u32,
}

#[repr(C)]
struct FfxCreateBackendDx12Desc {
    header: FfxApiHeader,
    device: *mut c_void,
}

#[repr(C)]
struct FfxCreateContextDescUpscale {
    header: FfxApiHeader,
    flags: u32,
    max_render_size: FfxApiDimensions2D,
    max_upscale_size: FfxApiDimensions2D,
    fp_message: *const c_void,
}

#[repr(C)]
struct FfxQueryGetProviderVersion {
    header: FfxApiHeader,
    version_id: u64,
    version_name: *const c_char,
}

#[repr(C)]
struct FfxQueryDescUpscaleGetJitterPhaseCount {
    header: FfxApiHeader,
    render_width: u32,
    display_width: u32,
    p_out_phase_count: *mut i32,
}

#[repr(C)]
struct FfxDispatchDescUpscale {
    header: FfxApiHeader,
    command_list: *mut c_void,
    color: FfxApiResource,
    depth: FfxApiResource,
    motion_vectors: FfxApiResource,
    exposure: FfxApiResource,
    reactive: FfxApiResource,
    transparency_and_composition: FfxApiResource,
    output: FfxApiResource,
    jitter_offset: FfxApiFloatCoords2D,
    motion_vector_scale: FfxApiFloatCoords2D,
    render_size: FfxApiDimensions2D,
    upscale_size: FfxApiDimensions2D,
    enable_sharpening: bool,
    sharpness: f32,
    frame_time_delta: f32,
    pre_exposure: f32,
    reset: bool,
    camera_near: f32,
    camera_far: f32,
    camera_fov_angle_vertical: f32,
    view_space_to_meters_factor: f32,
    flags: u32,
}

type FnFfxCreateContext =
    unsafe extern "C" fn(*mut *mut c_void, *mut FfxApiHeader, *const c_void) -> u32;
type FnFfxDestroyContext = unsafe extern "C" fn(*mut *mut c_void, *const c_void) -> u32;
type FnFfxQuery = unsafe extern "C" fn(*mut *mut c_void, *mut FfxApiHeader) -> u32;
type FnFfxDispatch = unsafe extern "C" fn(*mut *mut c_void, *const FfxApiHeader) -> u32;

struct NativeFsrState {
    context: *mut c_void,
    destroy: FnFfxDestroyContext,
    dispatch_fn: FnFfxDispatch,
    device: ComPtr,
    queue: ComPtr,
    allocator: ComPtr,
    list: ComPtr,
    fence: ComPtr,
    event: EventHandle,
    submitted: u64,
    _library: Library,
}

unsafe impl Send for NativeFsrState {}

impl Drop for NativeFsrState {
    fn drop(&mut self) {
        unsafe {
            if self.submitted > 0 {
                let _ = dx12_com::wait_for_fence(
                    self.device.as_raw(),
                    self.fence.as_raw(),
                    self.event.as_raw(),
                    self.submitted,
                    INFINITE,
                );
            }
            if !self.context.is_null() {
                let _ = (self.destroy)(&mut self.context, ptr::null());
                self.context = ptr::null_mut();
            }
        }
    }
}

pub struct NativeFsrDx12 {
    native: NativeFsrState,
    device: wgpu::Device,
    queue: wgpu::Queue,
    provider: String,
    input_size: [u32; 2],
    output_size: [u32; 2],
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
}

impl NativeFsrDx12 {
    pub fn open(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        loader_dll: &Path,
        input_size: [u32; 2],
        output_size: [u32; 2],
    ) -> Result<Self, String> {
        if device.adapter_info().backend != wgpu::Backend::Dx12 {
            return Err("AMD FSR requires a DX12 device".to_string());
        }
        let max = device.limits().max_texture_dimension_2d;
        if input_size
            .into_iter()
            .zip(output_size)
            .any(|(i, o)| i == 0 || i > o || o > max)
        {
            return Err("invalid FSR image dimensions".to_string());
        }
        let loader = loader_dll
            .canonicalize()
            .map_err(|e| format!("FSR loader path error: {e}"))?;
        if loader.file_name() != Some(OsStr::new("amd_fidelityfx_loader_dx12.dll")) {
            return Err("expected amd_fidelityfx_loader_dx12.dll".to_string());
        }
        let wide_path: Vec<u16> = loader.as_os_str().encode_wide().chain([0]).collect();
        let library = unsafe {
            Library::load(
                &wide_path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|hr| format!("LoadLibraryExW(amd_fidelityfx_loader_dx12.dll) failed (0x{hr:08x})"))?;

        let (create_fn, destroy_fn, query_fn, dispatch_fn) = unsafe {
            (
                library
                    .symbol::<FnFfxCreateContext>(c"ffxCreateContext")
                    .map_err(|hr| format!("missing ffxCreateContext (0x{hr:08x})"))?,
                library
                    .symbol::<FnFfxDestroyContext>(c"ffxDestroyContext")
                    .map_err(|hr| format!("missing ffxDestroyContext (0x{hr:08x})"))?,
                library
                    .symbol::<FnFfxQuery>(c"ffxQuery")
                    .map_err(|hr| format!("missing ffxQuery (0x{hr:08x})"))?,
                library
                    .symbol::<FnFfxDispatch>(c"ffxDispatch")
                    .map_err(|hr| format!("missing ffxDispatch (0x{hr:08x})"))?,
            )
        };

        let (d3d_device, d3d_queue) = {
            let hal = unsafe { device.as_hal::<Dx12>() }.ok_or("missing DX12 HAL device")?;
            let dev = unsafe { ComPtr::from_raw_borrowed(hal.raw_device().as_raw()) }
                .ok_or("null DX12 device")?;
            let q = unsafe { ComPtr::from_raw_borrowed(hal.raw_queue().as_raw()) }
                .ok_or("null DX12 queue")?;
            (dev, q)
        };

        let mut version_desc = FfxCreateContextDescUpscaleVersion {
            header: FfxApiHeader {
                ty: FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE_VERSION,
                p_next: ptr::null_mut(),
            },
            version: FFX_UPSCALER_VERSION,
        };
        let mut backend_desc = FfxCreateBackendDx12Desc {
            header: FfxApiHeader {
                ty: FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12,
                p_next: &mut version_desc.header,
            },
            device: d3d_device.as_raw(),
        };
        let mut upscale_desc = FfxCreateContextDescUpscale {
            header: FfxApiHeader {
                ty: FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE,
                p_next: &mut backend_desc.header,
            },
            flags: FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE | FFX_UPSCALE_ENABLE_AUTO_EXPOSURE,
            max_render_size: FfxApiDimensions2D {
                width: input_size[0],
                height: input_size[1],
            },
            max_upscale_size: FfxApiDimensions2D {
                width: output_size[0],
                height: output_size[1],
            },
            fp_message: ptr::null(),
        };

        let mut context = ptr::null_mut();
        let rc = unsafe { create_fn(&mut context, &mut upscale_desc.header, ptr::null()) };
        if rc != FFX_API_RETURN_OK || context.is_null() {
            return Err(format!("ffxCreateContext(FSR) failed (code={rc})"));
        }

        let mut provider_query = FfxQueryGetProviderVersion {
            header: FfxApiHeader {
                ty: FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION,
                p_next: ptr::null_mut(),
            },
            version_id: 0,
            version_name: ptr::null(),
        };
        let qrc = unsafe { query_fn(&mut context, &mut provider_query.header) };
        let provider = if qrc == FFX_API_RETURN_OK && !provider_query.version_name.is_null() {
            unsafe { CStr::from_ptr(provider_query.version_name) }
                .to_string_lossy()
                .into_owned()
        } else {
            "AMD FidelityFX FSR 2.4".to_string()
        };

        let mut phases = 0i32;
        let mut phase_query = FfxQueryDescUpscaleGetJitterPhaseCount {
            header: FfxApiHeader {
                ty: FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTERPHASECOUNT,
                p_next: ptr::null_mut(),
            },
            render_width: input_size[0],
            display_width: output_size[0],
            p_out_phase_count: &mut phases,
        };
        let _ = unsafe { query_fn(&mut context, &mut phase_query.header) };

        let allocator = unsafe {
            dx12_com::device_create_command_allocator(
                d3d_device.as_raw(),
                D3D12_COMMAND_LIST_TYPE_DIRECT,
            )
        }
        .map_err(|hr| format!("FSR CreateCommandAllocator failed (0x{hr:08x})"))?;
        let list = unsafe {
            dx12_com::device_create_command_list(
                d3d_device.as_raw(),
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                allocator.as_raw(),
            )
        }
        .map_err(|hr| format!("FSR CreateCommandList failed (0x{hr:08x})"))?;
        let close_hr = unsafe { dx12_com::cmdlist_close(list.as_raw()) };
        if close_hr < 0 {
            return Err(format!("FSR initial Close failed (0x{close_hr:08x})"));
        }
        let fence = unsafe {
            dx12_com::device_create_fence(d3d_device.as_raw(), 0, D3D12_FENCE_FLAG_NONE)
        }
        .map_err(|hr| format!("FSR CreateFence failed (0x{hr:08x})"))?;
        let event = EventHandle::create_auto_reset()
            .map_err(|hr| format!("FSR CreateEventW failed (0x{hr:08x})"))?;

        let output = dx12_upscale::create_output(device, queue, output_size);
        let output_view = output.create_view(&Default::default());

        Ok(Self {
            native: NativeFsrState {
                context,
                destroy: destroy_fn,
                dispatch_fn,
                device: d3d_device,
                queue: d3d_queue,
                allocator,
                list,
                fence,
                event,
                submitted: 0,
                _library: library,
            },
            device: device.clone(),
            queue: queue.clone(),
            provider,
            input_size,
            output_size,
            output,
            output_view,
        })
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.output_view
    }

    pub fn dispatch(
        &mut self,
        frame: TemporalFrame<'_>,
        elapsed_ms: f32,
        sharpness: f32,
    ) -> Result<(), String> {
        let inputs = [frame.color, frame.depth, frame.motion_vectors];
        dx12_upscale::prepare_dispatch(&self.device, &self.queue, inputs, &self.output);

        let [color, depth, motion, output] =
            [frame.color, frame.depth, frame.motion_vectors, &self.output]
                .map(|t| unsafe { t.as_hal::<Dx12>() });
        let raw = |t: &wgpu::hal::dx12::Texture| unsafe { t.raw_resource().as_raw() };
        let (Some(color), Some(depth), Some(motion), Some(output)) = (color, depth, motion, output)
        else {
            return Err("FSR requires native DX12 textures".to_string());
        };

        unsafe {
            let hr = dx12_com::allocator_reset(self.native.allocator.as_raw());
            if hr < 0 {
                return Err(format!("FSR allocator Reset failed (0x{hr:08x})"));
            }
            let hr =
                dx12_com::cmdlist_reset(self.native.list.as_raw(), self.native.allocator.as_raw());
            if hr < 0 {
                return Err(format!("FSR cmdlist Reset failed (0x{hr:08x})"));
            }

            let make_res = |ptr: *mut c_void, fmt: u32, dims: [u32; 2], usage: u32, state: u32| {
                FfxApiResource {
                    resource: ptr,
                    description: FfxApiResourceDescription {
                        ty: FFX_API_RESOURCE_TYPE_TEXTURE2D,
                        format: fmt,
                        width: dims[0],
                        height: dims[1],
                        depth: 1,
                        mip_count: 1,
                        flags: 0,
                        usage,
                    },
                    state,
                }
            };

            let desc = FfxDispatchDescUpscale {
                header: FfxApiHeader {
                    ty: FFX_API_DISPATCH_DESC_TYPE_UPSCALE,
                    p_next: ptr::null_mut(),
                },
                command_list: self.native.list.as_raw(),
                color: make_res(
                    raw(&color),
                    FFX_API_SURFACE_FORMAT_R16G16B16A16_FLOAT,
                    self.input_size,
                    FFX_API_RESOURCE_USAGE_READ_ONLY,
                    FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ,
                ),
                depth: make_res(
                    raw(&depth),
                    FFX_API_SURFACE_FORMAT_R32_FLOAT,
                    self.input_size,
                    FFX_API_RESOURCE_USAGE_DEPTHTARGET,
                    FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ,
                ),
                motion_vectors: make_res(
                    raw(&motion),
                    FFX_API_SURFACE_FORMAT_R16G16_FLOAT,
                    self.input_size,
                    FFX_API_RESOURCE_USAGE_READ_ONLY,
                    FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ,
                ),
                exposure: FfxApiResource::default(),
                reactive: FfxApiResource::default(),
                transparency_and_composition: FfxApiResource::default(),
                output: make_res(
                    raw(&output),
                    FFX_API_SURFACE_FORMAT_R16G16B16A16_FLOAT,
                    self.output_size,
                    FFX_API_RESOURCE_USAGE_UAV,
                    FFX_API_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                jitter_offset: FfxApiFloatCoords2D {
                    x: frame.jitter[0],
                    y: frame.jitter[1],
                },
                motion_vector_scale: FfxApiFloatCoords2D { x: 1.0, y: 1.0 },
                render_size: FfxApiDimensions2D {
                    width: self.input_size[0],
                    height: self.input_size[1],
                },
                upscale_size: FfxApiDimensions2D {
                    width: self.output_size[0],
                    height: self.output_size[1],
                },
                enable_sharpening: sharpness > 0.01,
                sharpness: sharpness.clamp(0.0, 1.0),
                frame_time_delta: elapsed_ms.max(0.5),
                pre_exposure: 1.0,
                reset: frame.reset,
                camera_near: frame.camera.znear.max(0.001),
                camera_far: frame.camera.zfar.max(frame.camera.znear + 1.0),
                camera_fov_angle_vertical: frame.camera.fovy_deg.to_radians().clamp(0.05, 3.0),
                view_space_to_meters_factor: 1.0,
                flags: 0,
            };

            let rc = (self.native.dispatch_fn)(&mut self.native.context, &desc.header);
            let close_hr = dx12_com::cmdlist_close(self.native.list.as_raw());
            if rc != FFX_API_RETURN_OK {
                return Err(format!("ffxDispatch(FSR) failed (code={rc})"));
            }
            if close_hr < 0 {
                return Err(format!("FSR cmdlist Close failed (0x{close_hr:08x})"));
            }

            dx12_com::queue_execute_command_lists(
                self.native.queue.as_raw(),
                self.native.list.as_raw(),
            );
            let next_val = self.native.submitted + 1;
            let sig_hr = dx12_com::queue_signal(
                self.native.queue.as_raw(),
                self.native.fence.as_raw(),
                next_val,
            );
            if sig_hr < 0 {
                return Err(format!("FSR queue Signal failed (0x{sig_hr:08x})"));
            }
            self.native.submitted = next_val;
            let wait_hr = dx12_com::wait_for_fence(
                self.native.device.as_raw(),
                self.native.fence.as_raw(),
                self.native.event.as_raw(),
                next_val,
                5000,
            );
            if wait_hr < 0 {
                return Err(format!("FSR fence wait failed (0x{wait_hr:08x})"));
            }
        }
        Ok(())
    }

    pub fn capture_rgba16(&self) -> Result<Vec<u8>, String> {
        dx12_upscale::capture_rgba16(&self.device, &self.queue, &self.output)
            .map_err(|e| e.to_string())
    }
}
