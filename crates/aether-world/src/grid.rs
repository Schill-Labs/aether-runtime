//! X/Z partition grid and checked integration with the core floating origin.

use aether_core::large_world::OriginRebaser;
use aether_diag::codes::WP_GRID;
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{WorldError, WorldPos};

// Keep integer edges distinct when converting to f64, including the next edge.
const LIMIT: i64 = (1_i64 << 51) - 1;

/// Signed global cell coordinates. Y is up and does not affect membership.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Cell {
    pub x: i64,
    pub z: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    size: f64,
}

impl Grid {
    /// Cell size in metres.
    pub fn new(size: f64) -> Result<Self, WorldError> {
        if !size.is_normal() || size <= 0.0 || !(size * (LIMIT + 1) as f64).is_finite() {
            return Err(WorldError::new(&WP_GRID, "invalid cell size"));
        }
        Ok(Self { size })
    }

    pub fn size(self) -> f64 {
        self.size
    }

    pub fn cell_at(self, position: WorldPos) -> Result<Cell, WorldError> {
        let [x, _, z] = position.0;
        let x = self.index(x);
        let z = self.index(z);
        if !position.is_finite() || !(-LIMIT..=LIMIT).contains(&x) || !(-LIMIT..=LIMIT).contains(&z)
        {
            return Err(WorldError::new(&WP_GRID, "position outside the grid"));
        }
        Ok(Cell { x, z })
    }

    /// Lower and upper X/Z edges. Membership is half-open on each axis.
    pub fn bounds(self, cell: Cell) -> Result<[[f64; 2]; 2], WorldError> {
        if !(-LIMIT..=LIMIT).contains(&cell.x) || !(-LIMIT..=LIMIT).contains(&cell.z) {
            return Err(WorldError::new(&WP_GRID, "cell outside the grid"));
        }
        Ok([
            [cell.x as f64 * self.size, cell.z as f64 * self.size],
            [
                (cell.x + 1) as f64 * self.size,
                (cell.z + 1) as f64 * self.size,
            ],
        ])
    }

    pub(crate) fn index(self, metres: f64) -> i64 {
        let index = (metres / self.size).floor() as i64;
        if !(-LIMIT - 1..=LIMIT + 1).contains(&index) {
            return index;
        }
        // Division can round across an edge for non-power-of-two cell sizes.
        if metres < index as f64 * self.size {
            index - 1
        } else if metres >= (index + 1) as f64 * self.size {
            index + 1
        } else {
            index
        }
    }
}

/// A shift to apply at a frame boundary. Apply `local_delta` to local-space objects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OriginShift {
    pub previous: WorldPos,
    pub current: WorldPos,
    pub local_delta: [f64; 3],
}

/// Checked ground-plane floating origin. Global actor records and cell keys stay fixed.
#[derive(Debug)]
pub struct FloatingOrigin(OriginRebaser);

impl FloatingOrigin {
    pub fn new(threshold: f64, snap: f64) -> Result<Self, WorldError> {
        if !threshold.is_finite()
            || threshold < 16.0
            || !snap.is_finite()
            || snap < 1.0
            || snap > threshold
            || threshold > f64::from(f32::MAX)
        {
            return Err(WorldError::new(
                &WP_GRID,
                "invalid origin threshold or snap",
            ));
        }
        Ok(Self(OriginRebaser::new(threshold, snap)))
    }

    pub fn origin(&self) -> WorldPos {
        self.0.origin_pos()
    }

    pub fn update(&mut self, focus: WorldPos) -> Result<Option<OriginShift>, WorldError> {
        if !focus.is_finite() || focus.0.iter().any(|v| v.abs() > f64::from(f32::MAX)) {
            return Err(WorldError::new(&WP_GRID, "invalid origin focus"));
        }
        let previous = self.origin();
        Ok(self.0.rebase_if_needed(focus).map(|delta| OriginShift {
            previous,
            current: self.origin(),
            local_delta: (-delta).to_array(),
        }))
    }

    pub fn to_local(&self, world: WorldPos) -> Result<[f32; 3], WorldError> {
        let local = self.0.world_to_local(world);
        if !local.is_finite() {
            return Err(WorldError::new(
                &WP_GRID,
                "position cannot be expressed in local f32 space",
            ));
        }
        Ok(local.to_array())
    }

    pub fn to_global(&self, local: [f32; 3]) -> Result<WorldPos, WorldError> {
        let local = Vec3::from_array(local);
        if !local.is_finite() {
            return Err(WorldError::new(&WP_GRID, "local position is not finite"));
        }
        Ok(self.0.local_to_world(local))
    }
}
