//! Deterministic virtual geometry construction and portable reference traversal.

#![forbid(unsafe_code)]

mod build;
mod cull;
mod geometry;
mod index;
mod raster;
mod simplify;
mod stream;

pub use build::{BuildSettings, ClusterDag, ClusterMesh, Mesh};
pub use cull::{CullStats, Culling, Eye, Occlusion, OcclusionQuery, Selection, View};
pub use geometry::{Bounds, Cluster, ClusterId, Group, GroupId, Hierarchy, NormalCone};
pub use raster::{DepthPyramid, Hit, Raster, Sample};
pub use stream::{ClusterView, PackedPage, PackedVertex, PageId, StreamLayout, PAGE_BYTES};

use aether_diag::codes::{CodeInfo, VG_BUILD, VG_MESH};
use std::fmt;

/// Hardware-oriented local index limits.
pub const MAX_CLUSTER_VERTICES: usize = 64;
pub const MAX_CLUSTER_TRIANGLES: usize = 124;

/// Stable diagnostic and instance-specific context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub info: CodeInfo,
    pub detail: String,
}

impl Error {
    fn new(info: CodeInfo, detail: impl Into<String>) -> Self {
        Self {
            info,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.info.code, self.detail)
    }
}

impl std::error::Error for Error {}
