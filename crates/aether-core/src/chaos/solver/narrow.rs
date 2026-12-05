//! Narrowphase: contact manifolds with feature ids.
//!
//! Convention: the normal points from shape A to shape B, `separation` is negative when the
//! shapes overlap, and each point is the midpoint between the two surfaces. Points are kept
//! while `separation <= speculative` so the solver can stop an approach before it penetrates.

use super::shape::Shape;
use glam::{Mat3, Quat, Vec3};

pub const MAX_POINTS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RawPoint {
    pub point: Vec3,
    pub separation: f32,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RawManifold {
    pub normal: Vec3,
    pub points: [RawPoint; MAX_POINTS],
    pub count: usize,
}

impl RawManifold {
    #[inline]
    fn push(&mut self, p: RawPoint) {
        if self.count < MAX_POINTS {
            self.points[self.count] = p;
            self.count += 1;
        }
    }

    fn flip(&mut self) {
        self.normal = -self.normal;
        for p in &mut self.points[..self.count] {
            p.id ^= 1 << 31;
        }
    }
}

/// A posed shape: shape centre `c`, rotation `q`.
#[derive(Clone, Copy, Debug)]
pub struct Posed {
    pub shape: Shape,
    pub c: Vec3,
    pub q: Quat,
}

/// Collide two posed shapes. Returns a manifold with `count == 0` when they are farther
/// apart than `speculative`.
pub fn collide(a: &Posed, b: &Posed, speculative: f32) -> RawManifold {
    let mut m = RawManifold::default();
    match (a.shape, b.shape) {
        (Shape::Sphere { radius: ra }, Shape::Sphere { radius: rb }) => sphere_sphere(a.c, ra, b.c, rb, speculative, &mut m),
        (Shape::Sphere { radius }, Shape::Box { half }) => sphere_box(a.c, radius, b.c, b.q, half, speculative, &mut m),
        (Shape::Box { half }, Shape::Sphere { radius }) => {
            sphere_box(b.c, radius, a.c, a.q, half, speculative, &mut m);
            m.flip();
        }
        (Shape::Box { half: ha }, Shape::Box { half: hb }) => box_box(a.c, a.q, ha, b.c, b.q, hb, speculative, &mut m),
        (_, Shape::Plane { normal, offset }) => {
            let (n, d) = world_plane(b, normal, offset);
            shape_plane(a, n, d, speculative, &mut m);
        }
        (Shape::Plane { normal, offset }, _) => {
            let (n, d) = world_plane(a, normal, offset);
            shape_plane(b, n, d, speculative, &mut m);
            m.flip();
        }
    }
    m
}

/// World plane `dot(n, x) <= d` of a posed plane shape.
#[inline]
pub fn world_plane(p: &Posed, normal: Vec3, offset: f32) -> (Vec3, f32) {
    let n = p.q * normal;
    (n, offset + n.dot(p.c))
}

/// Shape `a` against the solid half-space `dot(n, x) <= d` (normal A->B is `-n`).
pub fn shape_plane(a: &Posed, n: Vec3, d: f32, speculative: f32, m: &mut RawManifold) {
    m.normal = -n;
    match a.shape {
        Shape::Sphere { radius } => {
            let sep = n.dot(a.c) - d - radius;
            if sep <= speculative {
                m.push(RawPoint { point: a.c - n * (radius + 0.5 * sep), separation: sep, id: 0 });
            }
        }
        Shape::Box { half } => {
            let r = Mat3::from_quat(a.q);
            let mut buf = [RawPoint::default(); 8];
            let mut k = 0;
            for corner in 0..8u32 {
                let s = corner_signs(corner);
                let p = a.c + r * (half * s);
                let sep = n.dot(p) - d;
                if sep <= speculative {
                    buf[k] = RawPoint { point: p - n * (0.5 * sep), separation: sep, id: corner };
                    k += 1;
                }
            }
            reduce_points(&buf[..k], m.normal, m);
        }
        Shape::Plane { .. } => {}
    }
}

#[inline]
fn corner_signs(corner: u32) -> Vec3 {
    Vec3::new(
        if corner & 1 == 0 { -1.0 } else { 1.0 },
        if corner & 2 == 0 { -1.0 } else { 1.0 },
        if corner & 4 == 0 { -1.0 } else { 1.0 },
    )
}

fn sphere_sphere(ca: Vec3, ra: f32, cb: Vec3, rb: f32, speculative: f32, m: &mut RawManifold) {
    let d = cb - ca;
    let dist = d.length();
    let sep = dist - ra - rb;
    if sep > speculative {
        return;
    }
    let n = if dist > 1.0e-9 { d / dist } else { Vec3::Y };
    m.normal = n;
    m.push(RawPoint { point: ca + n * (ra + 0.5 * sep), separation: sep, id: 0 });
}

/// Sphere A against box B.
fn sphere_box(cs: Vec3, r: f32, cb: Vec3, qb: Quat, h: Vec3, speculative: f32, m: &mut RawManifold) {
    let local = qb.conjugate() * (cs - cb);
    let clamped = local.clamp(-h, h);
    let (n_out, surf, sep) = if local != clamped {
        let diff = local - clamped;
        let dist = diff.length();
        (diff / dist.max(1.0e-12), clamped, dist - r)
    } else {
        // Centre inside the box: push out through the nearest face.
        let gap = h - local.abs();
        let k = if gap.x <= gap.y && gap.x <= gap.z {
            0
        } else if gap.y <= gap.z {
            1
        } else {
            2
        };
        let mut n = Vec3::ZERO;
        let sgn = if local[k] >= 0.0 { 1.0 } else { -1.0 };
        n[k] = sgn;
        let mut s = local;
        s[k] = sgn * h[k];
        (n, s, -gap[k] - r)
    };
    if sep > speculative {
        return;
    }
    let nw = qb * n_out; // out of the box, towards the sphere
    let box_pt = cb + qb * surf;
    let sph_pt = cs - nw * r;
    m.normal = -nw; // sphere (A) -> box (B)
    m.push(RawPoint { point: (box_pt + sph_pt) * 0.5, separation: sep, id: 0 });
}

#[derive(Clone, Copy)]
struct ClipV {
    p: Vec3,
    tag: u32,
}

/// Oriented box A against oriented box B: SAT over the 15 axes, then face clipping (up to
/// 4 points) or a single edge-edge point.
#[allow(clippy::too_many_arguments)]
pub fn box_box(ca: Vec3, qa: Quat, ha: Vec3, cb: Vec3, qb: Quat, hb: Vec3, speculative: f32, m: &mut RawManifold) {
    let ra = Mat3::from_quat(qa);
    let rb = Mat3::from_quat(qb);
    let a = [ra.x_axis, ra.y_axis, ra.z_axis];
    let b = [rb.x_axis, rb.y_axis, rb.z_axis];
    let d = cb - ca;
    let mut r = [[0.0f32; 3]; 3];
    let mut ar = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[i].dot(b[j]);
            ar[i][j] = r[i][j].abs() + 1.0e-6;
        }
    }
    let ta = [d.dot(a[0]), d.dot(a[1]), d.dot(a[2])];
    let tb = [d.dot(b[0]), d.dot(b[1]), d.dot(b[2])];

    // Face axes of A.
    let mut fa = (f32::MIN, 0usize);
    for i in 0..3 {
        let rb_ = hb.x * ar[i][0] + hb.y * ar[i][1] + hb.z * ar[i][2];
        let sep = ta[i].abs() - (ha[i] + rb_);
        if sep > speculative {
            return;
        }
        if sep > fa.0 {
            fa = (sep, i);
        }
    }
    // Face axes of B.
    let mut fb = (f32::MIN, 0usize);
    for j in 0..3 {
        let ra_ = ha.x * ar[0][j] + ha.y * ar[1][j] + ha.z * ar[2][j];
        let sep = tb[j].abs() - (hb[j] + ra_);
        if sep > speculative {
            return;
        }
        if sep > fb.0 {
            fb = (sep, j);
        }
    }
    // Edge axes.
    let mut fe = (f32::MIN, 0usize, 0usize, Vec3::ZERO);
    for i in 0..3 {
        for j in 0..3 {
            let axis = a[i].cross(b[j]);
            let len = axis.length();
            if len < 1.0e-4 {
                continue;
            }
            let n = axis / len;
            let pa = ha.x * a[0].dot(n).abs() + ha.y * a[1].dot(n).abs() + ha.z * a[2].dot(n).abs();
            let pb = hb.x * b[0].dot(n).abs() + hb.y * b[1].dot(n).abs() + hb.z * b[2].dot(n).abs();
            let sep = d.dot(n).abs() - (pa + pb);
            if sep > speculative {
                return;
            }
            if sep > fe.0 {
                fe = (sep, i, j, n);
            }
        }
    }

    // Prefer faces (stable manifolds); prefer A's face over B's for ties.
    let face_tol = 0.98;
    let abs_tol = 0.001;
    let use_b = fb.0 > face_tol * fa.0 + abs_tol;
    let face_sep = if use_b { fb.0 } else { fa.0 };
    if fe.0 > face_tol * face_sep + abs_tol * 5.0 {
        edge_contact(ca, &a, ha, cb, &b, hb, d, fe.1, fe.2, fe.3, speculative, m);
        return;
    }
    if use_b {
        let j = fb.1;
        let s = if tb[j] >= 0.0 { -1.0 } else { 1.0 }; // reference normal from B towards A
        face_contact(cb, &b, hb, j, s, ca, &a, ha, speculative, m);
        m.flip();
        // `flip` set the A->B normal; mark reference-on-B ids (bit 31 set by flip).
    } else {
        let i = fa.1;
        let s = if ta[i] >= 0.0 { 1.0 } else { -1.0 };
        face_contact(ca, &a, ha, i, s, cb, &b, hb, speculative, m);
    }
}

