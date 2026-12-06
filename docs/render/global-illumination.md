# Aether global illumination

`aether-gi` provides a software path for dynamic opaque-scene lighting and a CPU reference for checking light transport. It owns mesh and global distance fields, surface-card radiance, and screen and world probes. The renderer's existing BounceField, MirrorDepth, TraceSeal, and ReSTIR paths are independent consumers or alternative sources. The crate has no renderer dependency. Its WGSL passes have CPU-side validation. Frame dispatch and device validation belong to the renderer integration.

## Scene representation and updates

- **Mesh fields.** `Mesh::new` validates indexed geometry and builds a deterministic BVH for nearest-point queries, scanline crossings, and exact ray hits. `MeshSdf::bake` samples triangle distance using double-precision geometry math and stores a padded, x-major `f32` grid. Solid signing sweeps a column of oriented crossings at a time with a half-open shared-edge rule. Solid inputs need welded edges with two opposite incidences. Winding is nonzero in solid regions, so a reversed inner shell cuts a cavity. Open sheets use unsigned distance.
- **Global clipmaps.** `GlobalSdf` merges placed fields by minimum distance. Instances reuse mesh-local data with translation, rotation, and positive uniform scale. Each level doubles cell spacing. Integer-snapped power-of-two rings retain overlapping samples when the camera moves. `replace_instances` recomposes the levels after scene changes, including removals. Traces pick the finest covered level, account for interpolation uncertainty, and report hit, covered miss, uncovered segment, or step limit. A software hit is approximate.
- **Surface cards.** `SurfaceCache` captures radiance into two square layers per triangle. The UV map uses `u = b1` and `v = b2 / (1 - u)` for barycentric weights `b1` and `b2`. Every texel maps to a point on the triangle. Lookup uses BVH proximity, surface-normal compatibility, and bilinear radiance interpolation. Relight and invalidate accept explicit card ranges.
- **World probes.** `WorldCache` stores nine cosine-convolved SH coefficients plus an 8 × 8 octahedral grid of incident radiance and first and second distance moments. Capture integrates texel solid angles and centers the nonconstant SH basis against the discrete quadrature to preserve uniform lighting. Octahedral lookup folds taps across edges. The gather weights the eight neighboring probes by trilinear position, directional visibility, and, for irradiance, receiver orientation. Missing or occluded coverage returns `None`. A transactional range update supports temporal blending. Invalidate stale distance moments before blending after geometry changes.
- **Screen probes.** `ScreenBuffer` takes world position, visible normal, and linear HDR per covered pixel, with a top-left origin and WebGPU clip depth. Screen tracing tests visible pixel planes and reprojection. `ScreenProbes` captures the nearest valid pixel to each tile center and gathers across adjacent tiles with bilateral depth and normal weights. Rejected gathers can query world irradiance.
- **Reflections.** `ReflectionSources::resolve` tries screen, an optional offscreen ray provider, an SDF hit shaded by its surface card, then directional world probes. A ray with uncovered lighting can fall back to the environment. An unresolved SDF occluder without a contributing probe keeps its distance and returns black. Each result identifies its source. The renderer supplies the reflection direction and applies its own specular response.

Use metres for geometry and trace intervals, linear RGB for radiance, and unit normals for shader inputs. Diffuse shading converts irradiance to reflected radiance with `albedo / π`.

## Multi-bounce and reference paths

The cache path alternates a surface-card snapshot and a probe snapshot. Seed cards with emission and shadowed point lights, refresh probes against those cards, then feed the snapshot back into the cards as one additional diffuse bounce. Hold the probe snapshot fixed while updating all card batches for that iteration. Keep world fallback out of world-probe population to avoid resampling the same probe state. Screen capture can use the updated world snapshot as fallback.

