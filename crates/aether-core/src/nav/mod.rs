//! Grid A*, flow field, polygonal navmesh, LaneBake, path followers — ports of TS `engine/nav`.

pub mod avoidance;
mod bake;
mod flow;
mod follower;
mod grid;
mod mesh;
pub mod recast3d;
pub mod rerecast_polyanya;
pub mod sectors;

pub use bake::{
    lane_bake, path_stretch, simulate_follow, BakeObstacle, DirtyAabb, LaneBakeOpts,
    LaneBakeResult,
};
pub use flow::FlowField;
pub use follower::PathFollower;
pub use grid::{GridNav, NavPoint};
pub use mesh::NavMesh;
pub use recast3d::{
    CompactCell, CompactHeightfield, CompactSpan, DynamicObstacle3D, Heightfield, NavLink3D,
    NavMesh3D, NavPath3D, NavPoly3D, NavTile3D, ObstacleShape3D, OffMeshLink, PathFollower3D,
    RecastConfig, SolidSpan,
};
pub use rerecast_polyanya::{RerecastNavConfig, RerecastNavMesh};