/// Reference face `i` (sign `s`) of box R, incident box I. Normal is set R -> I.
#[allow(clippy::too_many_arguments)]
fn face_contact(
    cr: Vec3,
    ar: &[Vec3; 3],
    hr: Vec3,
    i: usize,
    s: f32,
    ci: Vec3,
    ai: &[Vec3; 3],
    hi: Vec3,
    speculative: f32,
    m: &mut RawManifold,
) {
    let n = ar[i] * s;
    // Incident face: most anti-parallel to n.
    let mut j = 0;
    let mut best = -1.0f32;
    for (k, ax) in ai.iter().enumerate() {
        let dd = ax.dot(n).abs();
        if dd > best {
            best = dd;
            j = k;
        }
    }
    let sj = if ai[j].dot(n) > 0.0 { -1.0 } else { 1.0 };
    let fc = ci + ai[j] * (sj * hi[j]);
    let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
    let u = ai[j1] * hi[j1];
    let v = ai[j2] * hi[j2];
    let mut poly = [ClipV { p: Vec3::ZERO, tag: 0 }; 16];
    poly[0] = ClipV { p: fc + u + v, tag: 0 };
    poly[1] = ClipV { p: fc - u + v, tag: 1 };
    poly[2] = ClipV { p: fc - u - v, tag: 2 };
    poly[3] = ClipV { p: fc + u - v, tag: 3 };
    let mut count = 4;
    let mut tmp = [ClipV { p: Vec3::ZERO, tag: 0 }; 16];
    let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
    // Side planes are pushed out slightly so that vertices lying exactly on them (aligned
    // stacks) are kept as the same feature every step instead of flickering between the
    // vertex and a clip point, which would defeat warm starting.
    let tol = 1.0e-3 * (1.0 + hr[i1].max(hr[i2]));
    let planes = [
        (ar[i1], ar[i1].dot(cr) + hr[i1] + tol),
        (-ar[i1], -ar[i1].dot(cr) + hr[i1] + tol),
        (ar[i2], ar[i2].dot(cr) + hr[i2] + tol),
        (-ar[i2], -ar[i2].dot(cr) + hr[i2] + tol),
    ];
    for (c, (pn, off)) in planes.iter().enumerate() {
        let mut out = 0;
        for k in 0..count {
            let p = poly[k];
            let q = poly[(k + 1) % count];
            let dp = pn.dot(p.p) - off;
            let dq = pn.dot(q.p) - off;
            if dp <= 0.0 && out < 16 {
                tmp[out] = p;
                out += 1;
            }
            if (dp <= 0.0) != (dq <= 0.0) && out < 16 {
                let t = dp / (dp - dq);
                let tag = 4 + ((c as u32) << 4) + ((p.tag * 5 + q.tag) & 15);
                tmp[out] = ClipV { p: p.p + (q.p - p.p) * t, tag };
                out += 1;
            }
        }
        count = out;
        poly[..count].copy_from_slice(&tmp[..count]);
        if count == 0 {
            return;
        }
    }
    let face_off = n.dot(cr) + hr[i];
    let base = (((i as u32) * 2 + (s > 0.0) as u32) << 20) | (((j as u32) * 2 + (sj > 0.0) as u32) << 14);
    let mut buf = [RawPoint::default(); 16];
    let mut k = 0;
    for v in &poly[..count] {
        let sep = n.dot(v.p) - face_off;
        if sep <= speculative {
            buf[k] = RawPoint { point: v.p - n * (0.5 * sep), separation: sep, id: base | v.tag };
            k += 1;
        }
    }
    m.normal = n;
    reduce_points(&buf[..k], n, m);
}

