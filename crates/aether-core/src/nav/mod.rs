//! Grid A*, flow field, polygonal navmesh, LaneBake, path followers — ports of TS `engine/nav`.

mod bake;
mod flow;
mod follower;
mod grid;
mod mesh;

pub use bake::{
    lane_bake, path_stretch, simulate_follow, BakeObstacle, DirtyAabb, LaneBakeOpts,
    LaneBakeResult,
};
pub use flow::FlowField;
pub use follower::PathFollower;
pub use grid::{GridNav, NavPoint};
pub use mesh::NavMesh;
