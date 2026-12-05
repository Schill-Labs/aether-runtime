//! Collision heightfield query API matching rendered triangle topology.
//!
//! Provides exact barycentric triangle height/normal queries, 2D DDA + Möller–Trumbore raycasting,
//! AABB overlap checks, sphere-vs-heightfield contact queries, and raw heightfield buffer export
//! compatible with external physics engines (such as `ParryPhysicsWorld::add_heightfield`) without
//! taking any physics engine crate as a dependency.

use crate::heightmap::{TileCoord, TiledHeightmap};
use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Exact triangle-consistent collision surface sample at world `(x, z)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollisionSurface {
    /// Exact barycentric height on the quad triangle in meters.
    pub height_m: f32,
    /// Unit geometric triangle normal (Y-up).
    pub normal: [f32; 3],
    /// Triangle slope in degrees (`0.0..=90.0`).
    pub slope_deg: f32,
    /// Tile containing this quad.
    pub tile: TileCoord,
    /// Local quad index `(qx, qz)` inside `tile`.
    pub quad: (u32, u32),
}

/// Ray-vs-heightfield hit record.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainRayHit {
    /// Distance along the normalized ray from `origin` in meters.
    pub distance: f64,
    /// World-space hit position `[x, y, z]`.
    pub point: [f64; 3],
    /// Unit geometric normal of the hit triangle (Y-up).
    pub normal: [f32; 3],
    /// Tile containing the hit triangle.
    pub tile: TileCoord,
}

/// Sphere-vs-terrain contact record.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SphereContact {
    /// World-space contact point on the terrain surface.
    pub point: [f64; 3],
    /// Unit surface normal pointing out of the terrain.
    pub normal: [f32; 3],
    /// Penetration depth in meters (`> 0.0`).
    pub depth: f32,
}

/// Row-major floating-point heightfield payload ready to pass to a physics engine collider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsHeightfieldData {
    /// Tile coordinate.
    pub tile: TileCoord,
    /// Sample rows along Z (`tile_resolution`).
    pub nrows: u32,
    /// Sample columns along X (`tile_resolution`).
    pub ncols: u32,
    /// World-space center `[x, 0.0, z]` of the tile heightfield.
    pub center_xz: [f64; 2],
    /// Horizontal/vertical scale `[tile_size_m, 1.0, tile_size_m]`.
    pub scale: [f32; 3],
    /// Row-major heights in meters (`iz * ncols + ix`).
    pub heights: Vec<f32>,
}

/// Read-only collision query wrapper around a [`TiledHeightmap`].
#[derive(Clone, Copy, Debug)]
pub struct TerrainCollider<'a> {
    heightmap: &'a TiledHeightmap,
}

impl<'a> TerrainCollider<'a> {
    /// Create a collision query handle referencing `heightmap`.
    #[inline]
    pub const fn new(heightmap: &'a TiledHeightmap) -> Self {
        Self { heightmap }
    }

    /// Exact triangle-consistent elevation at world `(x, z)`, or `None` if outside loaded tiles.
    pub fn height_at(&self, x: f64, z: f64) -> Option<f32> {
        self.surface_at(x, z).map(|s| s.height_m)
    }

    /// Exact triangle-consistent surface height and geometric normal at world `(x, z)`.
    pub fn surface_at(&self, x: f64, z: f64) -> Option<CollisionSurface> {
        let hm = self.heightmap;
        if !hm.contains_world_xz(x, z) {
            return None;
        }
        let spec = hm.spec;
        let q = i64::from(spec.quads_per_tile());
        let cell = f64::from(spec.cell_size_m());
        let gx_f = (x - spec.world_origin_xz[0]) / cell;
        let gz_f = (z - spec.world_origin_xz[1]) / cell;
        let mut gx = gx_f.floor() as i64;
        let mut gz = gz_f.floor() as i64;
        let mut fx = (gx_f - gx as f64) as f32;
        let mut fz = (gz_f - gz as f64) as f32;

        // If queried right on an outer positive tile edge, step back into the adjacent quad.
        let mut tile = TileCoord::new(gx.div_euclid(q) as i32, gz.div_euclid(q) as i32);
        if !hm.tiles.contains_key(&tile) {
            if gx.rem_euclid(q) == 0 && hm.tiles.contains_key(&TileCoord::new(tile.x - 1, tile.z)) {
                gx -= 1;
                fx = 1.0;
                tile.x -= 1;
            }
            if gz.rem_euclid(q) == 0 && hm.tiles.contains_key(&TileCoord::new(tile.x, tile.z - 1)) {
                gz -= 1;
                fz = 1.0;
                tile.z -= 1;
            }
        }
        let tile_ref = hm.tiles.get(&tile)?;
        let qx = gx.rem_euclid(q) as u32;
        let qz = gz.rem_euclid(q) as u32;

        let h00 = spec.u16_to_height(tile_ref.get_u16(qx, qz));
        let h10 = spec.u16_to_height(tile_ref.get_u16(qx + 1, qz));
        let h01 = spec.u16_to_height(tile_ref.get_u16(qx, qz + 1));
        let h11 = spec.u16_to_height(tile_ref.get_u16(qx + 1, qz + 1));
        let cs = spec.cell_size_m();

        // Diagonal split (v00 - v11) matching mesh.rs!
        let (height_m, normal) = if fx <= fz {
            // Lower-left triangle: v00=(0,h00,0), v01=(0,h01,cs), v11=(cs,h11,cs).
            let h = h00 + (h01 - h00) * fz + (h11 - h01) * fx;
            let e1 = Vec3::new(0.0, h01 - h00, cs);
            let e2 = Vec3::new(cs, h11 - h00, cs);
            (h, e1.cross(e2).normalize_or(Vec3::Y))
        } else {
            // Upper-right triangle: v00=(0,h00,0), v11=(cs,h11,cs), v10=(cs,h10,0).
            let h = h00 + (h10 - h00) * fx + (h11 - h10) * fz;
            let e1 = Vec3::new(cs, h11 - h00, cs);
            let e2 = Vec3::new(cs, h10 - h00, 0.0);
            (h, e1.cross(e2).normalize_or(Vec3::Y))
        };

        let slope_deg = normal.y.clamp(-1.0, 1.0).acos().to_degrees();
        Some(CollisionSurface {
            height_m,
            normal: normal.to_array(),
            slope_deg,
            tile,
            quad: (qx, qz),
        })
    }

    /// Cast a ray from `origin` along `dir` up to `max_distance` meters and return the nearest hit.
    ///
    /// Traverses heightfield quads in exact 2D DDA order and intersects each quad's two triangles
    /// using double-precision Möller–Trumbore.
    pub fn raycast(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_distance: f64,
    ) -> Option<TerrainRayHit> {
        if !max_distance.is_finite() || max_distance <= 0.0 {
            return None;
        }
        let d_raw = DVec3::from_array(dir);
        let len = d_raw.length();
        if !len.is_finite() || len <= 1e-12 {
            return None;
        }
        let d = d_raw / len;
        let o = DVec3::from_array(origin);

        let hm = self.heightmap;
        let (min_xz, max_xz) = hm.world_bounds_xz()?;
        let world_min = DVec3::new(min_xz[0], f64::from(hm.spec.min_height_m) - 1.0, min_xz[1]);
        let world_max = DVec3::new(max_xz[0], f64::from(hm.spec.max_height_m) + 1.0, max_xz[1]);

        let (t_min, t_max) = ray_aabb_interval(o, d, world_min, world_max)?;
        let t_start = t_min.max(0.0);
        let t_end = t_max.min(max_distance);
        if t_start > t_end {
            return None;
        }

        // Fast exact path for purely vertical rays.
        if d.x.abs() < 1e-12 && d.z.abs() < 1e-12 {
            let surf = self.surface_at(o.x, o.z)?;
            let ty = (f64::from(surf.height_m) - o.y) / d.y;
            if ty >= 0.0 && ty <= max_distance {
                return Some(TerrainRayHit {
                    distance: ty,
                    point: [o.x, f64::from(surf.height_m), o.z],
                    normal: surf.normal,
                    tile: surf.tile,
                });
            }
            return None;
        }

        // 2D Amanatides-Woo DDA across finest heightfield quads.
        let cell = f64::from(hm.spec.cell_size_m());
        let ox = hm.spec.world_origin_xz[0];
        let oz = hm.spec.world_origin_xz[1];
        let (min_c, max_c) = hm.tile_bounds()?;
        let q = i64::from(hm.spec.quads_per_tile());
        let min_gx = i64::from(min_c.x) * q;
        let max_gx = (i64::from(max_c.x) + 1) * q - 1;
        let min_gz = i64::from(min_c.z) * q;
        let max_gz = (i64::from(max_c.z) + 1) * q - 1;

        let p_entry = o + d * t_start;
        let mut gx = ((p_entry.x - ox) / cell).floor() as i64;
        let mut gz = ((p_entry.z - oz) / cell).floor() as i64;
        gx = gx.clamp(min_gx, max_gx);
        gz = gz.clamp(min_gz, max_gz);

        let step_x: i64 = if d.x > 0.0 {
            1
        } else if d.x < 0.0 {
            -1
        } else {
            0
        };
        let step_z: i64 = if d.z > 0.0 {
            1
        } else if d.z < 0.0 {
            -1
        } else {
            0
        };

        let t_delta_x = if d.x.abs() > 1e-12 {
            (cell / d.x).abs()
        } else {
            f64::INFINITY
        };
        let t_delta_z = if d.z.abs() > 1e-12 {
            (cell / d.z).abs()
        } else {
            f64::INFINITY
        };

        let mut t_max_x = if step_x > 0 {
            let next_x = ox + (gx + 1) as f64 * cell;
            (next_x - o.x) / d.x
        } else if step_x < 0 {
            let next_x = ox + gx as f64 * cell;
            (next_x - o.x) / d.x
        } else {
            f64::INFINITY
        };
        let mut t_max_z = if step_z > 0 {
            let next_z = oz + (gz + 1) as f64 * cell;
            (next_z - o.z) / d.z
        } else if step_z < 0 {
            let next_z = oz + gz as f64 * cell;
            (next_z - o.z) / d.z
        } else {
            f64::INFINITY
        };

        let max_steps = ((max_gx - min_gx + 1) + (max_gz - min_gz + 1) + 4) as usize;
        let mut best_hit: Option<TerrainRayHit> = None;

        for _ in 0..max_steps {
            if gx < min_gx || gx > max_gx || gz < min_gz || gz > max_gz {
                break;
            }
            let tile_coord = TileCoord::new(gx.div_euclid(q) as i32, gz.div_euclid(q) as i32);
            if let Some(tile) = hm.tiles.get(&tile_coord) {
                let qx = gx.rem_euclid(q) as u32;
                let qz = gz.rem_euclid(q) as u32;
                let h00 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx, qz)));
                let h10 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx + 1, qz)));
                let h01 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx, qz + 1)));
                let h11 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx + 1, qz + 1)));

                let x0 = ox + gx as f64 * cell;
                let z0 = oz + gz as f64 * cell;
                let v00 = DVec3::new(x0, h00, z0);
                let v10 = DVec3::new(x0 + cell, h10, z0);
                let v01 = DVec3::new(x0, h01, z0 + cell);
                let v11 = DVec3::new(x0 + cell, h11, z0 + cell);

                for (a, b, c) in [(v00, v01, v11), (v00, v11, v10)] {
                    if let Some(t) = ray_triangle_intersect(o, d, a, b, c) {
                        if t >= 0.0 && t <= t_end {
                            let is_closer = best_hit.is_none_or(|prev| t < prev.distance);
                            if is_closer {
                                let n = (b - a).cross(c - a).normalize_or(DVec3::Y);
                                let hit_p = o + d * t;
                                best_hit = Some(TerrainRayHit {
                                    distance: t,
                                    point: hit_p.to_array(),
                                    normal: [n.x as f32, n.y as f32, n.z as f32],
                                    tile: tile_coord,
                                });
                            }
                        }
                    }
                }
            }

            let next_t = t_max_x.min(t_max_z);
            if let Some(hit) = best_hit {
                if hit.distance <= next_t + 1e-6 {
                    return Some(hit);
                }
            }
            if next_t > t_end {
                break;
            }
            if t_max_x < t_max_z {
                gx += step_x;
                t_max_x += t_delta_x;
            } else {
                gz += step_z;
                t_max_z += t_delta_z;
            }
        }

        best_hit
    }

    /// Test whether an axis-aligned box `[min, max]` overlaps or dips beneath the terrain surface.
    pub fn aabb_overlaps_terrain(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        let hm = self.heightmap;
        let Some((wmin, wmax)) = hm.world_bounds_xz() else {
            return false;
        };
        if max[0] < wmin[0] || min[0] > wmax[0] || max[2] < wmin[1] || min[2] > wmax[1] {
            return false;
        }
        let cell = f64::from(hm.spec.cell_size_m());
        let ox = hm.spec.world_origin_xz[0];
        let oz = hm.spec.world_origin_xz[1];
        let gx0 = ((min[0].max(wmin[0]) - ox) / cell).floor() as i64;
        let gx1 = ((max[0].min(wmax[0]) - ox) / cell).ceil() as i64;
        let gz0 = ((min[2].max(wmin[1]) - oz) / cell).floor() as i64;
        let gz1 = ((max[2].min(wmax[1]) - oz) / cell).ceil() as i64;

        for gz in gz0..=gz1 {
            for gx in gx0..=gx1 {
                if let Some(raw) = hm.sample_u16_global(gx, gz) {
                    let h = f64::from(hm.spec.u16_to_height(raw));
                    if h >= min[1] {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Compute the deepest contact between a sphere `(center, radius)` and nearby terrain triangles.
    pub fn sphere_contact(&self, center: [f64; 3], radius: f32) -> Option<SphereContact> {
        if !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let r = f64::from(radius);
        let c = DVec3::from_array(center);
        let hm = self.heightmap;
        let cell = f64::from(hm.spec.cell_size_m());
        let ox = hm.spec.world_origin_xz[0];
        let oz = hm.spec.world_origin_xz[1];
        let q = i64::from(hm.spec.quads_per_tile());

        let gx0 = ((c.x - r - ox) / cell).floor() as i64;
        let gx1 = ((c.x + r - ox) / cell).floor() as i64;
        let gz0 = ((c.z - r - oz) / cell).floor() as i64;
        let gz1 = ((c.z + r - oz) / cell).floor() as i64;

        let mut deepest: Option<SphereContact> = None;
        for gz in gz0..=gz1 {
            for gx in gx0..=gx1 {
                let tc = TileCoord::new(gx.div_euclid(q) as i32, gz.div_euclid(q) as i32);
                let Some(tile) = hm.tiles.get(&tc) else {
                    continue;
                };
                let qx = gx.rem_euclid(q) as u32;
                let qz = gz.rem_euclid(q) as u32;
                let h00 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx, qz)));
                let h10 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx + 1, qz)));
                let h01 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx, qz + 1)));
                let h11 = f64::from(hm.spec.u16_to_height(tile.get_u16(qx + 1, qz + 1)));

                let x0 = ox + gx as f64 * cell;
                let z0 = oz + gz as f64 * cell;
                let v00 = DVec3::new(x0, h00, z0);
                let v10 = DVec3::new(x0 + cell, h10, z0);
                let v01 = DVec3::new(x0, h01, z0 + cell);
                let v11 = DVec3::new(x0 + cell, h11, z0 + cell);

                for (a, b, tri_c) in [(v00, v01, v11), (v00, v11, v10)] {
                    let closest = closest_point_on_triangle(c, a, b, tri_c);
                    let delta = c - closest;
                    let dist = delta.length();
                    if dist < r {
                        let depth = (r - dist) as f32;
                        let better = deepest.is_none_or(|prev| depth > prev.depth);
                        if better {
                            let n = if dist > 1e-8 {
                                delta / dist
                            } else {
                                (b - a).cross(tri_c - a).normalize_or(DVec3::Y)
                            };
                            deepest = Some(SphereContact {
                                point: closest.to_array(),
                                normal: [n.x as f32, n.y as f32, n.z as f32],
                                depth,
                            });
                        }
                    }
                }
            }
        }
        deepest
    }

    /// Export one tile's heights as a row-major `f32` collider payload ready for physics engines.
    pub fn extract_physics_heightfield(
        &self,
        tile_coord: TileCoord,
    ) -> Option<PhysicsHeightfieldData> {
        let tile = self.heightmap.tiles.get(&tile_coord)?;
        let spec = self.heightmap.spec;
        let origin = spec.tile_origin_xz(tile_coord);
        let half = f64::from(spec.tile_size_m) * 0.5;
        let heights: Vec<f32> = tile
            .heights
            .iter()
            .map(|&raw| spec.u16_to_height(raw))
            .collect();
        Some(PhysicsHeightfieldData {
            tile: tile_coord,
            nrows: tile.resolution,
            ncols: tile.resolution,
            center_xz: [origin[0] + half, origin[1] + half],
            scale: [spec.tile_size_m, 1.0, spec.tile_size_m],
            heights,
        })
    }
}

fn ray_aabb_interval(o: DVec3, d: DVec3, min: DVec3, max: DVec3) -> Option<(f64, f64)> {
    let mut tmin = f64::NEG_INFINITY;
    let mut tmax = f64::INFINITY;
    for i in 0..3 {
        if d[i].abs() < 1e-12 {
            if o[i] < min[i] || o[i] > max[i] {
                return None;
            }
        } else {
            let inv = 1.0 / d[i];
            let mut t1 = (min[i] - o[i]) * inv;
            let mut t2 = (max[i] - o[i]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some((tmin, tmax))
}

/// Möller–Trumbore ray-triangle intersection (returns ray distance `t >= 0` on hit).
fn ray_triangle_intersect(o: DVec3, d: DVec3, v0: DVec3, v1: DVec3, v2: DVec3) -> Option<f64> {
    const EPS: f64 = 1e-10;
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let h = d.cross(e2);
    let a = e1.dot(h);
    if a.abs() < EPS {
        return None;
    }
    let f = 1.0 / a;
    let s = o - v0;
    let u = f * s.dot(h);
    if !(-1e-9..=1.0 + 1e-9).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * d.dot(q);
    if v < -1e-9 || u + v > 1.0 + 1e-9 {
        return None;
    }
    let t = f * e2.dot(q);
    if t >= 0.0 {
        Some(t)
    } else {
        None
    }
}

/// Ericson (Real-Time Collision Detection) closest point on triangle `(a, b, c)` to `p`.
fn closest_point_on_triangle(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> DVec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}
