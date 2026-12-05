//! Geometry-aware occlusion: multi-ray visibility, obstruction through materials, diffraction
//! around obstacles, automatic room estimates for reverb, and an asynchronous batch worker.
//!
//! Everything traces through the [`OcclusionWorld`] trait, which `PhysicsWorld` and
//! `ParryPhysicsWorld` implement, so it works against the shipped physics without extra data.
//! Diffraction is a geometric detour search (shortest unobstructed bent path found from a fixed set
//! of waypoints) scored with Maekawa's barrier formula, not a wave solver: it gives the right trend
//! (door ajar, corner, pillar, wall top) at a cost that fits a per-frame budget.

use super::{OcclusionHit, OcclusionWorld};
use glam::Vec3;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OcclusionConfig {
    /// Rays per query: 1 = centre line only, 5 = centre + 4 around, 9 = centre + 8.
    pub rays: usize,
    /// Radius (m) of the ray fan around the source/listener line.
    pub fan_radius: f32,
    /// Search for bent (diffracted) paths when the direct line is blocked.
    pub diffraction: bool,
    /// Loss (dB) of the source behind a wall when the body has no explicit loss.
    pub default_wall_loss_db: f32,
    /// Wavelength (m) the diffraction loss is evaluated at (0.343 m = 1 kHz in air). The loss
    /// follows Maekawa's barrier approximation `10 log10(3 + 20 N)` with Fresnel number
    /// `N = 2 * detour / wavelength`.
    pub wavelength_m: f32,
}

impl Default for OcclusionConfig {
    fn default() -> Self {
        Self {
            rays: 5,
            fan_radius: 0.35,
            diffraction: true,
            default_wall_loss_db: 18.0,
            wavelength_m: 0.343,
        }
    }
}

/// Result of one source/listener test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OcclusionResult {
    /// Fraction of the ray fan that is blocked (0 clear .. 1 fully blocked).
    pub blocked_fraction: f32,
    /// Loss (dB) if the sound has to go through the obstruction.
    pub through_db: f32,
    /// Loss (dB) of the best bent path around it (`f32::INFINITY` when none was found).
    pub diffraction_db: f32,
    /// What the mixer should apply: the cheaper of through and around.
    pub final_db: f32,
    /// Low-pass cutoff (Hz) matching the loss (obstruction muffles highs), 0 = none.
    pub lowpass_hz: f32,
}

fn orthonormal_basis(dir: Vec3) -> (Vec3, Vec3) {
    let up = if dir.y.abs() < 0.95 { Vec3::Y } else { Vec3::X };
    let a = dir.cross(up).normalize_or_zero();
    let b = dir.cross(a).normalize_or_zero();
    (a, b)
}

fn segment_loss<W: OcclusionWorld + ?Sized>(
    world: &W,
    from: Vec3,
    to: Vec3,
    losses: &HashMap<u32, f32>,
    default_loss: f32,
) -> Option<f32> {
    let d = to - from;
    let len = d.length();
    if !len.is_finite() || len < 0.05 {
        return None;
    }
    let dir = d / len;
    match world.occlusion_hit(from, dir, (len - 0.02).max(0.01)) {
        Some(OcclusionHit::Body(id)) => Some(losses.get(&id).copied().unwrap_or(default_loss)),
        Some(OcclusionHit::Soft) => Some(default_loss * 0.5),
        None => None,
    }
}

