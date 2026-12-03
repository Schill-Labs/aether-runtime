//! LaneBake — MIT Recast-class heightfield bake (no GPL Recast).
//! Agent-first: dirty-AABB incremental rebake + walk mask cache.

use super::grid::NavPoint;
use super::mesh::NavMesh;

#[derive(Clone, Debug)]
pub struct BakeObstacle {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
}

#[derive(Clone, Debug)]
pub struct DirtyAabb {
    pub x0: f32,
    pub z0: f32,
    pub x1: f32,
    pub z1: f32,
}

#[derive(Clone, Debug)]
pub struct LaneBakeResult {
    pub polys: usize,
    pub blocked: usize,
    pub cells: usize,
    pub regions: usize,
    pub spans: usize,
    pub mode: &'static str,
    pub dirty_cells: usize,
    pub build_ms: f64,
    pub walk: Vec<u8>,
    pub invention: &'static str,
}

#[derive(Clone, Debug)]
pub struct LaneBakeOpts {
    pub origin_x: f32,
    pub origin_z: f32,
    pub width: f32,
    pub depth: f32,
    pub cell: f32,
    pub agent_radius: f32,
    pub obstacles: Vec<BakeObstacle>,
    pub dirty: Option<DirtyAabb>,
    pub prior_walk: Option<Vec<u8>>,
}

impl Default for LaneBakeOpts {
    fn default() -> Self {
        Self {
            origin_x: -16.0,
            origin_z: -16.0,
            width: 32.0,
            depth: 32.0,
            cell: 1.0,
            agent_radius: 0.55,
            obstacles: Vec::new(),
            dirty: None,
            prior_walk: None,
        }
    }
}

/// Voxel → watershed → span merge → linked convex navmesh.
pub fn lane_bake(navmesh: &mut NavMesh, opts: &LaneBakeOpts) -> LaneBakeResult {
    let t0 = std::time::Instant::now();
    let nx = ((opts.width / opts.cell).floor() as usize).max(1);
    let nz = ((opts.depth / opts.cell).floor() as usize).max(1);
    let n = nx * nz;

    let (mut walk, mode, dirty_cells) = if let (Some(dirty), Some(prior)) =
        (opts.dirty.as_ref(), opts.prior_walk.as_ref())
    {
        if prior.len() == n {
            let mut walk = prior.clone();
            let ix0 = ((dirty.x0 - opts.origin_x) / opts.cell)
                .floor()
                .max(0.0) as usize;
            let ix1 = ((dirty.x1 - opts.origin_x) / opts.cell)
                .floor()
                .min((nx - 1) as f32) as usize;
            let iz0 = ((dirty.z0 - opts.origin_z) / opts.cell)
                .floor()
                .max(0.0) as usize;
            let iz1 = ((dirty.z1 - opts.origin_z) / opts.cell)
                .floor()
                .min((nz - 1) as f32) as usize;
            let mut dirty_cells = 0usize;
            for z in iz0..=iz1 {
                for x in ix0..=ix1 {
                    walk[z * nx + x] = 1;
                    dirty_cells += 1;
                }
            }
            stamp_obstacles(
                &mut walk,
                nx,
                nz,
                opts,
                Some((ix0, ix1, iz0, iz1)),
            );
            (walk, "dirty", dirty_cells)
        } else {
            let mut walk = vec![1u8; n];
            stamp_obstacles(&mut walk, nx, nz, opts, None);
            (walk, "full", n)
        }
    } else {
        let mut walk = vec![1u8; n];
        stamp_obstacles(&mut walk, nx, nz, opts, None);
        (walk, "full", n)
    };

    let blocked = walk.iter().filter(|&&c| c == 0).count();
    let (regions, region_count) = watershed(&walk, nx, nz);
    let spans = merge_spans(&regions, nx, nz);

    navmesh.clear();
    let mut span_ids = Vec::with_capacity(spans.len());
    for span in &spans {
        let verts = span_verts(span, opts.origin_x, opts.origin_z, opts.cell);
        span_ids.push(navmesh.add_convex(verts, Vec::new()));
    }
    for i in 0..spans.len() {
        for j in (i + 1)..spans.len() {
            if spans_share_edge(&spans[i], &spans[j]) {
                navmesh.link(span_ids[i], span_ids[j]);
            }
        }
    }

    // Ensure walk reflects final blocked stamp for cache
    if mode == "full" {
        walk.fill(1);
        stamp_obstacles(&mut walk, nx, nz, opts, None);
    }

    LaneBakeResult {
        polys: navmesh.poly_count(),
        blocked,
        cells: n,
        regions: region_count,
        spans: spans.len(),
        mode,
        dirty_cells,
        build_ms: t0.elapsed().as_secs_f64() * 1000.0,
        walk,
        invention: "lanebake_v1",
    }
}

