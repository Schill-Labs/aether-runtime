use std::error::Error;
use wgpu::{Device, Queue, Texture};

pub(crate) fn create_output(device: &Device, queue: &Queue, output_size: [u32; 2]) -> Texture {
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("DX12 linear HDR upscale output"),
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
    output
}

pub(crate) fn capture_rgba16(
    device: &Device,
    queue: &Queue,
    output: &Texture,
) -> Result<Vec<u8>, Box<dyn Error>> {
    use std::{sync::mpsc, time::Duration};
    let extent = output.size();
    let row = extent.width * 8;
    let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_row = row.div_ceil(alignment) * alignment;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("DX12 upscaled HDR capture"),
        size: u64::from(padded_row) * u64::from(extent.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: output,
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
    let submission = queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device.poll(wgpu::PollType::Wait {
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

pub(crate) fn prepare_dispatch(
    device: &Device,
    queue: &Queue,
    inputs: [&Texture; 3],
    output: &Texture,
) {
    let mut encoder = device.create_command_encoder(&Default::default());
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
                texture: output,
                selector: None,
                state: wgpu::TextureUses::STORAGE_READ_WRITE,
            }]),
    );
    queue.submit([encoder.finish()]);
}

/// Returns the native `ID3D12Resource` pointer behind a wgpu texture, or `None` when the
/// texture is not a DX12 texture.
///
/// wgpu-core's `as_hal` guard holds the device's snatch lock for reading. Holding two guards at
/// once on one thread is a recursive read lock: debug builds panic on it and release builds can
/// deadlock behind a waiting writer. This helper drops the guard before returning, so callers can
/// fetch several textures in a row.
///
/// # Safety
/// The pointer is valid only while `texture` is alive and has not been destroyed.
pub(crate) unsafe fn raw_dx12_texture(texture: &Texture) -> Option<*mut std::ffi::c_void> {
    use windows_core::Interface;
    let guard = unsafe { texture.as_hal::<wgpu::hal::api::Dx12>() }?;
    Some(unsafe { guard.raw_resource().as_raw() })
}
