#[cfg(not(windows))]
fn main() {
    eprintln!("DLSS Frame Generation capability probe requires Windows DX12");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sdk = std::env::args_os()
        .nth(1)
        .ok_or("pass the signed Streamline bin/x64 folder")?;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    if info.backend != wgpu::Backend::Dx12 {
        return Err("select the DX12 backend with WGPU_BACKEND=dx12".into());
    }
    let (device, _) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let result = aether_render::nvidia_framegen::probe(&device, std::path::Path::new(&sdk))?;
    println!(
        "{}",
        serde_json::json!({
            "test": "streamline_dlss_frame_generation_capability",
            "adapter": info.name,
            "driver": info.driver,
            "backend": format!("{:?}", info.backend),
            "streamline_version": result.streamline_version,
            "feature_requirements": result.requirements,
            "support_code": result.support_code,
            "support": result.support,
            "rendered_frames": 0,
            "generated_frames": 0,
        })
    );
    Ok(())
}