/// Multi-ray occlusion with optional diffraction for one source/listener pair.
pub fn occlusion_query<W: OcclusionWorld + ?Sized>(
    world: &W,
    source: Vec3,
    listener: Vec3,
    losses: &HashMap<u32, f32>,
    cfg: &OcclusionConfig,
) -> OcclusionResult {
    let clear = OcclusionResult { blocked_fraction: 0.0, through_db: 0.0, diffraction_db: f32::INFINITY, final_db: 0.0, lowpass_hz: 0.0 };
    let delta = listener - source;
    let dist = delta.length();
    if !dist.is_finite() || dist < 0.05 {
        return clear;
    }
    let dir = delta / dist;
    let (a, b) = orthonormal_basis(dir);
    let offsets: &[(f32, f32)] = match cfg.rays {
        0 | 1 => &[(0.0, 0.0)],
        2..=5 => &[(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)],
        _ => &[
            (0.0, 0.0),
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (0.7, 0.7),
            (-0.7, 0.7),
            (0.7, -0.7),
            (-0.7, -0.7),
        ],
    };
    let mut blocked = 0usize;
    let mut loss_sum = 0.0f32;
    for &(u, v) in offsets {
        let off = (a * u + b * v) * cfg.fan_radius;
        if let Some(l) = segment_loss(world, source + off, listener + off, losses, cfg.default_wall_loss_db) {
            blocked += 1;
            loss_sum += l;
        }
    }
    if blocked == 0 {
        return clear;
    }
    let n = offsets.len() as f32;
    let fraction = blocked as f32 / n;
    // A partly blocked fan leaks through the open rays: scale the loss by the blocked fraction.
    let through = (loss_sum / blocked as f32) * fraction;
    let mut diffraction = f32::INFINITY;
    if cfg.diffraction && fraction > 0.0 {
        let mid = source + delta * 0.5;
        let (pa, pb) = orthonormal_basis(dir);
        let dirs = [pa, -pa, pb, -pb, (pa + pb).normalize_or_zero(), (pa - pb).normalize_or_zero(), (-pa + pb).normalize_or_zero(), (-pa - pb).normalize_or_zero()];
        let reach = [0.75f32, 1.5, 3.0, 6.0, 12.0];
        'search: for &r in &reach {
            let mut best_here = f32::INFINITY;
            for d in &dirs {
                let wp = mid + *d * r;
                if segment_loss(world, source, wp, losses, cfg.default_wall_loss_db).is_none()
                    && segment_loss(world, wp, listener, losses, cfg.default_wall_loss_db).is_none()
                {
                    let path = (wp - source).length() + (listener - wp).length();
                    let extra = (path - dist).max(0.0);
                    let fresnel = 2.0 * extra / cfg.wavelength_m.max(0.01);
                    best_here = best_here.min(10.0 * (3.0 + 20.0 * fresnel).log10());
                }
            }
            if best_here.is_finite() {
                diffraction = best_here;
                break 'search;
            }
        }
    }
    let final_db = through.min(diffraction);
    // Muffling: stronger loss pushes the cutoff down (about 20 kHz at 0 dB to ~800 Hz at 30 dB).
    let lowpass = (20_000.0f32 * (-final_db / 8.0).exp()).max(500.0);
    OcclusionResult { blocked_fraction: fraction, through_db: through, diffraction_db: diffraction, final_db, lowpass_hz: lowpass }
}

/// Batch version for a set of `(voice_id, position)` queries.
pub fn occlusion_batch<W: OcclusionWorld + ?Sized>(
    world: &W,
    listener: Vec3,
    queries: &[(u32, [f32; 3])],
    losses: &HashMap<u32, f32>,
    cfg: &OcclusionConfig,
) -> Vec<(u32, OcclusionResult)> {
    queries
        .iter()
        .map(|&(id, p)| (id, occlusion_query(world, Vec3::from_array(p), listener, losses, cfg)))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Room estimate
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomEstimate {
    /// Fraction of probe rays that hit geometry within range (1 = enclosed, 0 = open field).
    pub enclosure: f32,
    /// Mean distance (m) to the surfaces that were hit.
    pub mean_distance: f32,
    /// Approximate room volume in cubic metres (sphere of the mean radius scaled by enclosure).
    pub volume_m3: f32,
    /// Reverberation time from Sabine's equation with the given mean absorption coefficient.
    pub rt60_s: f32,
    /// Suggested wet level for the environment reverb (0..1).
    pub wet: f32,
}

/// Fixed, evenly spread probe directions (26: faces, edges and corners of a cube).
fn probe_dirs() -> [Vec3; 26] {
    let mut out = [Vec3::ZERO; 26];
    let mut i = 0;
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                if x == 0 && y == 0 && z == 0 {
                    continue;
                }
                out[i] = Vec3::new(x as f32, y as f32, z as f32).normalize();
                i += 1;
            }
        }
    }
    out
}