```rust
use aether_gi::{GiError, GlobalSdf, Lighting, ReferenceIntegrator, ReflectionSources,
                Scene, SurfaceCache, WorldCache};

fn propagate(
    scene: &Scene,
    lighting: &Lighting,
    sdf: &GlobalSdf,
    world: &mut WorldCache,
    reference: &ReferenceIntegrator,
) -> Result<(), GiError> {
    let mut cards = SurfaceCache::new(scene, 4)?;
    let faces = 0..scene.mesh().triangle_count();
    let probes = 0..world.probes().len();
    cards.relight_from_probes(faces.clone(), lighting, reference, None)?;
    for _ in 0..3 {
        let sources = ReflectionSources {
            screen: None, software: Some((sdf, &cards, 128)),
            world: None, lighting,
        };
        world.update(probes.clone(), 0.0, |ray| sources.resolve(ray, |_| None).sample)?;
        cards.relight_from_probes(faces.clone(), lighting, reference, Some(world))?;
    }
    // Capture outgoing light from the final card snapshot for the frame's gather.
    let sources = ReflectionSources {
        screen: None, software: Some((sdf, &cards, 128)),
        world: None, lighting,
    };
    world.update(probes, 0.0, |ray| sources.resolve(ray, |_| None).sample)?;
    Ok(())
}
```

The reference walks exact triangle intersections with explicit bounce and sample limits. It uses cosine-weighted Lambertian scattering, shadow rays for inverse-square point lights, emissive surfaces, and a constant environment. It reports first-hit distance separately from accumulated radiance. Fixed settings, seed, and inputs repeat on the same executable. Floating-point operations and trigonometric implementations can differ across architectures.

## WGSL integration

Both shaders use bind group 0 and 64 invocations along X. Dispatch `ceil(query_count / 64)` workgroups. The host supplies normalized directions, validated extents and indices, and storage buffers using the shader record layouts. Naga tests cover parsing, validation with no optional capabilities, entry points, and the record sizes and offsets below.

| Binding | `trace_clipmap` | `gather_world` |
| --- | --- | --- |
| 0 | 16-byte uniform with level count, step limit, and mesh error | 32-byte grid uniform with origin, spacing, dimensions, and visibility bias |
| 1 | 32-byte level records in finest-to-coarsest order. Distance offsets index floats | 160-byte probe records with nine padded RGB coefficients and a populated flag |
| 2 | Concatenated x-major level rings as `f32` | 64 × 32-byte radiance and distance-moment records per probe |
| 3 | 32-byte rays with origin and minimum distance, then direction and maximum distance | 32-byte queries with position, then direction and gather mode |
| 4 | 48-byte results with position and distance, normal and tolerance, then integer status | 16-byte results with RGB and a valid flag in alpha |

Clipmap status integers are 0 for covered miss, 1 for hit, 2 for uncovered, and 3 for step limit. The world gather mode is 0 for irradiance and nonzero for directional radiance. Missing probes still reserve slots in both storage arrays. GPU math is single precision, so compare CPU and GPU results with a tolerance informed by cell spacing and camera origin. The shader tests do not execute the passes on a GPU.

## Prior art and adopted practices

