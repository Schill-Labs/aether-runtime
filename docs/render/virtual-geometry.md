# Aether virtual geometry

The [aether-vgeo crate](../../crates/aether-vgeo/src/lib.rs) cooks static indexed meshes into bounded clusters and a persistent LOD hierarchy. It selects visible clusters and requests missing geometry pages from a residency snapshot. The CPU rasterizer and depth pyramid provide a reference for testing the packed geometry and visibility decisions.

## Build and select

1. Pass finite mesh-space positions, triangle indices, and optional per-triangle material IDs to Aether's builder. Duplicate and degenerate triangles fail validation. Keep authored vertex splits in the input. The cooker retains source vertex IDs for renderer-owned attributes such as UVs, normals and tangents.
2. Use the default limits of 64 vertices and 124 triangles per cluster, or lower the limits for a target profile. Set the maximum accumulation of simplification error in mesh units when an asset needs an offline quality cap. Each cluster carries one material ID.
3. Cook the stream index and the pages as separate artifacts. At load time, decode the index and pin every page listed by the root set. Validate each payload against the index before uploading it. Publish a page as resident once its upload has completed. Keep pages referenced by queued draws alive until the GPU has finished with them.
4. Pass the object's mesh-to-clip transform, viewport dimensions, mesh-space eye and pixel tolerance to the selector. The caller can supply a per-material backface policy and an occlusion provider. Feed the requested page IDs to the cache and submit the selected clusters.

~~~rust
use aether_vgeo::{BuildSettings, ClusterDag, Culling, Mesh, StreamLayout};
use aether_vgeo::{Error, Selection, View, PAGE_BYTES};

fn cook(mesh: Mesh<'_>) -> Result<(Vec<u8>, Vec<Vec<u8>>), Error> {
    let (layout, pages) = ClusterDag::build(mesh, BuildSettings::default())?
        .into_pages(PAGE_BYTES)?;
    Ok((layout.encode_index(), pages))
}

fn select(
    layout: &StreamLayout,
    view: &View,
    resident: &[bool],
) -> Result<Selection, Error> {
    layout.select(view, Culling::default(), resident)
}
~~~

## Partitioning and error

Leaf partitioning uses Morton-ordered seeds, manifold edge adjacency and greedy local vertex reuse. A spatial fallback packs nearby disconnected faces from the same material into the remaining vertex and triangle budget. The cooker groups adjacent active representations by their shared-edge counts, simplifies their combined patches and repartitions the result. A successful step reduces triangle count and preserves or reduces cluster count. Multiple coarse clusters can share the same finer set. An atomic group records this many-to-many replacement compactly, with disjoint child groups and a forest of coarse roots.

Simplification ranks endpoint collapses by accumulated plane quadrics. A source must have a closed, consistently oriented vertex link and pass the edge-link and face-orientation tests. Open boundaries, material transitions, coincident authored splits, and vertices shared outside the patch stay fixed. Nonmanifold areas can limit reduction. The cooker can keep an irreducible region at its original detail, including when the error cap is zero.

The error bound tracks the maximum travel of any input vertex mapped onto each surviving endpoint. Barycentric interpolation bounds the motion of every point on a surviving triangle by the maximum motion of its vertices. A removed triangle maps to an edge of a surviving triangle, and each surviving triangle has a source preimage. The patch bound therefore applies in both directions. The stored error is the local bound plus the maximum inherited child error. Positions stay bit-identical where two levels meet because the packed format preserves the original position bits.

## Runtime cuts and visibility

The selector bounds projected displacement using the minimum homogeneous W over the group bounds, the clip row norms and an off-axis term for changes in perspective division. The tolerance is a two-dimensional pixel distance. Nonzero-error groups that intersect a near or far clip plane refine conservatively. When the complete finer set is resident, it replaces the coarse set atomically. A missing child page keeps the current set active, requests the missing pages, and may temporarily exceed the requested pixel tolerance. If the pinned root set is incomplete, the asset reports that it is waiting and emits no clusters.

A median-split BVH over the roots provides a coarse frustum and HZB test. Traversal repeats those tests on descendant group bounds before checking individual selected clusters. Cluster normal cones provide conservative backface rejection for explicitly enabled materials. The perspective test accounts for variation in eye direction over the cluster extent. Use the material policy for matching winding and single-sided geometry.

The clip convention is forward depth with zero at the near plane. HZB queries use a padded, top-left-origin viewport rectangle and a lower bound on the object's depth. The backend should reject only when every texel overlapping the rectangle proves occlusion. Return visible for unavailable or stale data, and use a compatible depth transform for the same view. Bounds that intersect the near plane bypass HZB tests. The CPU reference uses maximum-depth mip levels, includes odd edge rows and columns, and tests every overlapping texel at the selected level.

The reference rasterizer clips against all six homogeneous clip planes and uses fixed-point edge functions with top-left coverage and forward depth. It records the cluster and local triangle at each covered sample. Depth ties use the smaller cluster and triangle ID. It is a two-sided, single-sample visibility reference.

## Binary formats

All fields use little-endian encoding. IDs are zero-based within an asset.

### Geometry page, version 1

A page is at most 64 KiB. Cooked files store pinned root payloads first, followed by finer data in dependency order. Each page can be validated and uploaded independently. All entry and cluster payload addresses are 16-byte aligned relative to the page start.

