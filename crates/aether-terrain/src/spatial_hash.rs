//! Deterministic 2D XZ spatial hash grid for fast scatter conflict checks and runtime queries.
//!
//! Uses a `BTreeMap` cell directory so bucket iteration and query tie-breaking are completely
//! deterministic across runs and platforms.

use std::collections::BTreeMap;

/// One entry stored in a [`SpatialHashGrid`].
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialEntry<T> {
    /// World X coordinate in meters.
    pub x: f64,
    /// World Z coordinate in meters.
    pub z: f64,
    /// Stored payload.
    pub item: T,
}

/// Deterministic 2D XZ spatial hash grid supporting radius, AABB, and nearest-neighbor queries.
#[derive(Clone, Debug)]
pub struct SpatialHashGrid<T> {
    cell_size: f64,
    inv_cell_size: f64,
    entries: Vec<SpatialEntry<T>>,
    buckets: BTreeMap<(i64, i64), Vec<usize>>,
}

impl<T> SpatialHashGrid<T> {
    /// Construct an empty grid with bucket spacing `cell_size_m` (clamped `>= 1e-3`).
    pub fn new(cell_size_m: f64) -> Self {
        let cell_size = if cell_size_m.is_finite() && cell_size_m >= 1e-3 {
            cell_size_m
        } else {
            1.0
        };
        Self {
            cell_size,
            inv_cell_size: 1.0 / cell_size,
            entries: Vec::new(),
            buckets: BTreeMap::new(),
        }
    }

    /// Bucket edge length in meters.
    #[inline]
    pub const fn cell_size(&self) -> f64 {
        self.cell_size
    }

    /// Total number of inserted items.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no items have been inserted.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of non-empty spatial cells.
    #[inline]
    pub fn cell_count(&self) -> usize {
        self.buckets.len()
    }

    /// All inserted entries in insertion order.
    #[inline]
    pub fn entries(&self) -> &[SpatialEntry<T>] {
        &self.entries
    }

    #[inline]
    fn cell_coord(&self, x: f64, z: f64) -> (i64, i64) {
        (
            (x * self.inv_cell_size).floor() as i64,
            (z * self.inv_cell_size).floor() as i64,
        )
    }

    /// Insert `item` at world `(x, z)` and return its stable index.
    pub fn insert(&mut self, x: f64, z: f64, item: T) -> usize {
        let idx = self.entries.len();
        self.entries.push(SpatialEntry { x, z, item });
        let key = self.cell_coord(x, z);
        self.buckets.entry(key).or_default().push(idx);
        idx
    }

    /// Return `true` if any stored entry lies strictly closer than `radius` meters to `(x, z)`.
    pub fn has_neighbor_within(&self, x: f64, z: f64, radius: f64) -> bool {
        if !radius.is_finite() || radius <= 0.0 || self.entries.is_empty() {
            return false;
        }
        let r2 = radius * radius;
        let min_cx = ((x - radius) * self.inv_cell_size).floor() as i64;
        let max_cx = ((x + radius) * self.inv_cell_size).floor() as i64;
        let min_cz = ((z - radius) * self.inv_cell_size).floor() as i64;
        let max_cz = ((z + radius) * self.inv_cell_size).floor() as i64;

        for cz in min_cz..=max_cz {
            for cx in min_cx..=max_cx {
                let Some(bucket) = self.buckets.get(&(cx, cz)) else {
                    continue;
                };
                for &idx in bucket {
                    let e = &self.entries[idx];
                    let dx = e.x - x;
                    let dz = e.z - z;
                    if dx * dx + dz * dz < r2 {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Query all entries within inclusive `radius` meters of `(x, z)`, sorted by `(distance, index)`.
    pub fn query_radius(&self, x: f64, z: f64, radius: f64) -> Vec<(usize, &T, f64)> {
        if !radius.is_finite() || radius < 0.0 || self.entries.is_empty() {
            return Vec::new();
        }
        let r2 = radius * radius;
        let min_cx = ((x - radius) * self.inv_cell_size).floor() as i64;
        let max_cx = ((x + radius) * self.inv_cell_size).floor() as i64;
        let min_cz = ((z - radius) * self.inv_cell_size).floor() as i64;
        let max_cz = ((z + radius) * self.inv_cell_size).floor() as i64;

        let mut hits = Vec::new();
        for cz in min_cz..=max_cz {
            for cx in min_cx..=max_cx {
                let Some(bucket) = self.buckets.get(&(cx, cz)) else {
                    continue;
                };
                for &idx in bucket {
                    let e = &self.entries[idx];
                    let dx = e.x - x;
                    let dz = e.z - z;
                    let d2 = dx * dx + dz * dz;
                    if d2 <= r2 {
                        hits.push((idx, &e.item, d2.sqrt()));
                    }
                }
            }
        }
        hits.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
        hits
    }

    /// Query all entries inside inclusive XZ rectangle `[min_xz, max_xz]`, sorted by index.
    pub fn query_aabb(&self, min_xz: [f64; 2], max_xz: [f64; 2]) -> Vec<(usize, &T)> {
        if min_xz[0] > max_xz[0] || min_xz[1] > max_xz[1] || self.entries.is_empty() {
            return Vec::new();
        }
        let min_cx = (min_xz[0] * self.inv_cell_size).floor() as i64;
        let max_cx = (max_xz[0] * self.inv_cell_size).floor() as i64;
        let min_cz = (min_xz[1] * self.inv_cell_size).floor() as i64;
        let max_cz = (max_xz[1] * self.inv_cell_size).floor() as i64;

        let mut hits = Vec::new();
        for cz in min_cz..=max_cz {
            for cx in min_cx..=max_cx {
                let Some(bucket) = self.buckets.get(&(cx, cz)) else {
                    continue;
                };
                for &idx in bucket {
                    let e = &self.entries[idx];
                    if e.x >= min_xz[0]
                        && e.x <= max_xz[0]
                        && e.z >= min_xz[1]
                        && e.z <= max_xz[1]
                    {
                        hits.push((idx, &e.item));
                    }
                }
            }
        }
        hits.sort_by_key(|h| h.0);
        hits
    }

    /// Return the nearest entry within `max_radius` meters of `(x, z)`.
    pub fn nearest(&self, x: f64, z: f64, max_radius: f64) -> Option<(usize, &T, f64)> {
        self.query_radius(x, z, max_radius).into_iter().next()
    }
}
