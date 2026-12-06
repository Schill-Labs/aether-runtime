//! Persistent contacts and the substepped soft-contact solver (TGS-soft).
//!
//! Per step: prepare (effective masses from the step-start pose), then per substep
//! integrate velocities, warm start, solve with soft bias, integrate positions, relax
//! without bias; after the substeps apply restitution and store impulses for the next step.
//! Separation is re-evaluated each substep from the bodies' accumulated displacement, so
//! no narrowphase rerun is needed inside the step.

use super::math::tangent_basis;
use super::narrow::{RawManifold, MAX_POINTS};
use glam::{Mat3, Quat, Vec3};

/// Flag on a contact key: one side is external / plane geometry (transient contact).
pub const TRANSIENT_BIT: u32 = 1 << 31;
/// Flag on a transient key: the other side is a static plane body (slot in the low bits).
pub const PLANE_BIT: u32 = 1 << 30;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContactPoint {
    /// World contact point (midpoint between the surfaces) at the last narrowphase.
    pub point: Vec3,
    pub separation: f32,
    pub id: u32,
    /// Accumulated normal impulse of the last substep (N s).
    pub normal_impulse: f32,
    /// Accumulated friction impulse (world vector) of the last substep.
    pub tangent_impulse: Vec3,
    /// Approach speed along the normal before the step (m/s, >= 0).
    pub approach_speed: f32,
    /// Effective mass along the normal (kg).
    pub normal_mass: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Manifold {
    /// Normal from body A to body B.
    pub normal: Vec3,
    pub points: [ContactPoint; MAX_POINTS],
    pub count: u8,
    /// Patch friction impulse at the manifold centre (world vector), warm-start state.
    pub friction_impulse: Vec3,
    /// Patch twist (torsional friction) impulse about the normal.
    pub twist_impulse: f32,
    /// Rolling-resistance angular impulse (world vector, tangential), warm-start state.
    pub roll_impulse: Vec3,
}

impl Manifold {
    pub fn points(&self) -> &[ContactPoint] {
        &self.points[..self.count as usize]
    }

    /// Copy a fresh narrowphase manifold in, keeping impulses of points whose feature id
    /// persisted (warm starting).
    pub fn update_from(&mut self, raw: &RawManifold) {
        let old = *self;
        self.normal = raw.normal;
        self.count = raw.count as u8;
        if old.count == 0 || raw.count == 0 {
            self.friction_impulse = Vec3::ZERO;
            self.twist_impulse = 0.0;
            self.roll_impulse = Vec3::ZERO;
        }
        for k in 0..raw.count {
            let r = raw.points[k];
            let mut p = ContactPoint { point: r.point, separation: r.separation, id: r.id, ..Default::default() };
            for o in old.points() {
                if o.id == r.id {
                    p.normal_impulse = o.normal_impulse;
                    p.tangent_impulse = o.tangent_impulse;
                    break;
                }
            }
            self.points[k] = p;
        }
    }
}

/// A contact between body `a` and body `b` (`b == NONE` for external geometry).
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub a: u32,
    pub b: u32,
    pub key: u64,
    pub manifold: Manifold,
    pub friction: f32,
    pub restitution: f32,
}

impl Contact {
    #[inline]
    pub fn touching(&self) -> bool {
        self.manifold.count > 0
    }

    /// For transient contacts: the external key passed by the contact source (or the plane
    /// slot with [`PLANE_BIT`] set).
    #[inline]
    pub fn transient_key(&self) -> Option<u32> {
        let lo = self.key as u32;
        (lo & TRANSIENT_BIT != 0).then_some(lo & !TRANSIENT_BIT)
    }
}

#[inline]
pub fn pair_key(a: u32, b: u32) -> u64 {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    ((lo as u64) << 32) | hi as u64
}

#[inline]
pub fn transient_contact_key(body: u32, key: u32) -> u64 {
    ((body as u64) << 32) | (TRANSIENT_BIT | key) as u64
}

/// Body velocity state used inside the solver (dense, awake bodies only).
#[derive(Clone, Copy, Debug)]
pub struct SolverBody {
    pub v: Vec3,
    pub w: Vec3,
    /// Displacement since the start of the step.
    pub dp: Vec3,
    /// Rotation since the start of the step.
    pub dq: Quat,
    pub inv_mass: f32,
    pub inv_i: Mat3,
}

