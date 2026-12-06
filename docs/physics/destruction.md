# Destruction

`aether-fracture` cooks attributed closed meshes into a geometry collection. At runtime, each instance turns strain into broken bonds and rigid islands, then tracks debris sleep and expiry on fixed ticks. The engine adapter owns collision shapes, body transforms, solver integration and rendering.

## Authoring

Use mesh-local coordinates, welded position indices and outward triangle winding. UVs are stored per corner, so UV seams can share a position index. The input can contain concave solids, separate components, through-holes and inward-wound cavity shells. Cavity shells are assigned to the smallest enclosing outward shell. Shells must be nonintersecting and triangles must be nondegenerate. The topology checks catch open edges, inconsistent winding and vertex fans that do not form a single ring. Global self-intersection and overlapping-shell checks belong in mesh import.

- `Pattern::Planes` applies each ordered plane to every piece so far, emitting the negative side first. A tangent or duplicate plane leaves the piece intact.
- `Pattern::Voronoi` intersects the source with the Euclidean bisector half-spaces for each site in input order. Sites may lie outside the mesh. Empty cells are omitted, and disconnected material components get distinct piece IDs.
- Cut edges share generated position indices. New section loops are capped with constrained Delaunay triangulation. A parity walk across the section constraints preserves holes and multiple material regions. Existing materials and UVs carry through the cut with linearly interpolated UVs on split edges. Both sides of a cut use the supplied interior material and a common planar UV frame.
- Bond area is measured by intersecting triangles from opposing sides of the same cut. The area calculation handles different triangulations on the two sides and ignores line and point contacts. Thresholds start at `area × strength` and can be overridden per bond.

```rust
use aether_fracture::{CutPlane, Error, FractureAsset, Interior, Mesh, Pattern};

fn cook_panel(mesh: &Mesh, interior_material: u32) -> Result<Vec<u8>, Error> {
    let planes = [CutPlane {
        point: [0.0, 0.5, 0.0],
        normal: [0.0, 1.0, 0.0],
    }];
    let asset = FractureAsset::cook(
        mesh,
        Pattern::Planes(&planes),
        Interior { material: interior_material, uv_per_unit: 2.0 },
        100.0,
    )?;
    asset.to_bytes()
}
```

`fracture_mesh` returns only the surfaces. For a runtime asset, `FractureAsset::cook` creates one root cluster by default. Use `set_hierarchy` to group pieces. Group authors can use `piece_volume`, rest positions and the measured bonds to choose clusters and thresholds.

## Runtime

Create a `Destruction` instance from a validated asset. Each initially connected component can be installed as a rigid body. Island IDs are the smallest piece ID in the component.

1. Convert solver impulses or scripted damage to nonnegative strain in the same units as the asset thresholds. `Strain::Bond` targets one bond. `Strain::Cluster` applies the supplied amount to each bond whose endpoints lie in distinct immediate children of that cluster. The lowest common ancestor owns each bond. Child-level bonds retain their own strain and thresholds.
2. Submit a batch with `apply_strain`. Strain accumulates and each bond breaks once it reaches its threshold. A broken bond may leave an island connected by another path. Each split lists the previous island and all replacements. One replacement retains the previous ID. Replace the body as a whole, transferring its transform and velocities to the new islands using their solver-side centers of mass. Use `broken_bonds` and piece materials to drive fracture effects.
3. Call `advance` once per fixed tick with live island linear and angular speeds. Replacements from a split enter the debris lifecycle awake. Quiet samples must be consecutive before sleep. Missing samples reset an awake island's quiet count and preserve an asleep island's state. Motion above either threshold wakes debris. Optional age and sleep limits emit `Removed` and retire that island permanently. The sleep transition counts as the first asleep tick. Further splits inherit age and start awake.

The default policy uses 30 quiet ticks at speeds at or below 0.05 mesh units/s and 0.1 rad/s, with both removal limits disabled. The caller sets the tick rate. Initial islands stay outside the debris lifecycle until a split.

## Asset format and limits

The UTF-8 JSON schema is `aether.fracture.v1`. Store the bytes returned by `to_bytes` and load them with `from_bytes`.

