#![warn(missing_docs)]
//! Pure-Rust, deterministic heightmap terrain and procedural foliage/prop scatter for Aether.
//!
//! Zero GPU requirement: all heightfield storage, sampling, erosion, quadtree CDLOD/geoclipmap
//! selection, render-ready mesh & morph data, collision heightfield queries, auto-splat layering,
//! and tile-seamless scatter placement run purely on the CPU with fixed seeds and reproducible
//! outputs across platforms.

pub mod collision;
pub mod erosion;
pub mod heightmap;
pub mod import;
pub mod lod;
pub mod mesh;
pub mod noise;
pub mod scatter;
pub mod spatial_hash;
pub mod splat;
pub mod validation;
pub mod wind;

pub use collision::{
    CollisionSurface, PhysicsHeightfieldData, SphereContact, TerrainCollider, TerrainRayHit,
};
pub use erosion::{
    erode_hydraulic, erode_thermal, ErosionStats, HydraulicErosionConfig, ThermalErosionConfig,
};
pub use heightmap::{
    CurvatureSample, HeightTile, SampleMode, SurfacePoint, TerrainSpec, TileCoord, TiledHeightmap,
    MAX_TILE_RESOLUTION, MIN_TILE_RESOLUTION,
};
pub use import::{
    export_png16, export_raw16, import_png16, import_raw16, import_u16_grid, Endianness,
};
pub use lod::{
    aabb_distance, CdlodConfig, CdlodSelection, ClipmapConfig, ClipmapRing, ClipmapSelection,
    FrustumPlanes, QuadNode, SelectedPatch, TerrainQuadtree,
};
pub use mesh::{
    build_patch_mesh, build_selection_meshes, SkirtConfig, TerrainMeshBatch, TerrainPatchMesh,
    TerrainVertex,
};
pub use noise::{
    fbm_2d, fnv1a_64, gradient_noise_2d, hash_2d, hash_3d, ridged_multifractal_2d, splitmix64,
    FbmConfig, ProceduralTerrainConfig, RidgedConfig, Rng64,
};
pub use scatter::{
    ExclusionMask, InstanceLod, LayerWeightFilter, PlacementMode, ScatterCategory,
    ScatterGenerator, ScatterInstance, ScatterInstanceGpu, ScatterLodConfig, ScatterRuleSet,
    ScatterTileOutput, SpeciesRule, SCATTER_SCHEMA,
};
pub use spatial_hash::{SpatialEntry, SpatialHashGrid};
pub use splat::{
    quantize_weights_u8, LayerNoiseMod, SplatLayerRule, SplatMap, SplatRuleSet, SplatTile,
    MAX_SPLAT_LAYERS, SPLAT_SCHEMA,
};
pub use validation::{
    validate_scatter_against_splat, validate_scatter_rules, TerrainProjectDoc,
    TERRAIN_CONFIG_SCHEMA,
};
pub use wind::{GpuFoliageWindUniform, JiggleWindParams, SpeciesWindParams};