/// Estimate the acoustic character of the space around `pos` by bisecting hit distances along 26
/// probe rays. `max_range` bounds the search; rays that escape count as open sky.
pub fn estimate_room<W: OcclusionWorld + ?Sized>(world: &W, pos: Vec3, max_range: f32, mean_absorption: f32) -> RoomEstimate {
    let max_range = max_range.max(1.0);
    let mut hits = 0usize;
    let mut dist_sum = 0.0f32;
    for d in probe_dirs() {
        if world.occlusion_hit(pos, d, max_range).is_none() {
            continue;
        }
        let (mut lo, mut hi) = (0.0f32, max_range);
        for _ in 0..9 {
            let mid = 0.5 * (lo + hi);
            if world.occlusion_hit(pos, d, mid).is_some() {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hits += 1;
        dist_sum += hi;
    }
    let enclosure = hits as f32 / 26.0;
    let mean_distance = if hits > 0 { dist_sum / hits as f32 } else { max_range };
    // Treat open rays as lost energy: effective absorption rises as the space opens up.
    let open = 1.0 - enclosure;
    let alpha = (mean_absorption.clamp(0.02, 0.95) * enclosure + 1.0 * open).clamp(0.02, 1.0);
    let volume = 4.0 / 3.0 * std::f32::consts::PI * mean_distance.powi(3) * enclosure.max(0.05);
    let surface = 4.0 * std::f32::consts::PI * mean_distance * mean_distance;
    let rt60 = (0.161 * volume / (surface * alpha)).clamp(0.1, 6.0);
    let wet = (enclosure * (0.25 + 0.5 * (rt60 / 3.0).min(1.0))).clamp(0.0, 1.0);
    RoomEstimate { enclosure, mean_distance, volume_m3: volume, rt60_s: rt60, wet }
}

// ---------------------------------------------------------------------------------------------
// Asynchronous worker
// ---------------------------------------------------------------------------------------------

struct Job {
    token: u64,
    listener: Vec3,
    queries: Vec<(u32, [f32; 3])>,
    losses: HashMap<u32, f32>,
    cfg: OcclusionConfig,
}

/// Runs occlusion traces on a worker thread so the game tick never waits on ray casts. Submit a
/// batch, poll for the newest finished result.
pub struct AsyncOcclusion {
    tx: Option<Sender<Job>>,
    rx: Receiver<(u64, Vec<(u32, OcclusionResult)>)>,
    worker: Option<JoinHandle<()>>,
    next_token: u64,
    in_flight: u64,
}

impl AsyncOcclusion {
    pub fn new<W: OcclusionWorld + Send + Sync + 'static>(world: Arc<W>) -> Self {
        let (tx, jobs) = channel::<Job>();
        let (results_tx, rx) = channel();
        let worker = std::thread::Builder::new()
            .name("aether-audio-occlusion".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    let res = occlusion_batch(&*world, job.listener, &job.queries, &job.losses, &job.cfg);
                    if results_tx.send((job.token, res)).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self { tx: Some(tx), rx, worker, next_token: 1, in_flight: 0 }
    }

    /// Queue a batch. Returns false (and does nothing) if one is still being traced, so the
    /// worker never falls behind the game.
    pub fn submit(&mut self, listener: Vec3, queries: Vec<(u32, [f32; 3])>, losses: HashMap<u32, f32>, cfg: OcclusionConfig) -> bool {
        if self.in_flight > 0 {
            return false;
        }
        let Some(tx) = &self.tx else { return false };
        let token = self.next_token;
        self.next_token += 1;
        if tx.send(Job { token, listener, queries, losses, cfg }).is_ok() {
            self.in_flight += 1;
            true
        } else {
            false
        }
    }

    /// Newest finished batch, if any.
    pub fn poll(&mut self) -> Option<Vec<(u32, OcclusionResult)>> {
        let mut latest = None;
        while let Ok((_, r)) = self.rx.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            latest = Some(r);
        }
        latest
    }

    pub fn busy(&self) -> bool {
        self.in_flight > 0
    }
}

impl Drop for AsyncOcclusion {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Axis-aligned boxes as a minimal test world.
    struct Boxes(Vec<(Vec3, Vec3, u32)>);

    impl OcclusionWorld for Boxes {
        fn occlusion_hit(&self, o: Vec3, d: Vec3, max: f32) -> Option<OcclusionHit> {
            let mut best: Option<(f32, u32)> = None;
            for &(min, maxp, id) in &self.0 {
                let inv = Vec3::ONE / d;
                let t1 = (min - o) * inv;
                let t2 = (maxp - o) * inv;
                let tmin = t1.min(t2).max_element();
                let tmax = t1.max(t2).min_element();
                if tmax >= tmin.max(0.0) && tmin <= max && tmin >= 0.0 {
                    if best.is_none_or(|(t, _)| tmin < t) {
                        best = Some((tmin, id));
                    }
                }
            }
            best.map(|(_, id)| OcclusionHit::Body(id))
        }
    }

    fn wall() -> Boxes {
        // a wall at z in [-0.2, 0.2], x in [-4, 4], y in [0, 4]
        Boxes(vec![(Vec3::new(-4.0, 0.0, -0.2), Vec3::new(4.0, 4.0, 0.2), 1)])
    }

    #[test]
    fn clear_path_has_no_loss_and_wall_blocks_with_the_body_loss() {
        let w = wall();
        let mut losses = HashMap::new();
        losses.insert(1, 24.0);
        let cfg = OcclusionConfig { diffraction: false, ..OcclusionConfig::default() };
        let open = occlusion_query(&w, Vec3::new(0.0, 1.5, -5.0), Vec3::new(8.0, 1.5, -5.0), &losses, &cfg);
        assert_eq!(open.final_db, 0.0);
        let blocked = occlusion_query(&w, Vec3::new(0.0, 1.5, -5.0), Vec3::new(0.0, 1.5, 5.0), &losses, &cfg);
        assert!((blocked.final_db - 24.0).abs() < 0.01, "{blocked:?}");
        assert!(blocked.lowpass_hz < 2_000.0);
    }

    #[test]
    fn diffraction_finds_the_way_around_a_wall_end_and_costs_less_than_going_through() {
        let w = wall();
        let mut losses = HashMap::new();
        losses.insert(1, 40.0);
        // source and listener close to the wall edge (x = 4): a short detour exists
        let src = Vec3::new(3.5, 1.5, -2.0);
        let lis = Vec3::new(3.5, 1.5, 2.0);
        let cfg = OcclusionConfig { rays: 1, ..OcclusionConfig::default() };
        let r = occlusion_query(&w, src, lis, &losses, &cfg);
        assert!(r.diffraction_db.is_finite(), "{r:?}");
        assert!(r.final_db < 40.0 && (r.final_db - r.diffraction_db).abs() < 1e-3, "{r:?}");
        // far from any edge nothing is found within reach, so the full through-loss applies
        let r2 = occlusion_query(&w, Vec3::new(0.0, 1.5, -1.0), Vec3::new(0.0, 1.5, 1.0), &losses, &OcclusionConfig { rays: 1, ..OcclusionConfig::default() });
        assert!(r2.diffraction_db > r.diffraction_db, "{r2:?} vs {r:?}");
    }

    #[test]
    fn a_partially_blocked_fan_leaks_some_sound() {
        let w = Boxes(vec![(Vec3::new(-0.1, 0.0, -0.2), Vec3::new(0.1, 4.0, 0.2), 1)]); // thin pillar
        let losses = HashMap::new();
        let cfg = OcclusionConfig { rays: 5, fan_radius: 0.35, diffraction: false, ..OcclusionConfig::default() };
        let r = occlusion_query(&w, Vec3::new(0.0, 1.5, -4.0), Vec3::new(0.0, 1.5, 4.0), &losses, &cfg);
        assert!(r.blocked_fraction > 0.0 && r.blocked_fraction < 1.0, "{r:?}");
        assert!(r.final_db < 18.0 && r.final_db > 0.0, "{r:?}");
    }

    #[test]
    fn room_estimate_separates_a_closet_from_a_hall_from_open_field() {
        let room = |half: f32| {
            Boxes(vec![
                (Vec3::new(-half - 1.0, -1.0, -half - 1.0), Vec3::new(-half, 2.0 * half, half + 1.0), 1),
                (Vec3::new(half, -1.0, -half - 1.0), Vec3::new(half + 1.0, 2.0 * half, half + 1.0), 2),
                (Vec3::new(-half - 1.0, -1.0, -half - 1.0), Vec3::new(half + 1.0, 0.0, half + 1.0), 3),
                (Vec3::new(-half - 1.0, 2.0 * half - 1.0, -half - 1.0), Vec3::new(half + 1.0, 2.0 * half, half + 1.0), 4),
                (Vec3::new(-half - 1.0, -1.0, -half - 1.0), Vec3::new(half + 1.0, 2.0 * half, -half), 5),
                (Vec3::new(-half - 1.0, -1.0, half), Vec3::new(half + 1.0, 2.0 * half, half + 1.0), 6),
            ])
        };
        let closet = estimate_room(&room(1.5), Vec3::new(0.0, 1.0, 0.0), 60.0, 0.25);
        let hall = estimate_room(&room(12.0), Vec3::new(0.0, 6.0, 0.0), 60.0, 0.25);
        let open = estimate_room(&Boxes(vec![]), Vec3::ZERO, 60.0, 0.25);
        assert!(closet.rt60_s < hall.rt60_s, "{closet:?} {hall:?}");
        assert!(hall.enclosure > 0.9 && open.enclosure == 0.0);
        assert!(open.wet < closet.wet && open.wet < hall.wet);
    }

    #[test]
    fn async_worker_returns_the_same_numbers_without_blocking_the_caller() {
        let world = Arc::new(wall());
        let mut a = AsyncOcclusion::new(world.clone());
        let q = vec![(1u32, [0.0, 1.5, -5.0]), (2, [8.0, 1.5, -5.0])];
        let cfg = OcclusionConfig { diffraction: false, ..OcclusionConfig::default() };
        let losses = HashMap::new();
        assert!(a.submit(Vec3::new(0.0, 1.5, 5.0), q.clone(), losses.clone(), cfg));
        assert!(!a.submit(Vec3::ZERO, q.clone(), losses.clone(), cfg), "second batch refused while busy");
        let start = std::time::Instant::now();
        let got = loop {
            if let Some(r) = a.poll() {
                break r;
            }
            assert!(start.elapsed().as_secs() < 5, "worker stalled");
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let direct = occlusion_batch(&*world, Vec3::new(0.0, 1.5, 5.0), &q, &losses, &cfg);
        assert_eq!(got, direct);
        assert!(!a.busy());
    }
}
