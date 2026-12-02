//! Query Intel XeSS-FG (XeFG) support and present temporal frames through the XeFG DXGI proxy swap
//! chain (100% pure-Rust FFI to `libxess_fg.dll` and `libxell.dll`).

use crate::dx12_com::{
    self, ComPtr, CreateDXGIFactory2, D3d12CommandQueueDesc, D3d12ResourceBarrier,
    D3d12ResourceTransitionBarrier, DxgiSampleDesc, DxgiSwapChainDesc1, EventHandle, Library,
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
    D3D12_RESOURCE_BARRIER_FLAG_NONE, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PRESENT, DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_MWA_NO_ALT_ENTER, DXGI_SCALING_STRETCH, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IID_IDXGIFACTORY4, IID_IDXGISWAPCHAIN3,
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};
use crate::TemporalFrame;
use glam::{Mat4, Vec3};
use std::ffi::{c_char, c_void, CStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_core::{GUID, Interface};

const BUFFER_COUNT: u32 = 3;
const SHADER_RESOURCE: u32 =
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

const XEFG_SWAPCHAIN_RESULT_SUCCESS: i32 = 0;
const XEFG_SWAPCHAIN_RV_UNTIL_NEXT_PRESENT: i32 = 0;
const XEFG_SWAPCHAIN_INIT_FLAG_NONE: u32 = 0;
const XEFG_SWAPCHAIN_UI_MODE_NONE: i32 = 1;
const XEFG_SWAPCHAIN_RES_HUDLESS_COLOR: i32 = 0;
const XEFG_SWAPCHAIN_RES_DEPTH: i32 = 1;
const XEFG_SWAPCHAIN_RES_MOTION_VECTOR: i32 = 2;
const XEFG_SWAPCHAIN_LOGGING_LEVEL_DEBUG: i32 = 0;

const XELL_RESULT_SUCCESS: i32 = 0;
const XELL_SIMULATION_START: i32 = 0;
const XELL_SIMULATION_END: i32 = 1;
const XELL_RENDERSUBMIT_START: i32 = 2;
const XELL_RENDERSUBMIT_END: i32 = 3;
const XELL_PRESENT_START: i32 = 4;
const XELL_PRESENT_END: i32 = 5;

static OWNER: AtomicBool = AtomicBool::new(false);

struct OwnerGuard;

impl OwnerGuard {
    fn try_acquire() -> NativeResult<Self> {
        if OWNER.swap(true, Ordering::AcqRel) {
            Err("XeFG is already in use".into())
        } else {
            Ok(Self)
        }
    }
}

impl Drop for OwnerGuard {
    fn drop(&mut self) {
        OWNER.store(false, Ordering::Release);
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XefgVersion {
    major: u16,
    minor: u16,
    patch: u16,
    reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Xefg2d {
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XefgProperties {
    required_descriptor_count: u32,
    temp_buffer_heap_size: u64,
    temp_texture_heap_size: u64,
    constant_buffer_size: u64,
    max_supported_interpolations: u32,
}

#[repr(C)]
struct XefgInitParams {
    application_swapchain: *mut c_void,
    init_flags: u32,
    max_interpolated_frames: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
    ui_mode: i32,
}

#[repr(C)]
struct XefgResourceData {
    ty: i32,
    validity: i32,
    resource_base: Xefg2d,
    resource_size: Xefg2d,
    resource: *mut c_void,
    incoming_state: u32,
}

#[repr(C)]
struct XefgFrameConstantData {
    view_matrix: [f32; 16],
    projection_matrix: [f32; 16],
    jitter_offset_x: f32,
    jitter_offset_y: f32,
    motion_vector_scale_x: f32,
    motion_vector_scale_y: f32,
    reset_history: u32,
    frame_render_time: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XefgPresentStatus {
    frames_presented: u32,
    frame_gen_result: i32,
    is_frame_gen_enabled: u32,
}

#[repr(C)]
struct XellSleepParams {
    minimum_interval_us: u32,
    flags: u32,
}

type FnXefgLogCallback = unsafe extern "C" fn(*const c_char, i32, *mut c_void);

type FnXefgGetVersion = unsafe extern "C" fn(*mut XefgVersion) -> i32;
type FnXefgCreateContext = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32;
type FnXefgGetProperties = unsafe extern "C" fn(*mut c_void, *mut XefgProperties) -> i32;
type FnXefgInitFromDesc = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const DxgiSwapChainDesc1,
    *const c_void,
    *mut c_void,
    *mut c_void,
    *const XefgInitParams,
) -> i32;
type FnXefgGetSwapChainPtr =
    unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
type FnXefgTagFrameConstants =
    unsafe extern "C" fn(*mut c_void, u32, *const XefgFrameConstantData) -> i32;
type FnXefgTagFrameResource =
    unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *const XefgResourceData) -> i32;
type FnXefgSetEnabled = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type FnXefgSetPresentId = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type FnXefgGetLastPresentStatus =
    unsafe extern "C" fn(*mut c_void, *mut XefgPresentStatus) -> i32;
type FnXefgSetLatencyReduction = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;
type FnXefgSetLoggingCallback =
    unsafe extern "C" fn(*mut c_void, i32, FnXefgLogCallback, *mut c_void) -> i32;
type FnXefgDestroy = unsafe extern "C" fn(*mut c_void) -> i32;

type FnXellCreateContext = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32;
type FnXellDestroyContext = unsafe extern "C" fn(*mut c_void) -> i32;
type FnXellSetSleepMode = unsafe extern "C" fn(*mut c_void, *const XellSleepParams) -> i32;
type FnXellSleep = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type FnXellAddMarkerData = unsafe extern "C" fn(*mut c_void, u32, i32) -> i32;

unsafe extern "C" fn xefg_debug_log(msg: *const c_char, level: i32, _user: *mut c_void) {
    if !msg.is_null() {
        let text = unsafe { CStr::from_ptr(msg) }.to_string_lossy();
        eprintln!("[xefg {level}] {text}");
    }
}

struct XefgApi {
    get_version: FnXefgGetVersion,
    create_context: FnXefgCreateContext,
    get_properties: FnXefgGetProperties,
    init_from_desc: FnXefgInitFromDesc,
    get_swapchain: FnXefgGetSwapChainPtr,
    tag_constants: FnXefgTagFrameConstants,
    tag_resource: FnXefgTagFrameResource,
    set_enabled: FnXefgSetEnabled,
    set_present_id: FnXefgSetPresentId,
    get_last_status: FnXefgGetLastPresentStatus,
    set_latency: Option<FnXefgSetLatencyReduction>,
    set_logging: Option<FnXefgSetLoggingCallback>,
    destroy: FnXefgDestroy,

    xell_create: Option<FnXellCreateContext>,
    xell_destroy: Option<FnXellDestroyContext>,
    xell_set_sleep: Option<FnXellSetSleepMode>,
    xell_sleep: Option<FnXellSleep>,
    xell_marker: Option<FnXellAddMarkerData>,

    _xell_lib: Option<Library>,
    _xefg_lib: Library,
}

impl XefgApi {
    fn load(bin_dir: &Path) -> NativeResult<Self> {
        let root = std::path::absolute(bin_dir)?;
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
        let fg_wide = wide_null(&root.join("libxess_fg.dll"));
        let xefg_lib = unsafe { Library::load(&fg_wide, flags) }
            .map_err(|_| "Cannot load libxess_fg.dll")?;

        let req = |name: &CStr| -> NativeResult<*mut c_void> {
            unsafe { xefg_lib.symbol::<*mut c_void>(name) }
                .map_err(|_| "Required libxess_fg.dll exports are missing".into())
        };
        let get_version: FnXefgGetVersion =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainGetVersion")?) };
        let create_context: FnXefgCreateContext =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainD3D12CreateContext")?) };
        let get_properties: FnXefgGetProperties =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainGetProperties")?) };
        let init_from_desc: FnXefgInitFromDesc =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainD3D12InitFromSwapChainDesc")?) };
        let get_swapchain: FnXefgGetSwapChainPtr =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainD3D12GetSwapChainPtr")?) };
        let tag_constants: FnXefgTagFrameConstants =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainTagFrameConstants")?) };
        let tag_resource: FnXefgTagFrameResource =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainD3D12TagFrameResource")?) };
        let set_enabled: FnXefgSetEnabled =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainSetEnabled")?) };
        let set_present_id: FnXefgSetPresentId =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainSetPresentId")?) };
        let get_last_status: FnXefgGetLastPresentStatus =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainGetLastPresentStatus")?) };
        let destroy: FnXefgDestroy =
            unsafe { std::mem::transmute_copy(&req(c"xefgSwapChainDestroy")?) };
        let set_latency =
            unsafe { xefg_lib.symbol::<FnXefgSetLatencyReduction>(c"xefgSwapChainSetLatencyReduction") }.ok();
        let set_logging =
            unsafe { xefg_lib.symbol::<FnXefgSetLoggingCallback>(c"xefgSwapChainSetLoggingCallback") }.ok();

        let ll_wide = wide_null(&root.join("libxell.dll"));
        let xell_lib = unsafe { Library::load(&ll_wide, flags) }.ok();
        let (xell_create, xell_destroy, xell_set_sleep, xell_sleep, xell_marker) =
            if let Some(ref lib) = xell_lib {
                unsafe {
                    (
                        lib.symbol::<FnXellCreateContext>(c"xellD3D12CreateContext").ok(),
                        lib.symbol::<FnXellDestroyContext>(c"xellDestroyContext").ok(),
                        lib.symbol::<FnXellSetSleepMode>(c"xellSetSleepMode").ok(),
                        lib.symbol::<FnXellSleep>(c"xellSleep").ok(),
                        lib.symbol::<FnXellAddMarkerData>(c"xellAddMarkerData").ok(),
                    )
                }
            } else {
                (None, None, None, None, None)
            };

        Ok(Self {
            get_version,
            create_context,
            get_properties,
            init_from_desc,
            get_swapchain,
            tag_constants,
            tag_resource,
            set_enabled,
            set_present_id,
            get_last_status,
            set_latency,
            set_logging,
            destroy,
            xell_create,
            xell_destroy,
            xell_set_sleep,
            xell_sleep,
            xell_marker,
            _xell_lib: xell_lib,
            _xefg_lib: xefg_lib,
        })
    }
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
    let _guard = OwnerGuard::try_acquire()?;
    let native =
        unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("requires a DX12 device")?;
    let api = XefgApi::load(bin_dir)?;
    let mut ver = XefgVersion::default();
    check_xefg(unsafe { (api.get_version)(&mut ver) }, "xefgSwapChainGetVersion")?;
    let mut ctx = ptr::null_mut();
    check_xefg(
        unsafe { (api.create_context)(native.raw_device().as_raw(), &mut ctx) },
        "xefgSwapChainD3D12CreateContext",
    )?;
    let mut props = XefgProperties::default();
    let pr = unsafe { (api.get_properties)(ctx, &mut props) };
    unsafe {
        (api.destroy)(ctx);
    }
    check_xefg(pr, "xefgSwapChainGetProperties")?;
    Ok(Capabilities {
        version: [ver.major as u32, ver.minor as u32, ver.patch as u32],
        max_interpolations: props.max_supported_interpolations,
        xell_loaded: api._xell_lib.is_some(),
    })
}

/// Intel XeFG owns presentation on this window's DXGI proxy swap chain.
pub struct Presenter {
    // Field drop order is significant: drop swapchain before ctx, ctx before DLLs & owner guard.
    device_raw: ComPtr,
    queue: ComPtr,
    swapchain: Option<ComPtr>,
    allocator: ComPtr,
    command_list: ComPtr,
    fence: ComPtr,
    fence_value: u64,
    event: EventHandle,
    width: u32,
    height: u32,
    current_present_id: u32,
    ctx: *mut c_void,
    xell: *mut c_void,
    api: XefgApi,
    _guard: OwnerGuard,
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
        let guard = OwnerGuard::try_acquire()?;
        let api = XefgApi::load(bin_dir)?;
        let device_raw = {
            let hal = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }
                .ok_or("requires a DX12 device")?;
            unsafe { ComPtr::from_raw_borrowed(hal.raw_device().as_raw()) }
                .ok_or("null DX12 device")?
        };

        let mut ctx = ptr::null_mut();
        check_xefg(
            unsafe { (api.create_context)(device_raw.as_raw(), &mut ctx) },
            "xefgSwapChainD3D12CreateContext",
        )?;

        let mut xell = ptr::null_mut();
        let setup = (|| -> NativeResult<(ComPtr, ComPtr, ComPtr, ComPtr, ComPtr, EventHandle)> {
            let env_name: Vec<u16> = "AETHER_XEFG_LOG\0".encode_utf16().collect();
            if let Some(set_log) = api.set_logging {
                if unsafe { dx12_com::GetEnvironmentVariableW(env_name.as_ptr(), ptr::null_mut(), 0) } != 0 {
                    unsafe {
                        set_log(ctx, XEFG_SWAPCHAIN_LOGGING_LEVEL_DEBUG, xefg_debug_log, ptr::null_mut());
                    }
                }
            }

            let mut props = XefgProperties::default();
            check_xefg(
                unsafe { (api.get_properties)(ctx, &mut props) },
                "xefgSwapChainGetProperties",
            )?;
            if props.max_supported_interpolations == 0 {
                return Err("XeFG reports zero supported interpolations on this adapter".into());
            }

            if let (Some(xell_create), Some(xell_set_sleep), Some(set_latency)) =
                (api.xell_create, api.xell_set_sleep, api.set_latency)
            {
                if unsafe { xell_create(device_raw.as_raw(), &mut xell) } == XELL_RESULT_SUCCESS
                    && !xell.is_null()
                {
                    let sleep_params = XellSleepParams {
                        minimum_interval_us: 0,
                        flags: 1, // bLowLatencyMode=1, bLowLatencyBoost=0
                    };
                    unsafe {
                        xell_set_sleep(xell, &sleep_params);
                        set_latency(ctx, xell);
                    }
                }
            }

            let queue_desc = D3d12CommandQueueDesc {
                ty: D3D12_COMMAND_LIST_TYPE_DIRECT,
                priority: 0,
                flags: 0,
                node_mask: 0,
            };
            let queue = unsafe {
                dx12_com::device_create_command_queue(device_raw.as_raw(), &queue_desc)
            }
            .map_err(|hr| format_hr("Create XeFG presentation queue", hr))?;

            let mut factory_raw = ptr::null_mut();
            check_hr(
                unsafe { CreateDXGIFactory2(0, &IID_IDXGIFACTORY4, &mut factory_raw) },
                "CreateDXGIFactory2",
            )?;
            let factory = unsafe { ComPtr::from_raw_owned(factory_raw) }
                .ok_or("CreateDXGIFactory2 returned null")?;

            let desc = DxgiSwapChainDesc1 {
                width: extent[0],
                height: extent[1],
                format: DXGI_FORMAT_R8G8B8A8_UNORM,
                stereo: 0,
                sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
                buffer_usage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                buffer_count: BUFFER_COUNT,
                scaling: DXGI_SCALING_STRETCH,
                swap_effect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                alpha_mode: DXGI_ALPHA_MODE_IGNORE,
                flags: 0,
            };

            let init = XefgInitParams {
                application_swapchain: ptr::null_mut(),
                init_flags: XEFG_SWAPCHAIN_INIT_FLAG_NONE,
                max_interpolated_frames: 1,
                creation_node_mask: 0,
                visible_node_mask: 0,
                temp_buffer_heap: ptr::null_mut(),
                buffer_heap_offset: 0,
                temp_texture_heap: ptr::null_mut(),
                texture_heap_offset: 0,
                pipeline_library: ptr::null_mut(),
                ui_mode: XEFG_SWAPCHAIN_UI_MODE_NONE,
            };

            check_xefg(
                unsafe {
                    (api.init_from_desc)(
                        ctx,
                        window,
                        &desc,
                        ptr::null(),
                        queue.as_raw(),
                        factory.as_raw(),
                        &init,
                    )
                },
                "xefgSwapChainD3D12InitFromSwapChainDesc",
            )?;

            let mut sc_raw = ptr::null_mut();
            check_xefg(
                unsafe { (api.get_swapchain)(ctx, &IID_IDXGISWAPCHAIN3, &mut sc_raw) },
                "xefgSwapChainD3D12GetSwapChainPtr",
            )?;
            let swapchain = unsafe { ComPtr::from_raw_owned(sc_raw) }
                .ok_or("XeFG returned null swap chain")?;

            check_hr(
                unsafe {
                    dx12_com::factory_make_window_association(
                        factory.as_raw(),
                        window,
                        DXGI_MWA_NO_ALT_ENTER,
                    )
                },
                "Disable Alt+Enter",
            )?;
            check_xefg(unsafe { (api.set_enabled)(ctx, 1) }, "xefgSwapChainSetEnabled")?;

            let allocator = unsafe {
                dx12_com::device_create_command_allocator(
                    device_raw.as_raw(),
                    D3D12_COMMAND_LIST_TYPE_DIRECT,
                )
            }
            .map_err(|hr| format_hr("Create copy allocator", hr))?;
            let command_list = unsafe {
                dx12_com::device_create_command_list(
                    device_raw.as_raw(),
                    0,
                    D3D12_COMMAND_LIST_TYPE_DIRECT,
                    allocator.as_raw(),
                )
            }
            .map_err(|hr| format_hr("Create copy list", hr))?;
            check_hr(
                unsafe { dx12_com::cmdlist_close(command_list.as_raw()) },
                "Close initial copy list",
            )?;
            let fence = unsafe {
                dx12_com::device_create_fence(device_raw.as_raw(), 0, D3D12_FENCE_FLAG_NONE)
            }
            .map_err(|hr| format_hr("Create copy fence", hr))?;
            let event = EventHandle::create_auto_reset()
                .map_err(|_| "Create copy fence event failed")?;

            Ok((queue, swapchain, allocator, command_list, fence, event))
        })();

        let (queue, swapchain, allocator, command_list, fence, event) = match setup {
            Ok(v) => v,
            Err(err) => {
                unsafe {
                    if !ctx.is_null() {
                        (api.set_enabled)(ctx, 0);
                        (api.destroy)(ctx);
                    }
                    if !xell.is_null() {
                        if let Some(d) = api.xell_destroy {
                            d(xell);
                        }
                    }
                }
                return Err(err);
            }
        };

        Ok(Self {
            device_raw,
            queue,
            swapchain: Some(swapchain),
            allocator,
            command_list,
            fence,
            fence_value: 0,
            event,
            width: extent[0],
            height: extent[1],
            current_present_id: 0,
            ctx,
            xell,
            api,
            _guard: guard,
        })
    }

    pub fn begin_frame(&mut self, index: u32) -> NativeResult<()> {
        self.current_present_id = index + 1;
        if !self.xell.is_null() {
            if let (Some(sleep), Some(marker)) = (self.api.xell_sleep, self.api.xell_marker) {
                unsafe {
                    sleep(self.xell, self.current_present_id);
                    marker(self.xell, self.current_present_id, XELL_SIMULATION_START);
                }
            }
        }
        Ok(())
    }

    pub fn begin_render(&mut self) -> NativeResult<()> {
        if !self.xell.is_null() && self.current_present_id > 0 {
            if let Some(marker) = self.api.xell_marker {
                unsafe {
                    marker(self.xell, self.current_present_id, XELL_SIMULATION_END);
                    marker(self.xell, self.current_present_id, XELL_RENDERSUBMIT_START);
                }
            }
        }
        Ok(())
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
        if self.current_present_id == 0 {
            return Err("XeFG frame did not begin".into());
        }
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

        let constants = XefgFrameConstantData {
            view_matrix: view,
            projection_matrix: projection,
            jitter_offset_x: frame.jitter[0],
            jitter_offset_y: frame.jitter[1],
            motion_vector_scale_x: 1.0,
            motion_vector_scale_y: 1.0,
            reset_history: u32::from(frame.reset),
            frame_render_time: frame_time_ms.max(0.1),
        };
        check_xefg(
            unsafe { (self.api.tag_constants)(self.ctx, self.current_present_id, &constants) },
            "xefgSwapChainTagFrameConstants",
        )?;

        let tag_tex = |ty: i32, res: *mut c_void, state: u32| -> NativeResult<()> {
            let data = XefgResourceData {
                ty,
                validity: XEFG_SWAPCHAIN_RV_UNTIL_NEXT_PRESENT,
                resource_base: Xefg2d { x: 0, y: 0 },
                resource_size: Xefg2d {
                    x: self.width,
                    y: self.height,
                },
                resource: res,
                incoming_state: state,
            };
            check_xefg(
                unsafe {
                    (self.api.tag_resource)(self.ctx, ptr::null_mut(), self.current_present_id, &data)
                },
                "xefgSwapChainD3D12TagFrameResource",
            )
        };
        tag_tex(XEFG_SWAPCHAIN_RES_HUDLESS_COLOR, raw(&color), D3D12_RESOURCE_STATE_COPY_SOURCE)?;
        tag_tex(XEFG_SWAPCHAIN_RES_DEPTH, raw(&depth), SHADER_RESOURCE)?;
        tag_tex(XEFG_SWAPCHAIN_RES_MOTION_VECTOR, raw(&motion), SHADER_RESOURCE)?;

        let sc = self.swapchain.as_ref().ok_or("missing XeFG swap chain")?;
        let back_idx = unsafe { dx12_com::swapchain_get_current_back_buffer_index(sc.as_raw()) };
        let target = unsafe { dx12_com::swapchain_get_buffer(sc.as_raw(), back_idx) }
            .map_err(|hr| format_hr("Get XeFG back buffer", hr))?;

        unsafe {
            check_hr(
                dx12_com::allocator_reset(self.allocator.as_raw()),
                "Reset copy allocator",
            )?;
            check_hr(
                dx12_com::cmdlist_reset(self.command_list.as_raw(), self.allocator.as_raw()),
                "Reset copy list",
            )?;
            let mut barrier = D3d12ResourceBarrier {
                ty: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                transition: D3d12ResourceTransitionBarrier {
                    resource: target.as_raw(),
                    subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    state_before: D3D12_RESOURCE_STATE_PRESENT,
                    state_after: D3D12_RESOURCE_STATE_COPY_DEST,
                },
            };
            dx12_com::cmdlist_resource_barrier(self.command_list.as_raw(), &barrier);
            dx12_com::cmdlist_copy_resource(
                self.command_list.as_raw(),
                target.as_raw(),
                raw(&color),
            );
            std::mem::swap(
                &mut barrier.transition.state_before,
                &mut barrier.transition.state_after,
            );
            dx12_com::cmdlist_resource_barrier(self.command_list.as_raw(), &barrier);
            check_hr(
                dx12_com::cmdlist_close(self.command_list.as_raw()),
                "Close copy list",
            )?;
            dx12_com::queue_execute_command_lists(self.queue.as_raw(), self.command_list.as_raw());
            self.fence_value += 1;
            check_hr(
                dx12_com::queue_signal(self.queue.as_raw(), self.fence.as_raw(), self.fence_value),
                "Signal XeFG copy",
            )?;
            check_hr(
                dx12_com::wait_for_fence(
                    self.device_raw.as_raw(),
                    self.fence.as_raw(),
                    self.event.as_raw(),
                    self.fence_value,
                    5000,
                ),
                "Timed out waiting for XeFG copy fence",
            )?;
        }

        check_xefg(
            unsafe { (self.api.set_present_id)(self.ctx, self.current_present_id) },
            "xefgSwapChainSetPresentId",
        )?;
        if !self.xell.is_null() {
            if let Some(marker) = self.api.xell_marker {
                unsafe {
                    marker(self.xell, self.current_present_id, XELL_RENDERSUBMIT_END);
                    marker(self.xell, self.current_present_id, XELL_PRESENT_START);
                }
            }
        }
        let hr = unsafe { dx12_com::swapchain_present(sc.as_raw(), 1, 0) };
        if !self.xell.is_null() {
            if let Some(marker) = self.api.xell_marker {
                unsafe {
                    marker(self.xell, self.current_present_id, XELL_PRESENT_END);
                }
            }
        }
        check_hr(hr, "Present XeFG swap chain")?;

        let mut status = XefgPresentStatus::default();
        let st = unsafe { (self.api.get_last_status)(self.ctx, &mut status) };
        let result_code = if st == XEFG_SWAPCHAIN_RESULT_SUCCESS {
            status.frame_gen_result
        } else {
            st
        };
        Ok(Presentation {
            result_code,
            frames_presented: status.frames_presented,
            frame_gen_enabled: status.is_frame_gen_enabled != 0,
            dxgi_status: hr as u32,
        })
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        unsafe {
            self.fence_value += 1;
            if dx12_com::queue_signal(self.queue.as_raw(), self.fence.as_raw(), self.fence_value)
                >= 0
            {
                let _ = dx12_com::wait_for_fence(
                    self.device_raw.as_raw(),
                    self.fence.as_raw(),
                    self.event.as_raw(),
                    self.fence_value,
                    2000,
                );
            }
            if !self.ctx.is_null() {
                (self.api.set_enabled)(self.ctx, 0);
            }
            self.swapchain.take();
            if !self.ctx.is_null() {
                (self.api.destroy)(self.ctx);
                self.ctx = ptr::null_mut();
            }
            if !self.xell.is_null() {
                if let Some(d) = self.api.xell_destroy {
                    d(self.xell);
                }
                self.xell = ptr::null_mut();
            }
        }
    }
}

fn wide_null(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn format_hr(op: &str, hr: i32) -> String {
    format!("{op} (0x{:08X})", hr as u32)
}

fn check_hr(hr: i32, op: &str) -> NativeResult<()> {
    if hr < 0 {
        Err(format_hr(op, hr).into())
    } else {
        Ok(())
    }
}

fn check_xefg(res: i32, op: &str) -> NativeResult<()> {
    if res != XEFG_SWAPCHAIN_RESULT_SUCCESS && res < 0 {
        Err(format!("{op} ({res})").into())
    } else {
        Ok(())
    }
}
