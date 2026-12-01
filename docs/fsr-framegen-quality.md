# FSR frame-generation midpoint quality

The Windows DX12 example exercises the existing Aether indexed PBR renderer and AMD FSR Frame Generation provider. It renders a translating camera and independently moving striped foreground over a stationary tiled backdrop. The camera and foreground follow fixed analytic trajectories. All geometry is rendered at 1280×720 with zero raster jitter. The provider also generates 1280×720 and receives scene-linear color, depth and previous-minus-current motion vectors.

The six measured endpoint pairs end at ticks 8, 11, 14, 17, 20 and 23 of a 60 Hz simulation. The provider sees the 24 full ticks. After their captures, Aether renders each half-tick reference independently using the same PBR pipeline. A previous-endpoint baseline chooses the earlier endpoint on the midpoint tie. The blend baseline averages endpoint RGB in scene-linear space.

The scorer derives visibility from the authored camera, foreground bounds and plane depths. The moving region is the visible rectangle at the midpoint. Static-world background points are visible and unoccluded at both endpoints. Disoccluded background points are visible at the midpoint and covered by the previous rectangle in its view. The scorer checks its midpoint visibility against the independently rendered foreground, then aggregates errors over selected pixels.

## Run

Use the pinned AMD FidelityFX SDK 2.4.0 set by the developer shell. Keep the SDK DX12 frame-generation DLL next to the loader. The scorer requires Python with NumPy.

```powershell
$loader = Join-Path $env:AETHER_AMD_FSR_SDK 'signedbin/amd_fidelityfx_loader_dx12.dll'
cargo run --locked --release -p aether-render --features amd-fsr-framegen --example fsr_framegen_quality -- $loader ./framegen-capture
python scripts/measure-fsr-framegen-quality.py ./framegen-capture ./framegen-quality.json
```

## MikeTest result

NVIDIA GeForce RTX 5060 Ti with driver 596.49 ran AMD FSR Frame Generation provider 3.1.6 on DX12. All six sampled output frames differed from both rendered endpoints. The errors below are scene-linear RGB RMSE against the separately rendered midpoint.

| Region | Pixels across six pairs | FSR | Previous endpoint | Linear blend |
|---|---:|---:|---:|---:|
| All | 5,529,600 | 0.02611 | 0.09256 | 0.06652 |
| Moving foreground | 468,162 | 0.04696 | 0.19761 | 0.14335 |
| Static visible background | 4,868,465 | 0.01440 | 0.05767 | 0.04127 |
| Disoccluded background | 67,544 | 0.08879 | 0.43213 | 0.22254 |

FSR lowered whole-image RMSE by 60.7% relative to the blend. The disoccluded background had the largest residual per pixel. Results apply to this offscreen authored trajectory and measure image quality.
