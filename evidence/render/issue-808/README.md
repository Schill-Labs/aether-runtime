# Mixed-scene MicroMesh evidence

The fixture combines two buildings, repeated sphere props, two procedurally rigged humanoids, alpha-cutout and blended geometry, a fabric material, and a water volume. The archived settlement captures show the rest pose and a second pose with a rotated upper arm. A separate occluder fixture moves a skinned mesh with a bone transform to exercise same-frame disocclusion and repeatedly inserts and removes the character and water.

| Backend | Conventional | Mixed MicroMesh | Per-frame GPU timestamps |
| --- | --- | --- | --- |
| DX12 | [Capture](DX12/conventional.png) | [Capture](DX12/mixed.png) | [120 samples per path](DX12/timings.json) |
| Vulkan | [Capture](Vulkan/conventional.png) | [Capture](Vulkan/mixed.png) | [120 samples per path](Vulkan/timings.json) |

Each backend directory also contains the rest-pose settlement and the dry, occluded, disoccluded, and water regression frames. The JSON records the renderer commit, physical adapter and driver, device features, scene counts, and fixed camera.

## Render order

- Conventional opaque and alpha-cutout draws populate depth and the color, normal, motion, and optional albedo targets. Both MicroMesh visibility writes test and update that depth. The resolve writes only where a MicroMesh fragment won the depth test.
- The second visibility pass retries clusters rejected by prior-frame Hi-Z against current opaque depth. Late opaque passes contribute to the final pyramid for the next frame. Transparency depth-tests against the composed opaque scene, and water samples the composed scene and depth in its existing pass.
- Both shading paths use the same snapshot shadow scene. Skinned entities keep private deformed vertices and persistent shadow BLAS refits. Rigid entities retain model motion vectors, and the temporal resolver rejects skinned history where a previous deformation is unavailable. A change in MicroMesh routing or a visibility-buffer toggle invalidates the relevant history.
- `Renderer::snapshot_micromesh_status()` reports the requested settings, indirect-draw support, entity count routed on the last frame, and scene and per-content fallback reasons. `micromesh_stats()` reports GPU culling, including passes 1 and 2. The test also opens a device with the indirect features disabled and verifies conventional shading.

The static Hi-Z control in [#800](https://github.com/Schill-Labs/aether-runtime/issues/800) reported two pass-2 recoveries on lavapipe. Pass-1 depth contains only surviving clusters. Rebuilding the conservative max-depth pyramid from that incomplete coverage can uncover part of a footprint even when the scene is stationary. Both existing controls now verify that the foreground still wins in the image, some candidates stay occluded, every deferred cluster is accounted for, and moving the occluder reveals the target in the same frame.

## Reproduce

```powershell
$env:AETHER_808_REQUIRE_GPU = 'all' # Use 'DX12' or 'Vulkan' to require one backend.
$env:AETHER_808_ARTIFACT_DIR = Join-Path $PWD 'evidence/render/issue-808'
$env:AETHER_808_SOURCE_REVISION = git rev-parse HEAD
cargo test -p aether-render gpu_snapshot_micromesh_mixed_scene -- --nocapture --test-threads=1
```

Each profile holds the second pose and uses the same 320 × 180 resolution, camera, temporal AA, and lighting for both paths. It warms each path for 60 frames, then records 120 GPU timestamp intervals in the development build. The total interval covers offscreen render work. The PBR interval ends after opaque resolve for MicroMesh and after the main conventional pass for conventional rendering. Skinning uploads, CPU preparation, readback, and presentation are outside the reported intervals.

| RTX 5060 Ti backend | Conventional p50 / p95 (ms) | Mixed MicroMesh p50 / p95 (ms) |
| --- | ---: | ---: |
| DX12 | 0.049 / 0.052 | 0.151 / 0.164 |
| Vulkan | 0.049 / 0.051 | 0.177 / 0.187 |

Both timed paths used ray-traced shadows. The mixed scene routed 16 of 21 mesh entities through MicroMesh. The extra passes cost GPU time for this small fixture. These samples come from one run per backend on a shared workstation.