#[allow(clippy::too_many_arguments)]
fn edge_contact(
    ca: Vec3,
    a: &[Vec3; 3],
    ha: Vec3,
    cb: Vec3,
    b: &[Vec3; 3],
    hb: Vec3,
    d: Vec3,
    i: usize,
    j: usize,
    n: Vec3,
    speculative: f32,
    m: &mut RawManifold,
) {
    let n = if n.dot(d) < 0.0 { -n } else { n };
    let mut pa = ca;
    let mut sa = 0u32;
    for k in 0..3 {
        if k != i {
            let sg = if a[k].dot(n) >= 0.0 { 1.0 } else { -1.0 };
            pa += a[k] * (sg * ha[k]);
            sa = sa * 2 + (sg > 0.0) as u32;
        }
    }
    let mut pb = cb;
    let mut sb = 0u32;
    for k in 0..3 {
        if k != j {
            let sg = if b[k].dot(n) >= 0.0 { -1.0 } else { 1.0 };
            pb += b[k] * (sg * hb[k]);
            sb = sb * 2 + (sg > 0.0) as u32;
        }
    }
    let (ea, eb) = (a[i], b[j]);
    let rr = pb - pa;
    let ab = ea.dot(eb);
    let denom = 1.0 - ab * ab;
    let (ar, br) = (ea.dot(rr), eb.dot(rr));
    let (mut s, mut t) = if denom > 1.0e-6 { ((ar - ab * br) / denom, (ab * ar - br) / denom) } else { (0.0, 0.0) };
    s = s.clamp(-ha[i], ha[i]);
    t = t.clamp(-hb[j], hb[j]);
    let qa = pa + ea * s;
    let qb = pb + eb * t;
    let sep = (qb - qa).dot(n);
    if sep > speculative {
        return;
    }
    m.normal = n;
    let id = (1 << 30) | ((i as u32 * 3 + j as u32) << 8) | (sa << 4) | sb;
    m.push(RawPoint { point: (qa + qb) * 0.5, separation: sep, id });
}