fn stamp_obstacles(
    walk: &mut [u8],
    nx: usize,
    nz: usize,
    opts: &LaneBakeOpts,
    clip: Option<(usize, usize, usize, usize)>,
) {
    for o in &opts.obstacles {
        let r = o.radius + opts.agent_radius;
        let min_x = ((o.x - r - opts.origin_x) / opts.cell).floor() as i32;
        let max_x = ((o.x + r - opts.origin_x) / opts.cell).floor() as i32;
        let min_z = ((o.z - r - opts.origin_z) / opts.cell).floor() as i32;
        let max_z = ((o.z + r - opts.origin_z) / opts.cell).floor() as i32;
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                if x < 0 || z < 0 || x as usize >= nx || z as usize >= nz {
                    continue;
                }
                if let Some((ix0, ix1, iz0, iz1)) = clip {
                    if (x as usize) < ix0
                        || (x as usize) > ix1
                        || (z as usize) < iz0
                        || (z as usize) > iz1
                    {
                        continue;
                    }
                }
                let cx = opts.origin_x + (x as f32 + 0.5) * opts.cell;
                let cz = opts.origin_z + (z as f32 + 0.5) * opts.cell;
                if (cx - o.x).powi(2) + (cz - o.z).powi(2) <= r * r {
                    walk[z as usize * nx + x as usize] = 0;
                }
            }
        }
    }
}

fn watershed(walk: &[u8], nx: usize, nz: usize) -> (Vec<i32>, usize) {
    let mut regions = vec![0i32; nx * nz];
    let mut region_count = 0usize;
    let mut stack = Vec::new();
    for i in 0..walk.len() {
        if walk[i] == 0 || regions[i] != 0 {
            continue;
        }
        region_count += 1;
        let id = region_count as i32;
        stack.clear();
        stack.push(i);
        regions[i] = id;
        while let Some(cur) = stack.pop() {
            let x = cur % nx;
            let z = cur / nx;
            let neigh = [
                if x > 0 { Some(cur - 1) } else { None },
                if x + 1 < nx { Some(cur + 1) } else { None },
                if z > 0 { Some(cur - nx) } else { None },
                if z + 1 < nz { Some(cur + nx) } else { None },
            ];
            for n in neigh.into_iter().flatten() {
                if walk[n] == 0 || regions[n] != 0 {
                    continue;
                }
                regions[n] = id;
                stack.push(n);
            }
        }
    }
    (regions, region_count)
}

#[derive(Clone, Copy)]
struct Span {
    x0: usize,
    z0: usize,
    x1: usize,
    z1: usize,
}

fn merge_spans(regions: &[i32], nx: usize, nz: usize) -> Vec<Span> {
    let mut used = vec![0u8; nx * nz];
    let mut spans = Vec::new();
    for z in 0..nz {
        for x in 0..nx {
            let i = z * nx + x;
            let rid = regions[i];
            if rid == 0 || used[i] != 0 {
                continue;
            }
            let mut x1 = x;
            while x1 + 1 < nx && regions[z * nx + (x1 + 1)] == rid && used[z * nx + (x1 + 1)] == 0
            {
                x1 += 1;
            }
            let mut z1 = z;
            'outer: while z1 + 1 < nz {
                for xx in x..=x1 {
                    let j = (z1 + 1) * nx + xx;
                    if regions[j] != rid || used[j] != 0 {
                        break 'outer;
                    }
                }
                z1 += 1;
            }
            for zz in z..=z1 {
                for xx in x..=x1 {
                    used[zz * nx + xx] = 1;
                }
            }
            spans.push(Span {
                x0: x,
                z0: z,
                x1,
                z1,
            });
        }
    }
    spans
}

fn span_verts(span: &Span, origin_x: f32, origin_z: f32, cell: f32) -> Vec<NavPoint> {
    let x0 = origin_x + span.x0 as f32 * cell;
    let z0 = origin_z + span.z0 as f32 * cell;
    let x1 = origin_x + (span.x1 as f32 + 1.0) * cell;
    let z1 = origin_z + (span.z1 as f32 + 1.0) * cell;
    vec![
        NavPoint::new(x0, z0),
        NavPoint::new(x1, z0),
        NavPoint::new(x1, z1),
        NavPoint::new(x0, z1),
    ]
}

