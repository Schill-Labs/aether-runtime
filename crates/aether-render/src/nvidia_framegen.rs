//! Query Streamline DLSS-G support on the renderer's actual DX12 adapter.

use std::ffi::{c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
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
    // Streamline appends a forward slash to this path. Win32 extended paths
    // (returned by canonicalize) disable normal forward slash translation.
    let plugins = std::path::absolute(plugins)?;
    let wide: Vec<_> = plugins.as_os_str().encode_wide().chain([0]).collect();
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