/// Keep at most four points: the deepest, the farthest from it, then the two that span the
/// largest area on either side (Gregorius-style reduction).
pub fn reduce_points(pts: &[RawPoint], n: Vec3, m: &mut RawManifold) {
    m.count = 0;
    if pts.len() <= MAX_POINTS {
        for p in pts {
            m.push(*p);
        }
        return;
    }
    let mut i0 = 0;
    for (k, p) in pts.iter().enumerate() {
        if p.separation < pts[i0].separation {
            i0 = k;
        }
    }
    let p0 = pts[i0].point;
    let mut i1 = usize::MAX;
    let mut best = -1.0f32;
    for (k, p) in pts.iter().enumerate() {
        let dd = p.point.distance_squared(p0);
        if k != i0 && dd > best {
            best = dd;
            i1 = k;
        }
    }
    let p1 = pts[i1].point;
    let (mut i2, mut i3) = (usize::MAX, usize::MAX);
    let (mut amax, mut amin) = (0.0f32, 0.0f32);
    for (k, p) in pts.iter().enumerate() {
        if k == i0 || k == i1 {
            continue;
        }
        let area = n.dot((p1 - p0).cross(p.point - p0));
        if area > amax {
            amax = area;
            i2 = k;
        }
        if area < amin {
            amin = area;
            i3 = k;
        }
    }
    for k in [i0, i1, i2, i3] {
        if k != usize::MAX {
            m.push(pts[k]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posed(shape: Shape, c: Vec3, q: Quat) -> Posed {
        Posed { shape, c, q }
    }

    #[test]
    fn resting_box_on_box_gives_four_face_points() {
        let h = Vec3::splat(0.5);
        let a = posed(Shape::Box { half: h }, Vec3::ZERO, Quat::IDENTITY);
        let b = posed(Shape::Box { half: h }, Vec3::new(0.1, 0.995, 0.05), Quat::from_rotation_y(0.2));
        let m = collide(&a, &b, 0.02);
        assert_eq!(m.count, 4);
        assert!((m.normal - Vec3::Y).length() < 1.0e-4, "normal {:?}", m.normal);
        for p in &m.points[..4] {
            assert!((p.separation + 0.005).abs() < 1.0e-4, "sep {}", p.separation);
            assert!((p.point.y - 0.4975).abs() < 1.0e-3);
        }
        // Same configuration seen from the other side flips the normal, keeps the points.
        let m2 = collide(&b, &a, 0.02);
        assert_eq!(m2.count, 4);
        assert!((m2.normal + Vec3::Y).length() < 1.0e-4);
    }

    #[test]
    fn edge_edge_and_separated_and_spheres() {
        let h = Vec3::splat(0.5);
        let a = posed(Shape::Box { half: h }, Vec3::ZERO, Quat::from_rotation_z(std::f32::consts::FRAC_PI_4));
        let b = posed(
            Shape::Box { half: h },
            Vec3::new(0.0, 2.0f32.sqrt() - 0.01, 0.0),
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_4),
        );
        let m = collide(&a, &b, 0.02);
        assert_eq!(m.count, 1);
        assert!(m.normal.y > 0.99 && (m.points[0].separation + 0.01).abs() < 1.0e-3, "{m:?}");
        let far = posed(Shape::Box { half: h }, Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY);
        assert_eq!(collide(&a, &far, 0.02).count, 0);

        let s = posed(Shape::Sphere { radius: 0.5 }, Vec3::new(0.0, 0.99, 0.0), Quat::IDENTITY);
        let bx = posed(Shape::Box { half: h }, Vec3::ZERO, Quat::IDENTITY);
        let m = collide(&s, &bx, 0.02);
        assert_eq!(m.count, 1);
        assert!((m.normal + Vec3::Y).length() < 1.0e-5 && (m.points[0].separation + 0.01).abs() < 1.0e-5);
        let m = collide(&bx, &s, 0.02);
        assert!((m.normal - Vec3::Y).length() < 1.0e-5);

        let plane = posed(Shape::Plane { normal: Vec3::Y, offset: 0.0 }, Vec3::ZERO, Quat::IDENTITY);
        let bx = posed(Shape::Box { half: h }, Vec3::new(0.0, 0.49, 0.0), Quat::IDENTITY);
        let m = collide(&bx, &plane, 0.02);
        assert_eq!(m.count, 4);
        assert!((m.normal + Vec3::Y).length() < 1.0e-6);
        assert!((m.points[0].separation + 0.01).abs() < 1.0e-5);
    }
}
