//! FBX local transform (pivots, pre/post rotation) and GlobalSettings axis/unit conversion.
//! Target space is metres, Y up, right-handed.

use glam::{EulerRot, Mat4, Quat, Vec3};

/// One FBX second, in the SDK's KTime ticks.
pub(crate) const FBX_TICKS_PER_SECOND: f64 = 46_186_158_000.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Basis {
    pub meters_per_unit: f64,
    /// Orthonormal change of basis from file axes to Y-up. Inverse is the transpose.
    pub axes: Mat4,
}

pub(crate) fn basis(unit_scale_factor: f64, up_axis: i32, up_sign: i32) -> Basis {
    let meters = if unit_scale_factor.is_finite() && unit_scale_factor > 0.0 {
        unit_scale_factor / 100.0
    } else {
        0.01
    };
    let sign = if up_sign < 0 { -1.0 } else { 1.0 };
    // Columns are the images of file X, Y, Z. det = +1.
    let (cx, cy, cz) = match up_axis {
        0 if sign > 0.0 => (Vec3::Y, Vec3::NEG_X, Vec3::Z),
        0 => (Vec3::NEG_Y, Vec3::X, Vec3::Z),
        2 if sign > 0.0 => (Vec3::X, Vec3::NEG_Z, Vec3::Y),
        2 => (Vec3::X, Vec3::Z, Vec3::NEG_Y),
        _ if sign > 0.0 => (Vec3::X, Vec3::Y, Vec3::Z),
        _ => (Vec3::X, Vec3::NEG_Y, Vec3::NEG_Z),
    };
    let axes = Mat4::from_cols(
        cx.extend(0.0),
        cy.extend(0.0),
        cz.extend(0.0),
        glam::Vec4::W,
    );
    Basis {
        meters_per_unit: meters,
        axes,
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Xform {
    pub translation: [f64; 3],
    pub rotation_deg: [f64; 3],
    pub rotation_order: i32,
    pub scale: [f64; 3],
    pub pre_rotation_deg: [f64; 3],
    pub post_rotation_deg: [f64; 3],
    pub rotation_offset: [f64; 3],
    pub rotation_pivot: [f64; 3],
    pub scaling_offset: [f64; 3],
    pub scaling_pivot: [f64; 3],
    pub geometric_translation: [f64; 3],
    pub geometric_rotation_deg: [f64; 3],
    pub geometric_scale: [f64; 3],
}

impl Default for Xform {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            rotation_deg: [0.0; 3],
            rotation_order: 0,
            scale: [1.0; 3],
            pre_rotation_deg: [0.0; 3],
            post_rotation_deg: [0.0; 3],
            rotation_offset: [0.0; 3],
            rotation_pivot: [0.0; 3],
            scaling_offset: [0.0; 3],
            scaling_pivot: [0.0; 3],
            geometric_translation: [0.0; 3],
            geometric_rotation_deg: [0.0; 3],
            geometric_scale: [1.0; 3],
        }
    }
}

fn euler(order: i32, deg: [f64; 3]) -> Mat4 {
    let r = deg.map(|d| (d as f32).to_radians());
    // shortcut: RotationOrder 6 (spherical) is evaluated as XYZ; upgrade if a file uses it.
    let rot = match order {
        1 => EulerRot::XZY,
        2 => EulerRot::YZX,
        3 => EulerRot::YXZ,
        4 => EulerRot::ZXY,
        5 => EulerRot::ZYX,
        _ => EulerRot::XYZ,
    };
    Mat4::from_quat(Quat::from_euler(rot, r[0], r[1], r[2]))
}

fn vec3(v: [f64; 3]) -> Vec3 {
    Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
}

/// FBX `T * Roff * Rp * Rpre * R * Rpost^-1 * Rp^-1 * Soff * Sp * S * Sp^-1`.
/// Pre/post rotations are XYZ; `Lcl Rotation` uses `RotationOrder`.
pub(crate) fn local_matrix(x: &Xform) -> Mat4 {
    let t = Mat4::from_translation(vec3(x.translation));
    let roff = Mat4::from_translation(vec3(x.rotation_offset));
    let rp = Mat4::from_translation(vec3(x.rotation_pivot));
    let rpre = euler(0, x.pre_rotation_deg);
    let r = euler(x.rotation_order, x.rotation_deg);
    let rpost = euler(0, x.post_rotation_deg);
    let rp_inv = Mat4::from_translation(-vec3(x.rotation_pivot));
    let soff = Mat4::from_translation(vec3(x.scaling_offset));
    let sp = Mat4::from_translation(vec3(x.scaling_pivot));
    let s = Mat4::from_scale(vec3(x.scale));
    let sp_inv = Mat4::from_translation(-vec3(x.scaling_pivot));
    let rpost_inv = safe_inverse(rpost);
    t * roff * rp * rpre * r * rpost_inv * rp_inv * soff * sp * s * sp_inv
}

pub(crate) fn geometric_matrix(t: [f64; 3], r_deg: [f64; 3], s: [f64; 3], order: i32) -> Mat4 {
    Mat4::from_translation(vec3(t)) * euler(order, r_deg) * Mat4::from_scale(vec3(s))
}

pub(crate) fn safe_inverse(m: Mat4) -> Mat4 {
    let d = m.determinant();
    if !d.is_finite() || d.abs() < 1.0e-12 {
        Mat4::IDENTITY
    } else {
        m.inverse()
    }
}

/// `M' = C * S * M * S^-1 * C^-1` with `S` the centimetre-to-metre scale.
pub(crate) fn convert_matrix(m: Mat4, b: &Basis) -> Mat4 {
    let s = b.meters_per_unit as f32;
    if !s.is_finite() || s <= 0.0 {
        return b.axes * m * b.axes.transpose();
    }
    let scale = Mat4::from_scale(Vec3::splat(s));
    let inv = Mat4::from_scale(Vec3::splat(1.0 / s));
    b.axes * scale * m * inv * b.axes.transpose()
}

pub(crate) fn convert_point(p: [f64; 3], b: &Basis) -> [f32; 3] {
    let s = Vec3::new(
        (p[0] * b.meters_per_unit) as f32,
        (p[1] * b.meters_per_unit) as f32,
        (p[2] * b.meters_per_unit) as f32,
    );
    b.axes.transform_point3(s).to_array()
}

pub(crate) fn convert_dir(d: [f64; 3], b: &Basis) -> [f32; 3] {
    let v = b
        .axes
        .transform_vector3(Vec3::new(d[0] as f32, d[1] as f32, d[2] as f32));
    v.try_normalize().unwrap_or(Vec3::Y).to_array()
}

pub(crate) fn trs_matrix(t: [f32; 3], q: [f32; 4], s: [f32; 3]) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::from_array(s),
        Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize(),
        Vec3::from_array(t),
    )
}

pub(crate) fn decompose(m: Mat4) -> ([f32; 3], [f32; 4], [f32; 3]) {
    let (s, r, t) = m.to_scale_rotation_translation();
    let q = r.normalize();
    (
        t.to_array(),
        [q.x, q.y, q.z, q.w],
        [s.x.abs(), s.y.abs(), s.z.abs()],
    )
}

pub(crate) fn mat_from_fbx(values: &[f64]) -> Mat4 {
    let mut c = [0.0f32; 16];
    for (i, v) in values.iter().take(16).enumerate() {
        c[i] = *v as f32;
    }
    Mat4::from_cols_array(&c)
}