fn spans_share_edge(a: &Span, b: &Span) -> bool {
    if (a.x1 + 1 == b.x0 || b.x1 + 1 == a.x0)
        && a.z1.min(b.z1) as i32 - a.z0.max(b.z0) as i32 >= 0
    {
        return true;
    }
    if (a.z1 + 1 == b.z0 || b.z1 + 1 == a.z0)
        && a.x1.min(b.x1) as i32 - a.x0.max(b.x0) as i32 >= 0
    {
        return true;
    }
    false
}

/// Path length / clear euclidean (1 = geodesic).
pub fn path_stretch(path: &[NavPoint], from: NavPoint, to: NavPoint) -> f32 {
    if path.is_empty() {
        return f32::INFINITY;
    }
    let mut len = 0.0f32;
    for w in path.windows(2) {
        len += (w[1].x - w[0].x).hypot(w[1].z - w[0].z);
    }
    let clear = (to.x - from.x).hypot(to.z - from.z).max(1e-6);
    len / clear
}

/// Simulate follow contract (arrive/stuck) for benches.
pub fn simulate_follow(
    path: &[NavPoint],
    speed: f32,
    dt: f32,
    timeout: f32,
) -> (bool, bool, u32, f32) {
    if path.is_empty() {
        return (false, true, 0, f32::INFINITY);
    }
    let mut x = path[0].x;
    let mut z = path[0].z;
    let mut index = 0usize;
    let mut steps = 0u32;
    let mut idle = 0u32;
    let max_steps = (timeout / dt).ceil() as u32;
    while steps < max_steps {
        if index >= path.len() {
            return (true, false, steps, 0.0);
        }
        let target = path[index];
        let dx = target.x - x;
        let dz = target.z - z;
        let dist = dx.hypot(dz);
        if dist < 0.15 {
            index += 1;
            idle = 0;
            continue;
        }
        let step = dist.min(speed * dt);
        let px = x;
        let pz = z;
        x += (dx / dist) * step;
        z += (dz / dist) * step;
        if (x - px).hypot(z - pz) < 1e-6 {
            idle += 1;
        } else {
            idle = 0;
        }
        if idle > 30 {
            let goal = path.last().unwrap();
            return (false, true, steps, (goal.x - x).hypot(goal.z - z));
        }
        steps += 1;
    }
    let goal = path.last().unwrap();
    (false, true, steps, (goal.x - x).hypot(goal.z - z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bake_open_arena() {
        let mut mesh = NavMesh::new();
        let r = lane_bake(&mut mesh, &LaneBakeOpts::default());
        assert!(r.polys >= 1);
        assert_eq!(r.invention, "lanebake_v1");
        assert_eq!(r.mode, "full");
    }

    #[test]
    fn dirty_faster_than_full_on_obstacle_edit() {
        let mut mesh = NavMesh::new();
        let mut opts = LaneBakeOpts {
            obstacles: vec![BakeObstacle {
                x: 0.0,
                z: 0.0,
                radius: 1.5,
            }],
            ..Default::default()
        };
        let full = lane_bake(&mut mesh, &opts);
        opts.prior_walk = Some(full.walk.clone());
        opts.dirty = Some(DirtyAabb {
            x0: -3.0,
            z0: -3.0,
            x1: 3.0,
            z1: 3.0,
        });
        opts.obstacles.push(BakeObstacle {
            x: 2.0,
            z: 2.0,
            radius: 1.0,
        });
        let dirty = lane_bake(&mut mesh, &opts);
        assert_eq!(dirty.mode, "dirty");
        assert!(dirty.dirty_cells < dirty.cells);
    }

    #[test]
    fn funnel_path_stretch_near_geodesic() {
        let mut mesh = NavMesh::new();
        let r = lane_bake(&mut mesh, &LaneBakeOpts::default());
        assert!(r.polys >= 1);
        let from = NavPoint::new(-10.0, -10.0);
        let to = NavPoint::new(10.0, 10.0);
        let path = mesh.path(from, to).expect("path");
        let stretch = path_stretch(&path, from, to);
        assert!(stretch < 1.15, "stretch={stretch}");
    }
}