impl SolverBody {
    pub const STATIC: SolverBody = SolverBody {
        v: Vec3::ZERO,
        w: Vec3::ZERO,
        dp: Vec3::ZERO,
        dq: Quat::IDENTITY,
        inv_mass: 0.0,
        inv_i: Mat3::ZERO,
    };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Softness {
    pub bias_rate: f32,
    pub mass_scale: f32,
    pub impulse_scale: f32,
    /// Penetration allowed before any push-out (m).
    pub slop: f32,
}

impl Softness {
    /// Soft constraint coefficients for stiffness `hertz`, damping ratio `zeta`, substep `h`.
    pub fn new(hertz: f32, zeta: f32, h: f32) -> Self {
        if hertz <= 0.0 {
            return Self { bias_rate: 0.0, mass_scale: 1.0, impulse_scale: 0.0, slop: 0.0 };
        }
        let omega = 2.0 * std::f32::consts::PI * hertz;
        let a1 = 2.0 * zeta + h * omega;
        let a2 = h * omega * a1;
        let a3 = 1.0 / (1.0 + a2);
        Self { bias_rate: omega / a1, mass_scale: a2 * a3, impulse_scale: a3, slop: 0.0 }
    }

    /// Rigid rows with the same push-out rate but no impulse leak: warm-started impulses carry
    /// a load without load-dependent compression; only penetration beyond `slop` is pushed out.
    pub fn rigid(hertz: f32, zeta: f32, h: f32, slop: f32) -> Self {
        let s = Self::new(hertz, zeta, h);
        Self { bias_rate: s.bias_rate, mass_scale: 1.0, impulse_scale: 0.0, slop }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct CPoint {
    ra: Vec3,
    rb: Vec3,
    adjusted_separation: f32,
    normal_mass: f32,
    tangent_mass: [f32; 2],
    normal_impulse: f32,
    tangent_impulse: [f32; 2],
    relative_velocity: f32,
    max_normal_impulse: f32,
}

/// Solver row block for one manifold.
#[derive(Clone, Copy, Debug)]
pub struct Constraint {
    ia: u32,
    ib: u32,
    n: Vec3,
    t1: Vec3,
    t2: Vec3,
    friction: f32,
    restitution: f32,
    soft: Softness,
    count: u8,
    /// Index into the pair list, or into the transient list with the top bit set.
    pub src: u32,
    pts: [CPoint; MAX_POINTS],
    patch: Option<Patch>,
}

/// Patch friction rows at the manifold centre.
#[derive(Clone, Copy, Debug, Default)]
struct Patch {
    ra: Vec3,
    rb: Vec3,
    mass: [f32; 2],
    impulse: [f32; 2],
    twist_mass: f32,
    twist_impulse: f32,
    twist_radius: f32,
    roll_mass: [f32; 2],
    roll_impulse: [f32; 2],
    /// Rolling-resistance lever arm (m); zero for multi-point (flat) manifolds.
    roll_arm: f32,
}

/// Everything prepare needs about the two bodies (pose at step start).
pub struct PrepBody {
    pub index: u32,
    pub pos: Vec3,
}

/// Build the constraint for one manifold. `bodies` holds solver bodies at step start.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    c: &Contact,
    src: u32,
    a: PrepBody,
    b: PrepBody,
    bodies: &[SolverBody],
    contact_soft: Softness,
    static_soft: Softness,
    patch_friction: bool,
    rolling_resistance: f32,
    out: &mut Vec<Constraint>,
) {
    let m = &c.manifold;
    let sa = &bodies[a.index as usize];
    let sb = &bodies[b.index as usize];
    let n = m.normal;
    let (t1, t2) = tangent_basis(n);
    let soft = if sa.inv_mass == 0.0 || sb.inv_mass == 0.0 { static_soft } else { contact_soft };
    let mut con = Constraint {
        ia: a.index,
        ib: b.index,
        n,
        t1,
        t2,
        friction: c.friction,
        restitution: c.restitution,
        soft,
        count: m.count,
        src,
        pts: [CPoint::default(); MAX_POINTS],
        patch: None,
    };
    let k_of = |ra: Vec3, rb: Vec3, d: Vec3| {
        let rna = ra.cross(d);
        let rnb = rb.cross(d);
        let k = sa.inv_mass + sb.inv_mass + rna.dot(sa.inv_i * rna) + rnb.dot(sb.inv_i * rnb);
        if k > 0.0 {
            1.0 / k
        } else {
            0.0
        }
    };
    for (k, p) in m.points().iter().enumerate() {
        let ra = p.point - a.pos;
        let rb = p.point - b.pos;
        let dv = sb.v + sb.w.cross(rb) - sa.v - sa.w.cross(ra);
        con.pts[k] = CPoint {
            ra,
            rb,
            adjusted_separation: p.separation - (rb - ra).dot(n),
            normal_mass: k_of(ra, rb, n),
            tangent_mass: [k_of(ra, rb, t1), k_of(ra, rb, t2)],
            normal_impulse: p.normal_impulse,
            tangent_impulse: [p.tangent_impulse.dot(t1), p.tangent_impulse.dot(t2)],
            relative_velocity: dv.dot(n),
            max_normal_impulse: 0.0,
        };
    }
    if patch_friction && m.count > 0 {
        let mut c = Vec3::ZERO;
        for p in m.points() {
            c += p.point;
        }
        c /= m.count as f32;
        let mut r = 0.0;
        for p in m.points() {
            let d = p.point - c;
            r += (d - n * d.dot(n)).length();
        }
        let ra = c - a.pos;
        let rb = c - b.pos;
        let ang_mass = |d: Vec3| {
            let k = d.dot(sa.inv_i * d) + d.dot(sb.inv_i * d);
            if k > 0.0 {
                1.0 / k
            } else {
                0.0
            }
        };
        // A single-point manifold comes from a curved surface: model its small contact patch
        // with torsional friction and rolling resistance over a fixed lever arm, so balls
        // and tumbling debris come to rest instead of spinning or rolling forever.
        let single = m.count == 1;
        let roll_arm = if single { rolling_resistance } else { 0.0 };
        con.patch = Some(Patch {
            ra,
            rb,
            mass: [k_of(ra, rb, t1), k_of(ra, rb, t2)],
            impulse: [m.friction_impulse.dot(t1), m.friction_impulse.dot(t2)],
            twist_mass: ang_mass(n),
            twist_impulse: m.twist_impulse,
            twist_radius: if single { rolling_resistance } else { r / m.count as f32 },
            roll_mass: [ang_mass(t1), ang_mass(t2)],
            roll_impulse: [m.roll_impulse.dot(t1), m.roll_impulse.dot(t2)],
            roll_arm,
        });
    }
    out.push(con);
}

#[inline]
fn apply(b: &mut SolverBody, r: Vec3, p: Vec3, sign: f32) {
    b.v += p * (b.inv_mass * sign);
    b.w += b.inv_i * r.cross(p) * sign;
}

#[inline]
fn pair_mut(bodies: &mut [SolverBody], ia: usize, ib: usize) -> (&mut SolverBody, &mut SolverBody) {
    debug_assert!(ia != ib);
    if ia < ib {
        let (l, r) = bodies.split_at_mut(ib);
        (&mut l[ia], &mut r[0])
    } else {
        let (l, r) = bodies.split_at_mut(ia);
        (&mut r[0], &mut l[ib])
    }
}

/// The static dummy body may be shared by both sides; copies are fine since it never moves.
#[inline]
fn load(bodies: &[SolverBody], ia: usize, ib: usize) -> (SolverBody, SolverBody) {
    (bodies[ia], bodies[ib])
}

#[inline]
fn store(bodies: &mut [SolverBody], ia: usize, ib: usize, a: &SolverBody, b: &SolverBody, dummy: usize) {
    if ia == ib {
        return;
    }
    if ia != dummy && ib != dummy {
        let (ra, rb) = pair_mut(bodies, ia, ib);
        ra.v = a.v;
        ra.w = a.w;
        rb.v = b.v;
        rb.w = b.w;
    } else if ia != dummy {
        bodies[ia].v = a.v;
        bodies[ia].w = a.w;
    } else if ib != dummy {
        bodies[ib].v = b.v;
        bodies[ib].w = b.w;
    }
}

pub fn warm_start(cons: &[Constraint], bodies: &mut [SolverBody], dummy: usize) {
    for c in cons {
        let (ia, ib) = (c.ia as usize, c.ib as usize);
        let (mut a, mut b) = load(bodies, ia, ib);
        for p in &c.pts[..c.count as usize] {
            let imp = c.n * p.normal_impulse + c.t1 * p.tangent_impulse[0] + c.t2 * p.tangent_impulse[1];
            apply(&mut a, p.ra, imp, -1.0);
            apply(&mut b, p.rb, imp, 1.0);
        }
        if let Some(pt) = &c.patch {
            let imp = c.t1 * pt.impulse[0] + c.t2 * pt.impulse[1];
            apply(&mut a, pt.ra, imp, -1.0);
            apply(&mut b, pt.rb, imp, 1.0);
            let tw = c.n * pt.twist_impulse + c.t1 * pt.roll_impulse[0] + c.t2 * pt.roll_impulse[1];
            a.w -= a.inv_i * tw;
            b.w += b.inv_i * tw;
        }
        store(bodies, ia, ib, &a, &b, dummy);
    }
}

/// One Gauss-Seidel sweep. `rotate` shifts the first point solved inside each manifold;
/// cycling it between substeps cancels the torque bias a fixed order leaves behind (which
/// otherwise tilts tall stacks in a consistent direction).
#[allow(clippy::too_many_arguments)]
pub fn solve(
    cons: &mut [Constraint],
    bodies: &mut [SolverBody],
    dummy: usize,
    inv_h: f32,
    use_bias: bool,
    max_push: f32,
    reverse_constraints: bool,
    rotate: u32,
) {
    if reverse_constraints {
        for c in cons.iter_mut().rev() {
            solve_one(c, bodies, dummy, inv_h, use_bias, max_push, rotate);
        }
    } else {
        for c in cons.iter_mut() {
            solve_one(c, bodies, dummy, inv_h, use_bias, max_push, rotate);
        }
    }
}

#[inline]
fn solve_one(c: &mut Constraint, bodies: &mut [SolverBody], dummy: usize, inv_h: f32, use_bias: bool, max_push: f32, rotate: u32) {
    let (ia, ib) = (c.ia as usize, c.ib as usize);
    let (mut a, mut b) = load(bodies, ia, ib);
    let n = c.n;
    let count = c.count as usize;
    let start = if count > 0 { rotate as usize % count } else { 0 };
    for kk in 0..count {
        let k = (start + kk) % count;
        let p = &mut c.pts[k];
        // Current separation from the displacement accumulated this step.
        let pra = a.dq * p.ra;
        let prb = b.dq * p.rb;
        let d = (b.dp - a.dp) + (prb - pra);
        let s = d.dot(n) + p.adjusted_separation;
        let (bias, mass_scale, impulse_scale) = if s > 0.0 {
            (s * inv_h, 1.0, 0.0)
        } else if use_bias {
            ((c.soft.bias_rate * (s + c.soft.slop).min(0.0)).max(-max_push), c.soft.mass_scale, c.soft.impulse_scale)
        } else {
            (0.0, 1.0, 0.0)
        };
        let dv = b.v + b.w.cross(p.rb) - a.v - a.w.cross(p.ra);
        let vn = dv.dot(n);
        let mut imp = -p.normal_mass * mass_scale * (vn + bias) - impulse_scale * p.normal_impulse;
        let new = (p.normal_impulse + imp).max(0.0);
        imp = new - p.normal_impulse;
        p.normal_impulse = new;
        p.max_normal_impulse = p.max_normal_impulse.max(imp);
        let pv = n * imp;
        apply(&mut a, p.ra, pv, -1.0);
        apply(&mut b, p.rb, pv, 1.0);
    }
    let mu = c.friction;
    if let Some(pt) = &mut c.patch {
        // Patch friction: two tangent rows and a twist row at the manifold centre, limited
        // by the total normal impulse of the manifold.
        let total: f32 = c.pts[..count].iter().map(|p| p.normal_impulse).sum();
        let dv = b.v + b.w.cross(pt.rb) - a.v - a.w.cross(pt.ra);
        let old = pt.impulse;
        let mut n1 = old[0] - pt.mass[0] * dv.dot(c.t1);
        let mut n2 = old[1] - pt.mass[1] * dv.dot(c.t2);
        let max = mu * total;
        let len2 = n1 * n1 + n2 * n2;
        if len2 > max * max {
            let s = max / len2.sqrt();
            n1 *= s;
            n2 *= s;
        }
        pt.impulse = [n1, n2];
        let pv = c.t1 * (n1 - old[0]) + c.t2 * (n2 - old[1]);
        apply(&mut a, pt.ra, pv, -1.0);
        apply(&mut b, pt.rb, pv, 1.0);
        let wrel = (b.w - a.w).dot(n);
        let max_t = mu * total * pt.twist_radius;
        let old_t = pt.twist_impulse;
        let new_t = (old_t - pt.twist_mass * wrel).clamp(-max_t, max_t);
        pt.twist_impulse = new_t;
        let tw = n * (new_t - old_t);
        a.w -= a.inv_i * tw;
        b.w += b.inv_i * tw;
        if pt.roll_arm > 0.0 {
            // Rolling resistance: oppose the tangential relative spin, limited by arm * N.
            let wr = b.w - a.w;
            let old = pt.roll_impulse;
            let mut r1 = old[0] - pt.roll_mass[0] * wr.dot(c.t1);
            let mut r2 = old[1] - pt.roll_mass[1] * wr.dot(c.t2);
            let max_r = pt.roll_arm * total;
            let l2 = r1 * r1 + r2 * r2;
            if l2 > max_r * max_r {
                let s = max_r / l2.sqrt();
                r1 *= s;
                r2 *= s;
            }
            pt.roll_impulse = [r1, r2];
            let tw = c.t1 * (r1 - old[0]) + c.t2 * (r2 - old[1]);
            a.w -= a.inv_i * tw;
            b.w += b.inv_i * tw;
        }
    } else if mu > 0.0 {
        // Per-point friction: two tangent rows per point, clamped to the Coulomb disc.
        for kk in 0..count {
            let k = (start + kk) % count;
            let p = &mut c.pts[k];
            let dv = b.v + b.w.cross(p.rb) - a.v - a.w.cross(p.ra);
            let v1 = dv.dot(c.t1);
            let v2 = dv.dot(c.t2);
            let old = p.tangent_impulse;
            let mut n1 = old[0] - p.tangent_mass[0] * v1;
            let mut n2 = old[1] - p.tangent_mass[1] * v2;
            let max = mu * p.normal_impulse;
            let len2 = n1 * n1 + n2 * n2;
            if len2 > max * max {
                let s = max / len2.sqrt();
                n1 *= s;
                n2 *= s;
            }
            p.tangent_impulse = [n1, n2];
            let pv = c.t1 * (n1 - old[0]) + c.t2 * (n2 - old[1]);
            apply(&mut a, p.ra, pv, -1.0);
            apply(&mut b, p.rb, pv, 1.0);
        }
    }
    store(bodies, ia, ib, &a, &b, dummy);
}

pub fn restitution(cons: &mut [Constraint], bodies: &mut [SolverBody], dummy: usize, threshold: f32) {
    for c in cons.iter_mut() {
        if c.restitution == 0.0 {
            continue;
        }
        let (ia, ib) = (c.ia as usize, c.ib as usize);
        let (mut a, mut b) = load(bodies, ia, ib);
        for p in &mut c.pts[..c.count as usize] {
            if p.relative_velocity > -threshold || p.max_normal_impulse == 0.0 {
                continue;
            }
            let dv = b.v + b.w.cross(p.rb) - a.v - a.w.cross(p.ra);
            let vn = dv.dot(c.n);
            let mut imp = -p.normal_mass * (vn + c.restitution * p.relative_velocity);
            let new = (p.normal_impulse + imp).max(0.0);
            imp = new - p.normal_impulse;
            p.normal_impulse = new;
            p.max_normal_impulse = p.max_normal_impulse.max(imp);
            let pv = c.n * imp;
            apply(&mut a, p.ra, pv, -1.0);
            apply(&mut b, p.rb, pv, 1.0);
        }
        store(bodies, ia, ib, &a, &b, dummy);
    }
}

/// Copy impulses (and per-point diagnostics) back into the manifold.
pub fn store_impulses(c: &Constraint, m: &mut Manifold) {
    if let Some(pt) = &c.patch {
        m.friction_impulse = c.t1 * pt.impulse[0] + c.t2 * pt.impulse[1];
        m.twist_impulse = pt.twist_impulse;
        m.roll_impulse = c.t1 * pt.roll_impulse[0] + c.t2 * pt.roll_impulse[1];
    }
    for (k, p) in c.pts[..c.count as usize].iter().enumerate() {
        let mp = &mut m.points[k];
        mp.normal_impulse = p.normal_impulse;
        mp.tangent_impulse = c.t1 * p.tangent_impulse[0] + c.t2 * p.tangent_impulse[1];
        mp.approach_speed = (-p.relative_velocity).max(0.0);
        mp.normal_mass = p.normal_mass;
    }
}

/// Approach speed of the fastest point of a constraint (for impact reporting).
pub fn max_approach(c: &Constraint) -> f32 {
    c.pts[..c.count as usize].iter().fold(0.0f32, |m, p| m.max(-p.relative_velocity))
}

pub fn bodies_of(c: &Constraint) -> (u32, u32) {
    (c.ia, c.ib)
}
