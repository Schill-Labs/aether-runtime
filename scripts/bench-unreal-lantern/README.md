# Unreal Lantern benchmark

The harness uses Unreal Engine 5.8.4 on Windows with Direct3D 12 SM6 and hardware ray tracing. It imports the repository’s shared Lantern GLB and HDRI, verifies their hashes, and creates an isolated project in the output directory. The six-direction CPU probe checks the imported HDRI orientation before capture. The scene retains authored yaw 0° and applies Unreal's equivalent 270° specified-cube angle.

Use a Windows PowerShell session, a local Unreal Engine installation, Node and the repository’s installed Three.js. Pass `-ThreeRoot` to use another installation of the same Three.js version. The measurement phase uses Python with NumPy, Pillow and OpenEXR. The sibling [photoreal comparison requirements](../bench-photoreal-reference/requirements.txt) provide the measurement dependencies.

```powershell
$ue = 'C:/Program Files/Epic Games/UE_5.8'
$output = 'C:/Benchmarks/Lantern Unreal'
$python = 'C:/Benchmarks/reference-venv/Scripts/python.exe'
$harness = './scripts/bench-unreal-lantern/run.cmd'

& $harness -Phase Prepare -UERoot $ue -OutputDirectory $output
& $harness -Phase Render -UERoot $ue -OutputDirectory $output
& $harness -Phase Measure -UERoot $ue -OutputDirectory $output -Python $python
```

On Windows, `run.cmd` launches this local benchmark with RemoteSigned for its PowerShell process. Machine and user policies keep their existing settings.

`Prepare` runs Unreal Python with NullRHI. It creates separate Movie Render Queue and standalone viewport projects. The default derived data cache is local to the output directory. Supply `-DdcDirectory` during `Prepare` to use an existing benchmark cache. The first hardware run can spend several minutes compiling shaders.

`Render` captures 1280×720 Lumen and 64-sample and 1,024-sample path-traced PNG and linear EXR pairs under `reference/Images`. The path presets use eight bounces, one temporal sample and disabled camera denoising. The 1,024-sample preset also explicitly disables the denoiser CVar. The standalone game captures exact 1280×720 and 3840×2160 viewport PNGs under `realtime/Images` using native TAA and 100% internal resolution. Dynamic resolution, temporal upsampling, VSync and the FPS cap are off. Windows captures are offscreen. Pass `-ViewportOnly` to both `Render` and `Measure` for the timing sweep.

`Measure` reads the rendered images and exports the GPU graphics queue from Unreal Insights. It checks the captured viewport sizes and projected silhouette, discards the first 30 frames with Lumen reflection work and requires at least 120 measured frames at each resolution. The reported graphics spans exclude physical presentation. If a host needs more time to reach the sample requirement, choose a longer `-ViewportSeconds` during a fresh render.

The outputs include `reference/Logs/image-receipt.json`, `reference/Logs/convergence-measurement.json` and `realtime/Logs/realtime-benchmark.json`. For common ACES display PNGs, pass `-AetherLinear` to `Measure` with the matching 1280×720 little-endian top-left RGBA16F Aether capture. Install the [image evaluator requirements](../bench-photoreal-reference/requirements.txt). The same command writes the common fully opaque mask, region counts, display SSIM and scene-linear errors against the 1,024-sample reference to `reference/Logs/studio-quality.json`.
