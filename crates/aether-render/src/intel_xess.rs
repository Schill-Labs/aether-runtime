//! Intel XeSS Super Resolution on Aether's DX12 queue (100% pure-Rust FFI to `libxess.dll`).
use crate::dx12_com::{
    self, ComPtr, EventHandle, Library, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE,
    INFINITE, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use crate::{dx12_upscale, TemporalFrame};
use std::error::Error;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use wgpu::hal::api::Dx12;
use windows_core::Interface;

const XESS_RESULT_SUCCESS: i32 = 0;
const XESS_QUALITY_SETTING_PERFORMANCE: i32 = 101;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XessVersion {
    major: u16,
    minor: u16,
    patch: u16,
    reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Xess2d {
    x: u32,
    y: u32,
}

#[repr(C)]
struct XessD3d12InitParams {
    output_resolution: Xess2d,
    quality_setting: i32,
    init_flags: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
}

#[repr(C)]
struct XessD3d12ExecuteParams {
    color_texture: *mut c_void,
    velocity_texture: *mut c_void,
    depth_texture: *mut c_void,
    exposure_scale_texture: *mut c_void,
    responsive_pixel_mask_texture: *mut c_void,
    output_texture: *mut c_void,
    jitter_offset_x: f32,
    jitter_offset_y: f32,
    exposure_scale: f32,
    reset_history: u32,
    input_width: u32,
    input_height: u32,
    input_color_base: Xess2d,
    input_motion_vector_base: Xess2d,
    input_depth_base: Xess2d,
    input_responsive_mask_base: Xess2d,
    reserved0: Xess2d,
    output_color_base: Xess2d,
    descriptor_heap: *mut c_void,
    descriptor_heap_offset: u32,
}

type FnGetVersion = unsafe extern "C" fn(*mut XessVersion) -> i32;
type FnCreateContext = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32;
type FnInit = unsafe extern "C" fn(*mut c_void, *const XessD3d12InitParams) -> i32;
type FnGetInputResolution =
    unsafe extern "C" fn(*mut c_void, *const Xess2d, i32, *mut Xess2d) -> i32;
type FnSetVelocityScale = unsafe extern "C" fn(*mut c_void, f32, f32) -> i32;
type FnExecute = unsafe extern "C" fn(*mut c_void, *mut c_void, *const XessD3d12ExecuteParams) -> i32;
type FnDestroyContext = unsafe extern "C" fn(*mut c_void) -> i32;

struct NativeXess {
    // Field drop order is significant: wait/destroy context before freeing library.
    context: *mut c_void,
    destroy: FnDestroyContext,
    execute: FnExecute,
    device: ComPtr,
    queue: ComPtr,
    allocator: ComPtr,
    list: ComPtr,
    fence: ComPtr,
    event: EventHandle,
    submitted: u64,
    input: Xess2d,
    _library: Library,
}

unsafe impl Send for NativeXess {}

impl Drop for NativeXess {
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
                (self.destroy)(self.context);
                self.context = ptr::null_mut();
            }
        }
    }
}

pub struct IntelXess {
    native: NativeXess,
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

