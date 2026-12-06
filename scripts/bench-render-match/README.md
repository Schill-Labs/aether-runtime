# Strict render comparison preflight

## Geometry qualification

Run the six deterministic native workloads on a required physical adapter with a fresh evidence directory.

~~~powershell
py -3 scripts/bench-render-match/geometry.py capture C:/evidence/micromesh-dx12 --require-adapter --backend dx12
~~~

Use `--backend vulkan` or `--backend metal` to select another backend. Use `--release` to build the release test binary. The command exits 0 after it renders and archives all scenarios, 77 for an optional unsupported adapter, and 1 for a capture failure or an unsupported required adapter. Use `--software` to request a CPU-backed wgpu adapter for correctness work. Software and unknown adapter classes are ineligible for physical-GPU claims. `AETHER_REQUIRE_GPU=1` also makes the targeted Rust test fail when the required render path cannot be exercised.

The geometry profile reuses the comparison receipt and observation envelopes, SHA-256 artifact references, raw RGBA images, presentation markers, and per-tick GPU timestamps. It adds geometry state and uses the applicable subset of the comparison facts. A geometry receipt describes a native workload and has its own release gate. The strict cross-engine preflight below requires full equivalent scene, lighting, effects, and presentation facts from both engines.

The evidence directory contains the exact command, source revision and working-tree status, build hash, GPU/backend/driver, settings, warmup count, per-tick camera and scene trace, source geometry, captures and raw times. The capture uses a fixed 192×144 offscreen render at native resolution, 3 warmup ticks and 8 captured ticks per workload. It serializes capture readbacks between frames for diagnosis. Keep each evidence directory intact and archive it with the corresponding contract.

| Scope | Boundary |
| --- | --- |
| Scene sync CPU | Wall time in `try_sync_scene_snapshot` for the fixture, including synchronous preparation and uploads issued there. |
| Render preparation CPU | Normal draw entry through final command encoder finish. Includes earlier queue writes and any preparatory submissions. Excludes fixture mutation, scene sync and GPU telemetry mapping. |
| Final submit CPU | The final wgpu queue submit call with an already encoded command buffer. |
| GPU | Timestamp pair from the frame encoder's start through its final graphics command. Excludes the diagnostic copies, earlier skinning submissions, offscreen image readback and presentation. |
| Presentation | Offscreen frame entry/exit markers identify the boundary. Display presentation is unavailable in this fixture. The live window renderer can separately report host-side successful acquire and present call durations, which exclude scanout. |

Every timing range in the receipt is a frame sample. A batched wall-clock duration divided by frame count is a throughput average. Compute percentiles only from individual valid samples in the same scope. Performance claims must name the scene, hardware, driver, settings, timing scope, and correctness checks that passed. These offscreen single-renderer workloads measure no multiplayer capacity.

`Renderer::geometry_capabilities()` reports the adapter, enabled device features, and support. MicroMesh requires counted indirect draws and indirect first instance. `last_geometry_frame()` reports the requested and executed MicroMesh and visibility-buffer states and the actual decision's fallback. Today the snapshot path needs the visibility buffer and falls back for skinned entries or water volumes. The forward indexed path also falls back for indexed skinning. A submitted MicroMesh path can select zero clusters. Use the GPU sample to establish that it emitted geometry. Masked and blended materials can still use forward material passes, and material graph overrides retain their separate draws.

Enable live counters via `set_geometry_telemetry(true)` and drain `poll_geometry_gpu_samples()` regularly. Join results to the submitted frame by frame ID. The three-slot ring drops samples under pressure and exposes the drop count. Selected triangles count culling survivors. Indirect triangles count those written into valid GPU command slots before raster tests. Snapshot source counts separate asset identity from visible instances and potential full-detail triangles. The legacy indexed input has no asset identities. Buffer sizes are wgpu logical allocations. Scene scratch includes persistent cull/indirect buffers, while the driver controls heap commitment, staging and physical placement. Accounting-only page metrics are separate, and actual paging metrics are unavailable until a provider implements the path.

### Release gate

Pin the observed input facts, settings, and independently reviewed reference frame hashes in an `aether.render-match/1` contract with `profile: geometry`. Run the gate per target hardware configuration.

~~~powershell
$receipts = Get-ChildItem C:/evidence/micromesh-dx12 -Filter run.json -Recurse
py -3 scripts/bench-render-match/geometry.py qualify geometry-contract.json $receipts.FullName
~~~

The [gate fixtures](geometry_test.py) show the contract fields. Pin references before capture from an independently reviewed run using the equivalent assets, trace, quality, resolution and timing boundaries. In this profile reference hashes are exact, so qualify separately per driver and hardware configuration. Required image checks tie reference frames to the executed ticks. Rendered receipts alone are insufficient to release streaming. The gate also checks real per-frame page activity, budget pressure and evictions, allocation reuse under changing instance counts, mixed-scene path activity, and the delayed/failed read and generation replacement events.