| Record | Bytes | Fields in storage order |
| --- | ---: | --- |
| Page header | 16 | ASCII magic `AVGP`, version as u32, page ID as u32, entry count as u32 |
| Cluster directory entry | 16 | Cluster ID, page-relative payload offset, payload byte size, zero, all u32 |
| Cluster payload header | 48 | Minimum xyz as f32 plus u32 material, maximum xyz as f32 plus vertex u8 and triangle u8 counts and two zero bytes, cone axis xyz and minimum cosine as f32 |
| Vertex | 16 | Mesh-space xyz as f32, source vertex ID as u32 |
| Triangle | 4 | Three cluster-local u8 indices and one zero byte |

Directory entries precede all payloads. A payload starts with its header, then all vertices, then all triangles, then zero padding to 16 bytes. Four zero cone words disable cone culling. A shader can load each triangle as one u32 and extract its indices by shifts and masks. Positions use lossless floats and attributes remain in the renderer's source-indexed stream.

### Stream index, version 1

| Record | Bytes | Fields in storage order |
| --- | ---: | --- |
| Index header | 32 | ASCII magic `AVGI`, version, cluster count, group count, root count, page count, child ID count, zero, with each numeric field a u32 |
| Cluster table entry | 52 | The 48-byte cluster payload header, then page ID as u32 |
| Group table entry | 48 | First cluster ID, cluster count, child table offset in IDs, child count, all u32, then minimum xyz and maximum xyz as f32 and accumulated error as f64 |
| Root table entry | 4 | Group ID as u32 |
| Child table entry | 4 | Group ID as u32 |
| Page table entry | 36 | Serialized page byte size as u32, then 32-byte SHA-256 digest |

The decoder checks table lengths, cluster coverage and page sizes, child ordering, parent ownership, bounds containment and monotonic errors before rebuilding the root BVH. Use the index from the trusted asset build. The page digests bind payloads to that index.

## Prior art and adopted practice

| Source | Adopted practice |
| --- | --- |
| [Unreal Engine virtualized geometry deep dive, SIGGRAPH 2021](https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf) | Group and repartition simplified clusters, keep shared boundaries fixed, and maintain a valid hierarchy cut during residency changes. |
| [Unity LOD Group manual](https://docs.unity3d.com/6000.0/Documentation/Manual/class-LODGroup.html) | Use viewport-relative detail controls. Aether exposes a pixel error tolerance over the cluster hierarchy. |
| [Frostbite, Optimizing the Graphics Pipeline with Compute, GDC 2016](https://media.gdcvault.com/gdc2016/Presentations/Wihlidal_Graham_OptimizingTheGraphics.pdf) | Pack spatially coherent triangles and use coarse frustum, cone and depth rejection. |
| [Guerrilla, Decima Visibility, GCAP 2017](https://www.guerrilla-games.com/media/News/Files/GCAP2017_DecimaVisibility.pdf#page=58) | Test projected bounds against a conservative depth pyramid at multiple hierarchy levels and share the visibility contract across CPU and GPU implementations. |
| [id Tech 6, DOOM, SIGGRAPH 2016](https://advances.realtimerendering.com/s2016/Siggraph2016_idTech6.pdf#page=10) | Separate visibility feedback from the asynchronous payload pipeline. The cited implementation applies this practice to virtual textures. |
| [Godot mesh LOD](https://docs.godotengine.org/en/stable/tutorials/3d/mesh_lod.html) and [occlusion culling](https://docs.godotengine.org/en/stable/tutorials/3d/occlusion_culling.html) | Cook automatic mesh reduction offline, expose a pixel-based threshold and retain a CPU depth path for verification. |
| [meshoptimizer clusterization and partitioning](https://meshoptimizer.org/v1.html) | Favor local vertex reuse within a bounded cluster and group connected clusters before simplifying. |
| [Garland and Heckbert, Surface Simplification Using Quadric Error Metrics, 1997](https://www.cs.cmu.edu/afs/cs.cmu.edu/user/garland/www/quadrics/index.html) | Rank edge collapses with accumulated plane quadrics. Endpoint travel supplies the conservative geometric bound. |
| [Greene, Kass and Miller, Hierarchical Z-Buffer Visibility, 1993](https://www.cs.princeton.edu/courses/archive/spr01/cs598b/papers/greene93.pdf) | Combine spatial hierarchy traversal with an image-space depth pyramid. |
| [Pineda, A Parallel Algorithm for Polygon Rasterization, 1988](https://people.csail.mit.edu/ericchan/bib/pdf/p17-pineda.pdf) | Use edge equations for deterministic subpixel coverage and depth interpolation. |

## Validation and integration

Run the synthetic CPU suite with `cargo test -p aether-vgeo`. It covers deterministic builds and serialized bytes, original triangle coverage, mixed LOD raster coverage during incremental page arrival, curved patch error, seam retention, occlusion, clipping and invalid mesh, view, page and index data.

Renderer integration owns GPU decode and dispatch, depth-pyramid scheduling, asynchronous fetch and eviction, and the cooker hook. The CPU results characterize geometry and reference raster correctness. Comparative GPU throughput, memory budgets, frame time and temporal LOD transition quality require a renderer integration and representative captures. Material and attribute seams are preserved topologically. The simplifier bounds positional displacement, while shading drift and self-intersections call for separate content validation.