        let library = unsafe {
            Library::load(
                &path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|hr| format!("XeSS initialize failed ({hr}, 0x{hr:08x})"))?;

        let (get_version, create, init, get_input, set_velocity, destroy, execute) = unsafe {
            (
                library.symbol::<FnGetVersion>(c"xessGetVersion"),
                library.symbol::<FnCreateContext>(c"xessD3D12CreateContext"),
                library.symbol::<FnInit>(c"xessD3D12Init"),
                library.symbol::<FnGetInputResolution>(c"xessGetInputResolution"),
                library.symbol::<FnSetVelocityScale>(c"xessSetVelocityScale"),
                library.symbol::<FnDestroyContext>(c"xessDestroyContext"),
                library.symbol::<FnExecute>(c"xessD3D12Execute"),
            )
        };
        let (get_version, create, init, get_input, set_velocity, destroy, execute) = (
            check_sym("initialize", get_version)?,
            check_sym("initialize", create)?,
            check_sym("initialize", init)?,
            check_sym("initialize", get_input)?,
            check_sym("initialize", set_velocity)?,
            check_sym("initialize", destroy)?,
            check_sym("initialize", execute)?,
        );

        let mut actual = XessVersion::default();
        check("initialize", unsafe { get_version(&mut actual) })?;

        let (d3d_device, d3d_queue) = {
            let hal = unsafe { device.as_hal::<Dx12>() }.ok_or("missing DX12 device")?;
            let dev = unsafe { ComPtr::from_raw_borrowed(hal.raw_device().as_raw()) }
                .ok_or("null DX12 device")?;
            let q = unsafe { ComPtr::from_raw_borrowed(hal.raw_queue().as_raw()) }
                .ok_or("null DX12 queue")?;
            (dev, q)
        };

        let mut context = ptr::null_mut();
        check("initialize", unsafe { create(d3d_device.as_raw(), &mut context) })?;
        if context.is_null() {
            return Err("XeSS returned no context".into());
        }

        #[allow(clippy::type_complexity)]
        let init_result: Result<(Xess2d, ComPtr, ComPtr, ComPtr, EventHandle), Box<dyn Error>> =
            (|| {
                let options = XessD3d12InitParams {
                    output_resolution: Xess2d {
                        x: output[0],
                        y: output[1],
                    },
                    quality_setting: XESS_QUALITY_SETTING_PERFORMANCE,
                    init_flags: 0,
                    creation_node_mask: 1,
                    visible_node_mask: 1,
                    temp_buffer_heap: ptr::null_mut(),
                    buffer_heap_offset: 0,
                    temp_texture_heap: ptr::null_mut(),
                    texture_heap_offset: 0,
                    pipeline_library: ptr::null_mut(),
                };
                check("initialize", unsafe { init(context, &options) })?;
                let mut input_res = Xess2d::default();
                check("initialize", unsafe {
                    get_input(
                        context,
                        &options.output_resolution,
                        options.quality_setting,
                        &mut input_res,
                    )
                })?;
                // XeSS SR uses previous-to-current velocity. Aether stores current-to-previous.
                check("initialize", unsafe { set_velocity(context, -1.0, -1.0) })?;

                let allocator = unsafe {
                    dx12_com::device_create_command_allocator(
                        d3d_device.as_raw(),
                        D3D12_COMMAND_LIST_TYPE_DIRECT,
                    )
                }
                .map_err(|hr| format!("XeSS initialize failed ({hr}, 0x{hr:08x})"))?;
                let list = unsafe {
                    dx12_com::device_create_command_list(
                        d3d_device.as_raw(),
                        0,
                        D3D12_COMMAND_LIST_TYPE_DIRECT,
                        allocator.as_raw(),
                    )
                }
                .map_err(|hr| format!("XeSS initialize failed ({hr}, 0x{hr:08x})"))?;
                check_hr("initialize", unsafe { dx12_com::cmdlist_close(list.as_raw()) })?;
                let fence = unsafe {
                    dx12_com::device_create_fence(d3d_device.as_raw(), 0, D3D12_FENCE_FLAG_NONE)
                }
                .map_err(|hr| format!("XeSS initialize failed ({hr}, 0x{hr:08x})"))?;
                let event = EventHandle::create_auto_reset()
                    .map_err(|hr| format!("XeSS initialize failed ({hr}, 0x{hr:08x})"))?;
                Ok((input_res, allocator, list, fence, event))
            })();

        let (input_res, allocator, list, fence, event) = match init_result {
            Ok(v) => v,
            Err(e) => {
                unsafe {
                    (destroy)(context);
                }
                return Err(e);
            }
        };

        let native = NativeXess {
            context,
            destroy,
            execute,
            device: d3d_device,
            queue: d3d_queue,
            allocator,
            list,
            fence,
            event,
            submitted: 0,
            input: input_res,
            _library: library,
        };

        Ok(Self {
            native,
            device: device.clone(),
            queue: queue.clone(),
            input: [input_res.x, input_res.y],
            version: [actual.major, actual.minor, actual.patch],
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

        unsafe {
            check_hr("execute", dx12_com::allocator_reset(self.native.allocator.as_raw()))?;
            check_hr(
                "execute",
                dx12_com::cmdlist_reset(self.native.list.as_raw(), self.native.allocator.as_raw()),
            )?;
            let params = XessD3d12ExecuteParams {
                color_texture: raw(&color),
                velocity_texture: raw(&motion),
                depth_texture: raw(&depth),
                exposure_scale_texture: ptr::null_mut(),
                responsive_pixel_mask_texture: ptr::null_mut(),
                output_texture: raw(&output),
                jitter_offset_x: frame.jitter[0],
                jitter_offset_y: frame.jitter[1],
                exposure_scale: 1.0,
                reset_history: u32::from(frame.reset),
                input_width: self.native.input.x,
                input_height: self.native.input.y,
                input_color_base: Xess2d::default(),
                input_motion_vector_base: Xess2d::default(),
                input_depth_base: Xess2d::default(),
                input_responsive_mask_base: Xess2d::default(),
                reserved0: Xess2d::default(),
                output_color_base: Xess2d::default(),
                descriptor_heap: ptr::null_mut(),
                descriptor_heap_offset: 0,
            };
            let status = (self.native.execute)(
                self.native.context,
                self.native.list.as_raw(),
                &params,
            );
            let close_hr = dx12_com::cmdlist_close(self.native.list.as_raw());
            check("execute", status)?;
            check_hr("execute", close_hr)?;

            dx12_com::queue_execute_command_lists(
                self.native.queue.as_raw(),
                self.native.list.as_raw(),
            );
            let next = self.native.submitted + 1;
            check_hr(
                "execute",
                dx12_com::queue_signal(self.native.queue.as_raw(), self.native.fence.as_raw(), next),
            )?;
            self.native.submitted = next;
            check_hr(
                "execute",
                dx12_com::wait_for_fence(
                    self.native.device.as_raw(),
                    self.native.fence.as_raw(),
                    self.native.event.as_raw(),
                    next,
                    10_000,
                ),
            )?;
        }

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

fn check_sym<T>(step: &str, res: Result<T, i32>) -> Result<T, Box<dyn Error>> {
    res.map_err(|hr| format!("XeSS {step} failed ({hr}, 0x{hr:08x})").into())
}

fn check(step: &str, status: i32) -> Result<(), Box<dyn Error>> {
    if status >= XESS_RESULT_SUCCESS {
        Ok(())
    } else {
        Err(format!("XeSS {step} failed ({status}, 0x{status:08x})").into())
    }
}

fn check_hr(step: &str, hr: i32) -> Result<(), Box<dyn Error>> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(format!("XeSS {step} failed ({hr}, 0x{hr:08x})").into())
    }
}