- **Unreal Engine.** Epic describes caching per-mesh fields in camera-centered global clipmaps and using screen traces before offscreen queries against geometry and a card cache. Aether adopts both patterns with its own ring layout and triangle card atlas. [Mesh Distance Fields](https://dev.epicgames.com/documentation/en-us/unreal-engine/mesh-distance-fields-in-unreal-engine), [Lumen Technical Details](https://dev.epicgames.com/documentation/en-us/unreal-engine/lumen-technical-details-in-unreal-engine)
- **Unity HDRP.** Adaptive Probe Volumes expose band limits for SH and validity-based sampling controls. Aether stores nine coefficients and suppresses contributions from missing or occluded probes. [HDRP Asset](https://github.com/Unity-Technologies/Graphics/blob/master/Packages/com.unity.render-pipelines.high-definition/Documentation~/HDRP-Asset.md), [Probe Volume troubleshooting](https://github.com/Unity-Technologies/Graphics/blob/master/Packages/com.unity.render-pipelines.high-definition/Documentation~/probevolumes-fixissues.md)
- **Frostbite.** The interactive GI preview traces irradiance against geometry. The GIBS talks describe runtime indirect lighting with a reusable surface representation. Aether keeps an exact-geometry reference alongside surface-cache feedback and gives the caller a bounded update range. [Interactive Light Map and Irradiance Volume Preview](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/2019-ray-tracing-gems-chapter-23-apers-edblom-derousiers-hillaire.pdf), [Shipping Dynamic Global Illumination in Frostbite](https://advances.realtimerendering.com/s2024/content/EA-GIBS2/Apers_Advances-s2024_Shipping-Dynamic-GI.pdf)
- **Decima.** Guerrilla's Horizon Zero Dawn team describes changing indirect sunlight by blending world irradiance volumes over the day cycle. Aether likewise lets lighting inputs and irradiance snapshots change independently of geometry. Its snapshots come from current ray samples. [Interview with Guerrilla's Horizon Zero Dawn team](https://80.lv/articles/horizon-zero-dawn-interview-with-the-team)
- **id Tech.** Sousa describes 8 × 8 octahedral probe tiles and a final gather that checks screen, world-radiance, then irradiance coverage. Aether applies fixed-size direction tiles and ordered, selectable caches. [Fast as Hell: idTech8 Global Illumination](https://advances.realtimerendering.com/s2025/content/SOUSA_SIGGRAPH_2025_Final.pdf)
- **Godot.** SDFGI combines cascaded world coverage with probe rays and biases. Aether applies doubled SDF spacing and an explicit probe ray interval and visibility bias. [Using SDFGI](https://docs.godotengine.org/en/latest/tutorials/3d/global_illumination/using_sdfgi.html)
- **Published methods.** Hart motivates distance-bound marching. The exact ray tracer uses the dominant-axis projection pattern described by Woop, Benthin, and Wald. Ramamoorthi and Hanrahan give the nine-coefficient diffuse convolution, and Majercik et al. describe visibility weighting with directional distance moments. [Sphere Tracing](https://experts.illinois.edu/en/publications/sphere-tracing-a-geometric-method-for-the-antialiased-ray-tracing/), [Watertight Ray/Triangle Intersection](https://jcgt.org/published/0002/01/05/), [Irradiance Environment Maps](https://lightfield.stanford.edu/papers/envmap/), [Ray-Traced Irradiance Fields](https://jcgt.org/published/0008/02/01/)

## Limits and validation

Dense storage is capped at 128³ mesh samples, 8 Mi global samples (32 MiB of distances), and 32,768 world probes. At the last cap the documented GPU layouts need 69 MiB for SH and octahedral buffers. Those are storage bounds, independent of frame rate. Mesh fields use fixed resolution and solid signing assumes consistent welded shells. Whole-instance updates recompose each level. Scale that varies by axis, deforming meshes, compact streamed fields, clustered card packing, probe relocation, and temporal denoising require additional work. The screen tracer uses fixed world steps. It can miss subpixel or thin features. No GPU timing, frame-quality score, or engine parity measurement has been established.

```text
cargo fmt -p aether-gi -p aether-diag -- --check
cargo test -p aether-gi
cargo clippy -p aether-gi --all-targets -- -D warnings
```

Synthetic tests exercise solid signs and cavities, shared edges, clipmap scroll and replacement, diffuse multi-bounce, point-light visibility, cache invalidation and temporal updates, HDR probe energy and octahedral seams, fallback order, and a changing-light cache loop. The diagnostic catalog is checked by the GI tests. The `AE-GI-0001` through `AE-GI-0004` block covers mesh, volume, lighting, and query validation.

## Follow-ups for the lead

- Wire mesh fields and card sources into the cooker, with cache keys, asset versioning, streaming, and budgets per platform. Start from `crates/aether-render/src/asset_cook.rs` and the asset orchestration layer.
- Schedule clipmap updates, atlas capture, probe population, and the two GPU passes in the renderer. Use MirrorDepth and hardware ray queries through the public fallback interface, then composite through existing diffuse and specular paths.
- Add host controls, debug views, and diagnostics after the pass is wired. Host app, MCP schemas, and inventory changes belong with that integration.
- Run moving-light, moving-geometry, and camera-cut captures against the reference. Measure GPU time, memory, leakage, and cross-backend error on the same scenes before setting release targets.