The capture fixtures exercise repeated assets, distinct assets over the modeled budget, skinning with water, instance churn, rapid turns and travel, and asset-generation replacement. They archive current behavior while shared cooked geometry (#807), mixed rendering (#808), and real page IO and eviction (#809) are pending. Delayed and failed read injection depends on the page provider. Coarse screen-space LOD selection is available now. A coarse fallback caused by missing pages and mixed-scene depth qualify only when those paths execute. The baseline capture will therefore fail release qualification.

## Cross-engine comparison

Run this gate before reporting a cross-engine image or performance comparison.

~~~powershell
py -3 scripts/bench-render-match/preflight.py contract.json aether/run.json unreal/run.json
~~~

Exit 0 means both independent runs have complete observed evidence and agree with the same pinned contract. Exit 1 lists missing evidence and differences without emitting benchmark results. The gate validates files and records from trusted capture instrumentation. Renderer names, presets, accepted console commands, and manually transcribed settings do not prove parity.

## Contract and observed receipts

The exact field and effect inventory is in [preflight.py](preflight.py). [The regression test](preflight_test.py) shows the complete wire format using temporary fixtures. The contract contains `schema: aether.render-match/1` and `facts`. Pin the contract before capture. Normalize both engine coordinate bases to the same world space and use the same serialization for source and runtime digests.

Each runtime writes a separate directory with `run.json`. It includes schema `aether.render-run/1`, an independent `run_id`, the `engine`, `build_sha256`, and four `observations`. Each observation gives a relative file `path` and `sha256`. Its JSON record uses schema `aether.render-observation/1` and repeats the run ID, engine, and build SHA. It records its `role`, the required groups in `facts`, and the relative `path` and `sha256` of its raw `payload`. Capture adapters must read live runtime state and executed markers in the sample window.

| Role | Required observed data |
| --- | --- |
| State | Simulation clock and tick IDs, camera projection and path, mesh/index data and transforms, triangle counts, decoded texture texels, material values, sampling/mips/LOD, all light terms, sky, working and output color, exposure, framebuffer sizes and precision, device and driver, and every effect. The state payload records executed passes and their actual values. |
| Image | Full-frame RGBA readback with the exact scene-linear or display capture stage, pixel format, alpha interpretation, channel order, origin, and color space. Concatenate rows for each capture tick in order, with no padding or headers. Formats are little-endian RGBA16F and RGBA8 UNORM. |
| Presentation | The same offscreen or swapchain and compositor boundary, refresh, buffering, VSync and limiter. The payload uses schema `aether.render-presentation/1`, the capture run ID, and JSON `frames` with `tick`, `entry`, and `exit` for each measured tick. |
| Timing | The same hardware timer domain, start and end stages, queue coverage, presentation inclusion and instrumentation state. The payload uses schema `aether.render-timestamps/1`, the run ID, and JSON `frames` with integer `tick`, `start_ns`, and `end_ns`. The frame-ID hash is SHA-256 of the compact UTF-8 JSON array of tick IDs. |

Record a versioned algorithm identity and the complete parameters for each enabled effect, including formats, sample counts, filters, resolution, random seed and history where applicable. Record excluded effects as `enabled: false`, `algorithm: off`, `parameters: {}`. Both runs must account for every effect in the contract. Extend the inventory and schema before adding an uncovered effect. Read executed AA and upscaling after warmup, since startup may use different settings.

The decoded HDR environment signature comes from world-direction radiance after decoding and orientation, at a pinned sampling domain and format. Record its basis, sampler and linear intensity separately from the source file. Direct sun and fill include their world direction, linear color, physical intensity, shape, and shadow participation. Record ambient and hemisphere lighting separately from indirect lighting.

Use equivalent explicit start and end stages in both GPU command streams with defined queue synchronization. Record presentation as a separate boundary if excluded. Browser callback cadence, UE outer graphics scope, and timestamps around different stages represent different measurements. Image readbacks validate capture boundaries. This tool checks eligibility without scoring pixels or speeds.

## Retained Studio and Sponza evidence

~~~powershell
py -3 scripts/bench-render-match/audit_retained.py <evidence-root>
~~~

The audit records render scope occurrences and source SHA-256 values. Both retained datasets are ineligible. Neither renderer emitted a strict receipt. No new paired Sponza comparison or ranking was produced.

| Aspect | Studio | Sponza |
| --- | --- | --- |
| Geometry and camera | Shared authored Lantern camera and model targets. Actual per-tick matrices, texture decoding and filtering still need equivalent runtime fingerprints. | Exact Khronos source hashes, 262,267 classic LOD0 triangles, 103 primitives, 25 materials, 69 textures and five camera keys. Equivalent per-tick matrices and texture fingerprints remain unverified. |
| HDR sky and lights | Aether uses the pinned equirectangular HDR, baked ground visibility and a local probe. UE uses a rotated cubemap and Skylight with Lumen. The corrected source orientation still needs equal decoded, filtered world radiance. The scene has no analytical sun or fill. | Aether generates a courtyard sRGB texture. The UE RGBE derivative uses a different sampling pipeline. Both have the same authored direct light cues. Aether also uses ambient and hemisphere light terms. |
| AO, GI, shadows and reflections | Ground visibility and local or environment lighting in Aether differ from UE Lumen. | Aether balanced uses VSM shadows and environment lighting. Unreal runs ShadowDepths, Lumen screen probe gather and Lumen reflections. |
| AA and post | Aether spatial SMAA and ACESFilmic/sRGB. UE steady-state TAA and its stock display pipeline. Common-display diagnostics transform the images after capture. | Aether balanced uses SMAA, bloom and courtyard fog. UE uses steady-state TAA, has bloom configured off, and lacks equivalent courtyard fog. |
| Temporal startup | The Unreal trace has two startup TSR events and 3,644 TAA events. | The standalone trace has two startup TSR events and 180 TAA events. |
| Output and timing | Both have 1920×1080 captures. The WebGL render query and Unreal outer Graphics0 frame cover different work. | Both have 1920×1080 captures. Chrome's canvas path differs from the UE offscreen path. Output extents and disabled dynamic resolution do not establish internal per-pass dimensions. |

Match the decoded environment, color transform and every source light, including the receiver and backdrop. Match shadow, AO, GI, reflections, fog, AA, temporal filters and every other enabled pass. Emit live state after warmup, validate per-tick camera and image target, then collect equivalent hardware and presentation markers. Retained unmatched captures remain available for diagnosis.