| Field | Stored data |
| --- | --- |
| `schema` | Version identifier |
| `pieces` | Array of mesh-local positions and indexed triangles with corner UVs, material IDs and an interior flag |
| `hierarchy` | Cluster parent array, with `null` for root zero, and one cluster ID per piece |
| `bonds` | Unique ascending piece pairs sorted lexicographically, plus shared area and threshold |
| `debris` | Linear and angular sleep speeds, quiet ticks and optional removal durations |

Piece, cluster and bond IDs are zero-based array indices. Cluster parents precede their children and a cluster can have at most 64 ancestors. Rest assets contain policy and geometry. A live instance holds accumulated strain, broken bonds, current islands and debris timers in memory.

Cooking accepts up to 256 planes or sites, 4,096 pieces, 1,000,000 output triangles and 65,536 bonds. The serialized asset is capped at 64 MiB. Authoring also caps triangle visits, seam comparisons and cavity containment work. Planar cuts use a distance tolerance of `1e-10 × source extent`. Bond area must exceed `1e-10 × source extent²`. Features near the tolerance may produce a cut error. Authoring verifies watertight indexed topology and signed volume conservation to a relative tolerance of `1e-7`.

Identical ordered input and strain batches on the same build and target produce identical output. Cross-platform bitwise identity, self-intersection repair, contact-to-strain calibration and end-to-end scene performance remain unverified. Cook and load off the simulation thread. The CPU tests use synthetic meshes and fixed seeds.

```text
cargo fmt -p aether-fracture -p aether-diag -- --check
cargo clippy -p aether-fracture --all-targets -- -D warnings
cargo test -p aether-fracture
```

## Production practice and prior art

- **Unreal Chaos** exposes Voronoi and planar fracture, geometry collections, cluster authoring and strain. Aether adopts explicit cut recipes, a hierarchy and targeted strain. [Epic's fracture guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/fracturing-geometry-collections-user-guide), [Epic's GDC 2025 destruction talk](https://www.youtube.com/watch?v=wPgd1J1Tf70)
- **Unity** workflows can prefracture in Houdini and bring material slots into the engine with the authored pieces. Aether stores its interior material alongside the preserved exterior slots in the cooked asset. [SideFX's Unity rigid-body fracture workflow](https://www.sidefx.com/tutorials/houdini-unity-rigid-body-fracturing-pipeline/)
- **Frostbite** emits material-aware effects from debris activation and budgets part destruction and debris separately in multiplayer. Aether exposes ordered break and lifecycle events so a host can route effects and apply its own budgets. [EA's Battlefield 6 destruction breakdown](https://www.ea.com/en-ca/playtesting/news/how-battlefield-6-redefined-destruction)
- **Decima** games expose individually removable components with gameplay meaning, such as armor or weapons on Horizon's machines. Aether exposes authored cluster IDs and individual bond thresholds for localized damage. The public examples describe gameplay behavior. [PlayStation's Horizon Zero Dawn hands-on](https://blog.playstation.com/2017/01/30/hands-on-horizon-zero-dawn/), [Guerrilla's Horizon combat overview](https://blog.playstation.com/2021/12/06/horizon-forbidden-west-outsmart-your-enemies/)
- **id Tech 4** gives dropped brittle shards a finite lifetime in Doom 3. Aether's opt-in maximum debris age follows the same lifecycle principle. [Doom 3 brittle fracture source](https://github.com/id-Software/DOOM-3/blob/master/neo/game/BrittleFracture.cpp)
- **Godot** exposes rigid-body sleep and wake transitions separately from geometry. Aether exposes explicit events that a physics adapter can apply on the fixed step. [Godot RigidBody3D reference](https://docs.godotengine.org/en/stable/classes/class_rigidbody3d.html)
- **Published work and middleware** use precomputation to move geometry work out of impact handling and connected components to identify detached rigid pieces. Aether cooks the surface partition ahead of time and extracts islands from surviving bonds. [Sellán et al., Breaking Good](https://arxiv.org/abs/2111.05249), [Müller et al., Real Time Dynamic Fracture](https://matthias-research.github.io/pages/publications/fractureSG2013.pdf), [NVIDIA Blast support graph](https://docs.omniverse.nvidia.com/kit/docs/blast-sdk/latest/docs/api/introduction.html)

## Follow-ups for the lead

Wire the byte format into the existing asset cook and loading paths. Map `Split` and `DebrisEvent` to the public solver API from `gap/chaos` when that work lands, and register authoring and verification tools through the host's schema and inventory. Then measure representative scenes with the integrated solver, renderer and asset pipeline.
