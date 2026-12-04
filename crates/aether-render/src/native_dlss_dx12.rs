//! Pure-Rust NVIDIA Streamline 2.14 / DLSS 3.10 DX12 Super Resolution loader (`sl.interposer.dll`).
//!
//! Dynamically loads `sl.interposer.dll` + `sl.dlss.dll` / `nvngx_dlss.dll` via Win32
//! `LoadLibraryExW` and invokes Streamline's C ABI directly on Aether's `wgpu` DX12 queue
//! with zero C++ compiler or static `.lib` dependency.

use crate::dx12_com::{
    self, ComPtr, EventHandle, Library, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
    INFINITE, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};
use crate::upscaler::UpscaleQuality;
use crate::{dx12_upscale, TemporalFrame};
use glam::{Mat4, Vec3};
use std::ffi::{c_char, c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::Mutex;
use wgpu::hal::api::Dx12;
use windows_core::Interface;

const SL_SDK_VERSION: u64 = (2u64 << 48) | (14u64 << 32) | (16u64 << 16) | 0xfedc;
const SL_RESULT_OK: i32 = 0;
const SL_FEATURE_DLSS: u32 = 0;
const SL_PREF_DISABLE_CL_STATE_TRACKING: u64 = 1 << 0;
const SL_PREF_DISABLE_DEBUG_TEXT: u64 = 1 << 1;
const SL_PREF_USE_MANUAL_HOOKING: u64 = 1 << 2;
const SL_PREF_USE_FRAME_BASED_TAGGING: u64 = 1 << 7;

const SL_BUFFER_DEPTH: u32 = 0;
const SL_BUFFER_MOTION_VECTORS: u32 = 1;
const SL_BUFFER_SCALING_INPUT_COLOR: u32 = 3;
const SL_BUFFER_SCALING_OUTPUT_COLOR: u32 = 4;
const SL_LIFECYCLE_VALID_UNTIL_EVALUATE: u32 = 2;

const D3D12_RESOURCE_STATE_UNORDERED_ACCESS: u32 = 0x8;
const D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE: u32 =
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

const DXGI_FORMAT_R16G16B16A16_FLOAT: u32 = 10;
const DXGI_FORMAT_R16G16_FLOAT: u32 = 34;
const DXGI_FORMAT_D32_FLOAT: u32 = 40;

const PROJECT_ID: &std::ffi::CStr = c"e0052625-be2f-50e1-bbc1-f81833c9709b";
const ENGINE_VERSION: &std::ffi::CStr = c"0.1.0";

#[repr(C)]
#[derive(Clone, Copy)]
struct SlStructType {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SlBaseStructure {
    next: *mut c_void,
    struct_type: SlStructType,
    struct_version: usize,
}

const GUID_PREFERENCES: SlStructType = SlStructType {
    data1: 0x1ca10965,
    data2: 0xbf8e,
    data3: 0x432b,
    data4: [0x8d, 0xa1, 0x67, 0x16, 0xd8, 0x79, 0xfb, 0x14],
};
const GUID_VIEWPORT: SlStructType = SlStructType {
    data1: 0x171b6435,
    data2: 0x9b3c,
    data3: 0x4fc8,
    data4: [0x99, 0x94, 0xfb, 0xe5, 0x25, 0x69, 0xaa, 0xa4],
};
const GUID_FEATURE_VERSION: SlStructType = SlStructType {
    data1: 0x6d5b51f0,
    data2: 0x076b,
    data3: 0x486d,
    data4: [0x99, 0x95, 0x5a, 0x56, 0x10, 0x43, 0xf5, 0xc1],
};
const GUID_DLSS_OPTIONS: SlStructType = SlStructType {
    data1: 0x6ac826e4,
    data2: 0x4c61,
    data3: 0x4101,
    data4: [0xa9, 0x2d, 0x63, 0x8d, 0x42, 0x10, 0x57, 0xb8],
};
const GUID_CONSTANTS: SlStructType = SlStructType {
    data1: 0xdcd35ad7,
    data2: 0x4e4a,
    data3: 0x4bad,
    data4: [0xa9, 0x0c, 0xe0, 0xc4, 0x9e, 0xb2, 0x3a, 0xfe],
};
const GUID_RESOURCE: SlStructType = SlStructType {
    data1: 0x3a9d70cf,
    data2: 0x2418,
    data3: 0x4b72,
    data4: [0x83, 0x91, 0x13, 0xf8, 0x72, 0x1c, 0x72, 0x61],
};
const GUID_RESOURCE_TAG: SlStructType = SlStructType {
    data1: 0x4c6a5aad,
    data2: 0xb445,
    data3: 0x496c,
    data4: [0x87, 0xff, 0x1a, 0xf3, 0x84, 0x5b, 0xe6, 0x53],
};

#[repr(C)]
struct SlPreferences {
    base: SlBaseStructure,
    show_console: bool,
    log_level: u32,
    paths_to_plugins: *const *const u16,
    num_paths_to_plugins: u32,
    path_to_logs_and_data: *const u16,
    allocate_callback: *const c_void,
    release_callback: *const c_void,
    log_message_callback: *const c_void,
    flags: u64,
    features_to_load: *const u32,
    num_features_to_load: u32,
    application_id: u32,
    engine: u32,
    engine_version: *const c_char,
    project_id: *const c_char,
    render_api: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SlVersion {
    major: u32,
    minor: u32,
    build: u32,
}

#[repr(C)]
struct SlFeatureVersion {
    base: SlBaseStructure,
    version_sl: SlVersion,
    version_ngx: SlVersion,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SlViewportHandle {
    base: SlBaseStructure,
    value: u32,
}

#[repr(C)]
struct SlDlssOptions {
    base: SlBaseStructure,
    mode: u32,
    output_width: u32,
    output_height: u32,
    sharpness: f32,
    pre_exposure: f32,
    exposure_scale: f32,
    color_buffers_hdr: u8,
    indicator_invert_x: u8,
    indicator_invert_y: u8,
    dlaa_preset: u32,
    quality_preset: u32,
    balanced_preset: u32,
    performance_preset: u32,
    ultra_performance_preset: u32,
    ultra_quality_preset: u32,
    use_auto_exposure: u8,
    alpha_upscaling_enabled: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SlExtent {
    top: u32,
    left: u32,
    width: u32,
    height: u32,
}

#[repr(C)]
struct SlResource {
    base: SlBaseStructure,
    ty: u8,
    native: *mut c_void,
    memory: *mut c_void,
    view: *mut c_void,
    state: u32,
    width: u32,
    height: u32,
    native_format: u32,
    mip_levels: u32,
    array_layers: u32,
    gpu_virtual_address: u64,
    flags: u32,
    usage: u32,
    internal_flags: u16,
    reserved: u16,
}

#[repr(C)]
struct SlResourceTag {
    base: SlBaseStructure,
    resource: *mut SlResource,
    buffer_type: u32,
    lifecycle: u32,
    extent: SlExtent,
}

#[repr(C)]
struct SlConstants {
    base: SlBaseStructure,
    camera_view_to_clip: [[f32; 4]; 4],
    clip_to_camera_view: [[f32; 4]; 4],
    clip_to_lens_clip: [[f32; 4]; 4],
    clip_to_prev_clip: [[f32; 4]; 4],
    prev_clip_to_clip: [[f32; 4]; 4],
    jitter_offset: [f32; 2],
    mvec_scale: [f32; 2],
    camera_pinhole_offset: [f32; 2],
    camera_pos: [f32; 3],
    camera_up: [f32; 3],
    camera_right: [f32; 3],
    camera_fwd: [f32; 3],
    camera_near: f32,
    camera_far: f32,
    camera_fov: f32,
    camera_aspect_ratio: f32,
    motion_vectors_invalid_value: f32,
    depth_inverted: u8,
    camera_motion_included: u8,
    motion_vectors_3d: u8,
    reset: u8,
    orthographic_projection: u8,
    motion_vectors_dilated: u8,
    motion_vectors_jittered: u8,
    min_relative_linear_depth_object_separation: f32,
}

type FnSlInit = unsafe extern "C" fn(*const SlPreferences, u64) -> i32;
type FnSlShutdown = unsafe extern "C" fn() -> i32;
type FnSlSetD3DDevice = unsafe extern "C" fn(*mut c_void) -> i32;
type FnSlGetFeatureVersion = unsafe extern "C" fn(u32, *mut SlFeatureVersion) -> i32;
type FnSlGetFeatureFunction = unsafe extern "C" fn(u32, *const c_char, *mut *mut c_void) -> i32;
type FnSlGetNewFrameToken = unsafe extern "C" fn(*mut *mut c_void, *const u32) -> i32;
type FnSlSetConstants =
    unsafe extern "C" fn(*const SlConstants, *const c_void, *const SlViewportHandle) -> i32;
type FnSlSetTagForFrame = unsafe extern "C" fn(
    *const c_void,
    *const SlViewportHandle,
    *const SlResourceTag,
    u32,
    *mut c_void,
) -> i32;
type FnSlEvaluateFeature = unsafe extern "C" fn(
    u32,
    *const c_void,
    *const *const SlBaseStructure,
    u32,
    *mut c_void,
) -> i32;
type FnSlFreeResources = unsafe extern "C" fn(u32, *const SlViewportHandle) -> i32;
type FnSlDlssSetOptions =
    unsafe extern "C" fn(*const SlViewportHandle, *const SlDlssOptions) -> i32;

struct StreamlineExports {
    _library: Library,
    shutdown: FnSlShutdown,
    set_d3d_device: FnSlSetD3DDevice,
    get_feature_version: FnSlGetFeatureVersion,
    get_feature_function: FnSlGetFeatureFunction,
    get_new_frame_token: FnSlGetNewFrameToken,
    set_constants: FnSlSetConstants,
    set_tag_for_frame: FnSlSetTagForFrame,
    evaluate_feature: FnSlEvaluateFeature,
    free_resources: FnSlFreeResources,
    ref_count: usize,
    bound_device: usize,
}

static STREAMLINE_GLOBAL: Mutex<Option<StreamlineExports>> = Mutex::new(None);

fn mat4_to_row_major(m: Mat4) -> [[f32; 4]; 4] {
    let t = m.transpose();
    t.to_cols_array_2d()
}

fn dlss_mode_from_quality(q: UpscaleQuality) -> u32 {
    match q {
        UpscaleQuality::Native | UpscaleQuality::Dlaa => 6, // eDLAA
        UpscaleQuality::Quality => 3,                        // eMaxQuality
        UpscaleQuality::Balanced => 2,                       // eBalanced
        UpscaleQuality::Performance => 1,                    // eMaxPerformance
        UpscaleQuality::UltraPerformance => 4,               // eUltraPerformance
    }
}

pub struct NativeDlssDx12 {
    device: wgpu::Device,
    queue: wgpu::Queue,
    d3d_device: ComPtr,
    d3d_queue: ComPtr,
    allocator: ComPtr,
    list: ComPtr,
    fence: ComPtr,
    event: EventHandle,
    submitted: u64,
    frame_index: u32,
    viewport_id: u32,
    input_size: [u32; 2],
    output_size: [u32; 2],
    version: String,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
}

unsafe impl Send for NativeDlssDx12 {}

impl NativeDlssDx12 {
    pub fn open(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        interposer_dll: &Path,
        input_size: [u32; 2],
        output_size: [u32; 2],
        quality: UpscaleQuality,
    ) -> Result<Self, String> {
        let info = device.adapter_info();
        if info.backend != wgpu::Backend::Dx12 || info.vendor != 0x10de {
            return Err("NVIDIA DLSS requires an NVIDIA DX12 GPU".to_string());
        }
        let max = device.limits().max_texture_dimension_2d;
        if input_size
            .into_iter()
            .zip(output_size)
            .any(|(i, o)| i == 0 || i > o || !(32..=max).contains(&o))
        {
            return Err("invalid DLSS image dimensions".to_string());
        }

        let dll_path = interposer_dll
            .canonicalize()
            .map_err(|e| format!("Streamline path error: {e}"))?;
        if dll_path.file_name() != Some(OsStr::new("sl.interposer.dll")) || !dll_path.is_file() {
            return Err("expected NVIDIA sl.interposer.dll".to_string());
        }
        let plugin_dir = dll_path
            .parent()
            .ok_or_else(|| "missing Streamline plugin directory".to_string())?;

        let (d3d_device, d3d_queue) = {
            let hal = unsafe { device.as_hal::<Dx12>() }.ok_or("missing DX12 HAL device")?;
            let dev = unsafe { ComPtr::from_raw_borrowed(hal.raw_device().as_raw()) }
                .ok_or("null DX12 device")?;
            let q = unsafe { ComPtr::from_raw_borrowed(hal.raw_queue().as_raw()) }
                .ok_or("null DX12 queue")?;
            (dev, q)
        };

        let mut guard = STREAMLINE_GLOBAL
            .lock()
            .map_err(|_| "Streamline mutex poisoned".to_string())?;
        if guard.is_none() {
            let wide_dll: Vec<u16> = dll_path.as_os_str().encode_wide().chain([0]).collect();
            let library = unsafe {
                Library::load(
                    &wide_dll,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                )
            }
            .map_err(|hr| format!("LoadLibraryExW(sl.interposer.dll) failed (0x{hr:08x})"))?;

            let (
                init_fn,
                shutdown,
                set_d3d_device,
                get_feature_version,
                get_feature_function,
                get_new_frame_token,
                set_constants,
                set_tag_for_frame,
                evaluate_feature,
                free_resources,
            ) = unsafe {
                (
                    library
                        .symbol::<FnSlInit>(c"slInit")
                        .map_err(|hr| format!("missing slInit (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlShutdown>(c"slShutdown")
                        .map_err(|hr| format!("missing slShutdown (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlSetD3DDevice>(c"slSetD3DDevice")
                        .map_err(|hr| format!("missing slSetD3DDevice (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlGetFeatureVersion>(c"slGetFeatureVersion")
                        .map_err(|hr| format!("missing slGetFeatureVersion (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlGetFeatureFunction>(c"slGetFeatureFunction")
                        .map_err(|hr| format!("missing slGetFeatureFunction (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlGetNewFrameToken>(c"slGetNewFrameToken")
                        .map_err(|hr| format!("missing slGetNewFrameToken (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlSetConstants>(c"slSetConstants")
                        .map_err(|hr| format!("missing slSetConstants (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlSetTagForFrame>(c"slSetTagForFrame")
                        .map_err(|hr| format!("missing slSetTagForFrame (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlEvaluateFeature>(c"slEvaluateFeature")
                        .map_err(|hr| format!("missing slEvaluateFeature (0x{hr:08x})"))?,
                    library
                        .symbol::<FnSlFreeResources>(c"slFreeResources")
                        .map_err(|hr| format!("missing slFreeResources (0x{hr:08x})"))?,
                )
            };

            let wide_dir = wide_non_verbatim(plugin_dir);
            let dir_ptr = wide_dir.as_ptr();
            let features = [SL_FEATURE_DLSS];
            let prefs = SlPreferences {
                base: SlBaseStructure {
                    next: ptr::null_mut(),
                    struct_type: GUID_PREFERENCES,
                    struct_version: 1,
                },
                show_console: false,
                log_level: 0,
                paths_to_plugins: &dir_ptr,
                num_paths_to_plugins: 1,
                path_to_logs_and_data: ptr::null(),
                allocate_callback: ptr::null(),
                release_callback: ptr::null(),
                log_message_callback: ptr::null(),
                flags: SL_PREF_DISABLE_CL_STATE_TRACKING
                    | SL_PREF_DISABLE_DEBUG_TEXT
                    | SL_PREF_USE_MANUAL_HOOKING
                    | SL_PREF_USE_FRAME_BASED_TAGGING,
                features_to_load: features.as_ptr(),
                num_features_to_load: features.len() as u32,
                application_id: 0,
                engine: 0, // eCustom
                engine_version: ENGINE_VERSION.as_ptr(),
                project_id: PROJECT_ID.as_ptr(),
                render_api: 1, // eD3D12
            };
            let rc = unsafe { init_fn(&prefs, SL_SDK_VERSION) };
            if rc != SL_RESULT_OK {
                return Err(format!("slInit failed (result={rc})"));
            }

            *guard = Some(StreamlineExports {
                _library: library,
                shutdown,
                set_d3d_device,
                get_feature_version,
                get_feature_function,
                get_new_frame_token,
                set_constants,
                set_tag_for_frame,
                evaluate_feature,
                free_resources,
                ref_count: 0,
                bound_device: 0,
            });
        }

        let sl = guard.as_mut().unwrap();
        let dev_addr = d3d_device.as_raw() as usize;
        if sl.bound_device != dev_addr {
            let rc = unsafe { (sl.set_d3d_device)(d3d_device.as_raw()) };
            if rc != SL_RESULT_OK {
                return Err(format!("slSetD3DDevice failed (result={rc})"));
            }
            sl.bound_device = dev_addr;
        }

        let mut fver = SlFeatureVersion {
            base: SlBaseStructure {
                next: ptr::null_mut(),
                struct_type: GUID_FEATURE_VERSION,
                struct_version: 1,
            },
            version_sl: SlVersion::default(),
            version_ngx: SlVersion::default(),
        };
        let _ = unsafe { (sl.get_feature_version)(SL_FEATURE_DLSS, &mut fver) };
        let version = format!(
            "NVIDIA DLSS {}.{} (SL {}.{}.{})",
            fver.version_ngx.major,
            fver.version_ngx.minor,
            fver.version_sl.major,
            fver.version_sl.minor,
            fver.version_sl.build
        );

        let mut set_opts_raw = ptr::null_mut();
        let fn_rc = unsafe {
            (sl.get_feature_function)(
                SL_FEATURE_DLSS,
                c"slDLSSSetOptions".as_ptr(),
                &mut set_opts_raw,
            )
        };
        if fn_rc != SL_RESULT_OK || set_opts_raw.is_null() {
            return Err(format!("slGetFeatureFunction(slDLSSSetOptions) failed (result={fn_rc})"));
        }
        let set_opts: FnSlDlssSetOptions = unsafe { std::mem::transmute(set_opts_raw) };
        let viewport_id = 0u32;
        let vp = SlViewportHandle {
            base: SlBaseStructure {
                next: ptr::null_mut(),
                struct_type: GUID_VIEWPORT,
                struct_version: 1,
            },
            value: viewport_id,
        };
        let opts = SlDlssOptions {
            base: SlBaseStructure {
                next: ptr::null_mut(),
                struct_type: GUID_DLSS_OPTIONS,
                struct_version: 3,
            },
            mode: dlss_mode_from_quality(quality),
            output_width: output_size[0],
            output_height: output_size[1],
            sharpness: 0.0,
            pre_exposure: 1.0,
            exposure_scale: 1.0,
            color_buffers_hdr: 1,
            indicator_invert_x: 0,
            indicator_invert_y: 0,
            dlaa_preset: 0,
            quality_preset: 0,
            balanced_preset: 0,
            performance_preset: 0,
            ultra_performance_preset: 0,
            ultra_quality_preset: 0,
            use_auto_exposure: 1,
            alpha_upscaling_enabled: 0,
        };
        let opt_rc = unsafe { set_opts(&vp, &opts) };
        if opt_rc != SL_RESULT_OK {
            return Err(format!("slDLSSSetOptions failed (result={opt_rc})"));
        }
        sl.ref_count += 1;
        drop(guard);

        let allocator = unsafe {
            dx12_com::device_create_command_allocator(
                d3d_device.as_raw(),
                D3D12_COMMAND_LIST_TYPE_DIRECT,
            )
        }
        .map_err(|hr| format!("DLSS CreateCommandAllocator failed (0x{hr:08x})"))?;
        let list = unsafe {
            dx12_com::device_create_command_list(
                d3d_device.as_raw(),
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                allocator.as_raw(),
            )
        }
        .map_err(|hr| format!("DLSS CreateCommandList failed (0x{hr:08x})"))?;
        let close_hr = unsafe { dx12_com::cmdlist_close(list.as_raw()) };
        if close_hr < 0 {
            return Err(format!("DLSS initial Close failed (0x{close_hr:08x})"));
        }
        let fence = unsafe {
            dx12_com::device_create_fence(d3d_device.as_raw(), 0, D3D12_FENCE_FLAG_NONE)
        }
        .map_err(|hr| format!("DLSS CreateFence failed (0x{hr:08x})"))?;
        let event = EventHandle::create_auto_reset()
            .map_err(|hr| format!("DLSS CreateEventW failed (0x{hr:08x})"))?;

        let output = dx12_upscale::create_output(device, queue, output_size);
        let output_view = output.create_view(&Default::default());

        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            d3d_device,
            d3d_queue,
            allocator,
            list,
            fence,
            event,
            submitted: 0,
            frame_index: 0,
            viewport_id,
            input_size,
            output_size,
            version,
            output,
            output_view,
        })
    }

    pub fn version_string(&self) -> &str {
        &self.version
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
        prev_view_proj: Mat4,
        view_proj: Mat4,
    ) -> Result<(), String> {
        let inputs = [frame.color, frame.depth, frame.motion_vectors];
        dx12_upscale::prepare_dispatch(&self.device, &self.queue, inputs, &self.output);

        let [color, depth, motion, output] =
            [frame.color, frame.depth, frame.motion_vectors, &self.output]
                .map(|t| unsafe { t.as_hal::<Dx12>() });
        let raw = |t: &wgpu::hal::dx12::Texture| unsafe { t.raw_resource().as_raw() };
        let (Some(color), Some(depth), Some(motion), Some(output)) = (color, depth, motion, output)
        else {
            return Err("DLSS requires native DX12 textures".to_string());
        };

        let guard = STREAMLINE_GLOBAL
            .lock()
            .map_err(|_| "Streamline mutex poisoned".to_string())?;
        let sl = guard
            .as_ref()
            .ok_or_else(|| "Streamline runtime not initialized".to_string())?;

        unsafe {
            let hr = dx12_com::allocator_reset(self.allocator.as_raw());
            if hr < 0 {
                return Err(format!("DLSS allocator Reset failed (0x{hr:08x})"));
            }
            let hr = dx12_com::cmdlist_reset(self.list.as_raw(), self.allocator.as_raw());
            if hr < 0 {
                return Err(format!("DLSS cmdlist Reset failed (0x{hr:08x})"));
            }

            let mut token = ptr::null_mut();
            let tok_rc = (sl.get_new_frame_token)(&mut token, &self.frame_index);
            if tok_rc != SL_RESULT_OK || token.is_null() {
                let _ = dx12_com::cmdlist_close(self.list.as_raw());
                return Err(format!("slGetNewFrameToken failed (result={tok_rc})"));
            }
            self.frame_index = self.frame_index.wrapping_add(1);

            let vp = SlViewportHandle {
                base: SlBaseStructure {
                    next: ptr::null_mut(),
                    struct_type: GUID_VIEWPORT,
                    struct_version: 1,
                },
                value: self.viewport_id,
            };

            let eye = Vec3::from_array(frame.camera.eye);
            let target = Vec3::from_array(frame.camera.target);
            let up_in = Vec3::from_array(frame.camera.up).normalize_or_zero();
            let fwd = (target - eye).normalize_or_zero();
            let right = fwd.cross(up_in).normalize_or_zero();
            let up = right.cross(fwd).normalize_or_zero();
            let aspect = self.output_size[0] as f32 / self.output_size[1].max(1) as f32;
            let fov = frame.camera.fovy_deg.to_radians().clamp(0.05, 3.0);
            let proj = glam::camera::rh::proj::directx::perspective(
                fov,
                aspect,
                frame.camera.znear.max(0.001),
                frame.camera.zfar.max(frame.camera.znear + 1.0),
            );
            let inv_proj = proj.inverse();
            let clip_to_prev = prev_view_proj * view_proj.inverse();
            let prev_to_clip = clip_to_prev.inverse();

            let consts = SlConstants {
                base: SlBaseStructure {
                    next: ptr::null_mut(),
                    struct_type: GUID_CONSTANTS,
                    struct_version: 2,
                },
                camera_view_to_clip: mat4_to_row_major(proj),
                clip_to_camera_view: mat4_to_row_major(inv_proj),
                clip_to_lens_clip: mat4_to_row_major(Mat4::IDENTITY),
                clip_to_prev_clip: mat4_to_row_major(clip_to_prev),
                prev_clip_to_clip: mat4_to_row_major(prev_to_clip),
                jitter_offset: frame.jitter,
                mvec_scale: [1.0, 1.0],
                camera_pinhole_offset: [0.0, 0.0],
                camera_pos: eye.to_array(),
                camera_up: up.to_array(),
                camera_right: right.to_array(),
                camera_fwd: fwd.to_array(),
                camera_near: frame.camera.znear.max(0.001),
                camera_far: frame.camera.zfar.max(frame.camera.znear + 1.0),
                camera_fov: fov,
                camera_aspect_ratio: aspect,
                motion_vectors_invalid_value: 0.0,
                depth_inverted: 0,
                camera_motion_included: 1,
                motion_vectors_3d: 0,
                reset: u8::from(frame.reset),
                orthographic_projection: 0,
                motion_vectors_dilated: 0,
                motion_vectors_jittered: 0,
                min_relative_linear_depth_object_separation: 40.0,
            };
            let c_rc = (sl.set_constants)(&consts, token, &vp);
            if c_rc != SL_RESULT_OK {
                let _ = dx12_com::cmdlist_close(self.list.as_raw());
                return Err(format!("slSetConstants failed (result={c_rc})"));
            }

            let make_res = |ptr: *mut c_void, dims: [u32; 2], fmt: u32, state: u32| SlResource {
                base: SlBaseStructure {
                    next: ptr::null_mut(),
                    struct_type: GUID_RESOURCE,
                    struct_version: 1,
                },
                ty: 0, // eTex2d
                native: ptr,
                memory: ptr::null_mut(),
                view: ptr::null_mut(),
                state,
                width: dims[0],
                height: dims[1],
                native_format: fmt,
                mip_levels: 1,
                array_layers: 1,
                gpu_virtual_address: 0,
                flags: 0,
                usage: 0,
                internal_flags: 0,
                reserved: 0,
            };

            let mut res_depth = make_res(
                raw(&depth),
                self.input_size,
                DXGI_FORMAT_D32_FLOAT,
                D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
            );
            let mut res_mv = make_res(
                raw(&motion),
                self.input_size,
                DXGI_FORMAT_R16G16_FLOAT,
                D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
            );
            let mut res_in = make_res(
                raw(&color),
                self.input_size,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
            );
            let mut res_out = make_res(
                raw(&output),
                self.output_size,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            );

            let in_ext = SlExtent {
                top: 0,
                left: 0,
                width: self.input_size[0],
                height: self.input_size[1],
            };
            let out_ext = SlExtent {
                top: 0,
                left: 0,
                width: self.output_size[0],
                height: self.output_size[1],
            };

            let tags = [
                SlResourceTag {
                    base: SlBaseStructure {
                        next: ptr::null_mut(),
                        struct_type: GUID_RESOURCE_TAG,
                        struct_version: 1,
                    },
                    resource: &mut res_depth,
                    buffer_type: SL_BUFFER_DEPTH,
                    lifecycle: SL_LIFECYCLE_VALID_UNTIL_EVALUATE,
                    extent: in_ext,
                },
                SlResourceTag {
                    base: SlBaseStructure {
                        next: ptr::null_mut(),
                        struct_type: GUID_RESOURCE_TAG,
                        struct_version: 1,
                    },
                    resource: &mut res_mv,
                    buffer_type: SL_BUFFER_MOTION_VECTORS,
                    lifecycle: SL_LIFECYCLE_VALID_UNTIL_EVALUATE,
                    extent: in_ext,
                },
                SlResourceTag {
                    base: SlBaseStructure {
                        next: ptr::null_mut(),
                        struct_type: GUID_RESOURCE_TAG,
                        struct_version: 1,
                    },
                    resource: &mut res_in,
                    buffer_type: SL_BUFFER_SCALING_INPUT_COLOR,
                    lifecycle: SL_LIFECYCLE_VALID_UNTIL_EVALUATE,
                    extent: in_ext,
                },
                SlResourceTag {
                    base: SlBaseStructure {
                        next: ptr::null_mut(),
                        struct_type: GUID_RESOURCE_TAG,
                        struct_version: 1,
                    },
                    resource: &mut res_out,
                    buffer_type: SL_BUFFER_SCALING_OUTPUT_COLOR,
                    lifecycle: SL_LIFECYCLE_VALID_UNTIL_EVALUATE,
                    extent: out_ext,
                },
            ];

            let tag_rc = (sl.set_tag_for_frame)(
                token,
                &vp,
                tags.as_ptr(),
                tags.len() as u32,
                self.list.as_raw(),
            );
            if tag_rc != SL_RESULT_OK {
                let _ = dx12_com::cmdlist_close(self.list.as_raw());
                return Err(format!("slSetTagForFrame failed (result={tag_rc})"));
            }

            let eval_inputs = [&vp as *const SlViewportHandle as *const SlBaseStructure];
            let eval_rc = (sl.evaluate_feature)(
                SL_FEATURE_DLSS,
                token,
                eval_inputs.as_ptr(),
                eval_inputs.len() as u32,
                self.list.as_raw(),
            );
            let close_hr = dx12_com::cmdlist_close(self.list.as_raw());
            if eval_rc != SL_RESULT_OK {
                return Err(format!("slEvaluateFeature(DLSS) failed (result={eval_rc})"));
            }
            if close_hr < 0 {
                return Err(format!("DLSS cmdlist Close failed (0x{close_hr:08x})"));
            }

            dx12_com::queue_execute_command_lists(self.d3d_queue.as_raw(), self.list.as_raw());
            let next_val = self.submitted + 1;
            let sig_hr =
                dx12_com::queue_signal(self.d3d_queue.as_raw(), self.fence.as_raw(), next_val);
            if sig_hr < 0 {
                return Err(format!("DLSS queue Signal failed (0x{sig_hr:08x})"));
            }
            self.submitted = next_val;
            let wait_hr = dx12_com::wait_for_fence(
                self.d3d_device.as_raw(),
                self.fence.as_raw(),
                self.event.as_raw(),
                next_val,
                5000,
            );
            if wait_hr < 0 {
                return Err(format!("DLSS fence wait failed (0x{wait_hr:08x})"));
            }
        }
        Ok(())
    }

    pub fn capture_rgba16(&self) -> Result<Vec<u8>, String> {
        dx12_upscale::capture_rgba16(&self.device, &self.queue, &self.output)
            .map_err(|e| e.to_string())
    }
}

impl Drop for NativeDlssDx12 {
    fn drop(&mut self) {
        unsafe {
            if self.submitted > 0 {
                let _ = dx12_com::wait_for_fence(
                    self.d3d_device.as_raw(),
                    self.fence.as_raw(),
                    self.event.as_raw(),
                    self.submitted,
                    INFINITE,
                );
            }
        }
        if let Ok(mut guard) = STREAMLINE_GLOBAL.lock() {
            if let Some(sl) = guard.as_mut() {
                let vp = SlViewportHandle {
                    base: SlBaseStructure {
                        next: ptr::null_mut(),
                        struct_type: GUID_VIEWPORT,
                        struct_version: 1,
                    },
                    value: self.viewport_id,
                };
                unsafe {
                    let _ = (sl.free_resources)(SL_FEATURE_DLSS, &vp);
                }
                sl.ref_count = sl.ref_count.saturating_sub(1);
                if sl.ref_count == 0 {
                    let sl_owned = guard.take().unwrap();
                    unsafe {
                        let _ = (sl_owned.shutdown)();
                    }
                }
            }
        }
    }
}

fn wide_non_verbatim(path: &Path) -> Vec<u16> {
    use std::path::{Component, Prefix};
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
