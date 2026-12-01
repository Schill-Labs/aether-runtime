# Finite sun shadows on Vulkan

Orb Rush accepts an angular radius in the native hardware ray-shadow path.
The default zero radius traces one hard-shadow ray. A finite radius distributes
16 visibility rays across the light's solid angle. Their directions stay fixed
across frames. The game keeps its authored directional light and PBR shading.

```powershell
cargo run --release --locked -p aether-host --example dx12_present -- --orb-rush --ray-shadows --sun-radius-deg 12
cargo run --release --locked -p aether-host --example vulkan_ray_shadows -- evidence/soft-sun --soft-sun --gpu-timing
```

The proof renders a receiver and two blockers with a vertical light, held
camera, and direct lighting. On MikeTest's RTX 5060 Ti with driver 596.49, the
blockers at heights 0.35 and 1.3 world units produced 6-pixel and 26-pixel
penumbras at 640 x 360. Hard-shadow widths were both zero. The soft light
preserved the central umbra and full light outside each penumbra. Restoring
radius zero reproduced the default hard-shadow capture byte-for-byte.

## Orb Rush replay timing

The GPU timestamps measure the renderer's passes for the same scripted run at
640 x 360. Each radius has four alternating repeats of 180 frames after 30
warm-up frames per repeat.

| Radius | Median GPU frame | P95 GPU frame | Median PBR pass | P95 PBR pass |
| --- | ---: | ---: | ---: | ---: |
| 0° | 0.081 ms | 0.093 ms | 0.025 ms | 0.030 ms |
| 12° | 0.341 ms | 0.475 ms | 0.310 ms | 0.405 ms |

MikeTest retains the images, receiver profiles, and raw timestamp rows under
`evidence/aether-soft-sun-penumbra`.
