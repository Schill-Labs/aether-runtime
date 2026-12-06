//! USD `xformOp` evaluation and stage-to-engine basis conversion (Y-up, metres, right-handed).

use glam::{Mat4, Quat, Vec3, Vec4};

use crate::layer::{PrimSpec, UpAxis, Value};

/// Basis conversion from a USD stage's `upAxis` and `metersPerUnit` to Aether's
/// engine convention (Y-up, right-handed, metres).
#[derive(Clone, Copy, Debug)]
pub struct StageBasis {
    pub up_axis: UpAxis,
    pub meters_per_unit: f64,
    /// Orthonormal rotation matrix (det = +1) mapping stage axes into Y-up.
    pub axes: Mat4,
}

impl StageBasis {
    pub fn new(up_axis: UpAxis, meters_per_unit: f64) -> Self {
        let meters = if meters_per_unit.is_finite() && meters_per_unit > 0.0 {
            meters_per_unit
        } else {
            0.01
        };
        // Columns are the images of stage +X, +Y, +Z in engine Y-up space (det = +1):
        // - Y-up: (x, y, z) -> (x, y, z)
        // - Z-up: (x, y, z) -> (x, z, -y)   (matches Mat3::from_rotation_x(-FRAC_PI_2) & aether-fbx)
        // - X-up: (x, y, z) -> (-y, x, z)   (matches Mat3::from_rotation_z(FRAC_PI_2) & aether-fbx)
        let (cx, cy, cz) = match up_axis {
            UpAxis::Y => (Vec3::X, Vec3::Y, Vec3::Z),
            UpAxis::Z => (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            UpAxis::X => (Vec3::Y, Vec3::NEG_X, Vec3::Z),
        };
        let axes = Mat4::from_cols(cx.extend(0.0), cy.extend(0.0), cz.extend(0.0), Vec4::W);
        Self {
            up_axis,
            meters_per_unit: meters,
            axes,
        }
    }

    /// Matrix transforming a stage-space point directly into engine Y-up metres.
    pub fn stage_to_engine(&self) -> Mat4 {
        self.axes * Mat4::from_scale(Vec3::splat(self.meters_per_unit as f32))
    }

    /// Conjugate a stage-space transform matrix into engine Y-up metres:
    /// `M' = C * S * M * S^-1 * C^T`.
    pub fn convert_matrix(&self, m: Mat4) -> Mat4 {
        let s = self.meters_per_unit as f32;
        if !s.is_finite() || s <= 0.0 {
            return self.axes * m * self.axes.transpose();
        }
        let scale = Mat4::from_scale(Vec3::splat(s));
        let inv = Mat4::from_scale(Vec3::splat(1.0 / s));
        self.axes * scale * m * inv * self.axes.transpose()
    }

    /// Convert a stage-space translation vector into engine Y-up metres.
    pub fn convert_translation(&self, t: [f32; 3]) -> [f32; 3] {
        let v = Vec3::from_array(t) * (self.meters_per_unit as f32);
        self.axes.transform_vector3(v).to_array()
    }

    /// Convert a stage-space unit quaternion (xyzw) into engine Y-up space.
    pub fn convert_quat_xyzw(&self, q: Quat) -> Quat {
        let q_basis = Quat::from_mat4(&self.axes);
        (q_basis * q * q_basis.inverse()).normalize()
    }

    /// Permute a stage-space scale vector into engine Y-up axes.
    pub fn convert_scale(&self, s: [f32; 3]) -> [f32; 3] {
        match self.up_axis {
            UpAxis::Y => s,
            UpAxis::Z => [s[0], s[2], s[1]],
            UpAxis::X => [s[1], s[0], s[2]],
        }
    }
}

/// Convert a USD row-vector 4x4 matrix (`rows[r][c]`, translation in `rows[3][0..3]`)
/// into a column-vector `glam::Mat4` (`M_col = M_usd^T`).
pub fn usd_matrix_to_glam(rows: &[[f64; 4]; 4]) -> Mat4 {
    let cols = [
        [
            rows[0][0] as f32,
            rows[0][1] as f32,
            rows[0][2] as f32,
            rows[0][3] as f32,
        ],
        [
            rows[1][0] as f32,
            rows[1][1] as f32,
            rows[1][2] as f32,
            rows[1][3] as f32,
        ],
        [
            rows[2][0] as f32,
            rows[2][1] as f32,
            rows[2][2] as f32,
            rows[2][3] as f32,
        ],
        [
            rows[3][0] as f32,
            rows[3][1] as f32,
            rows[3][2] as f32,
            rows[3][3] as f32,
        ],
    ];
    Mat4::from_cols_array_2d(&cols)
}

/// Convert a USD `(real, i, j, k)` quaternion to a normalized `glam::Quat`.
pub fn usd_quat_wxyz_to_glam(wxyz: [f64; 4]) -> Quat {
    let q = Quat::from_xyzw(
        wxyz[1] as f32,
        wxyz[2] as f32,
        wxyz[3] as f32,
        wxyz[0] as f32,
    );
    if q.length_squared() > 1e-12 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Safely invert a `Mat4`, returning identity on singular or non-finite matrices.
pub fn safe_inverse(m: Mat4) -> Mat4 {
    let d = m.determinant();
    if !d.is_finite() || d.abs() < 1e-12 {
        Mat4::IDENTITY
    } else {
        m.inverse()
    }
}

/// Decompose a `Mat4` into `(translation, rotation_xyzw, scale)`.
pub fn decompose_trs(m: Mat4) -> ([f32; 3], [f32; 4], [f32; 3]) {
    if !m.is_finite() || m.determinant().abs() < 1e-12 {
        return ([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]);
    }
    let (s, r, t) = m.to_scale_rotation_translation();
    let q = if r.length_squared() > 1e-12 {
        r.normalize()
    } else {
        Quat::IDENTITY
    };
    (t.to_array(), [q.x, q.y, q.z, q.w], s.to_array())
}

/// Evaluate a prim's local transform matrix (in stage space, column-vector `glam::Mat4`)
/// and whether `!resetXformStack!` was specified.
pub fn eval_local_xform(prim: &PrimSpec, eval_time: Option<f64>) -> (Mat4, bool) {
    let order = prim
        .attr("xformOpOrder")
        .and_then(|a| a.sample(eval_time))
        .and_then(Value::to_string_vec)
        .unwrap_or_default();

    let mut mat = Mat4::IDENTITY;
    let mut reset_stack = false;

    for raw_op in &order {
        if raw_op == "!resetXformStack!" {
            reset_stack = true;
            continue;
        }
        let (invert, attr_name) = match raw_op.strip_prefix("!invert!") {
            Some(rest) => (true, rest),
            None => (false, raw_op.as_str()),
        };
        let Some(attr) = prim.attr(attr_name) else {
            continue;
        };
        let Some(val) = attr.value_at_start(eval_time) else {
            continue;
        };
        let Some(op_mat) = eval_xform_op(attr_name, val) else {
            continue;
        };
        let step = if invert { safe_inverse(op_mat) } else { op_mat };
        // In USD row-vector convention, earlier entries in `xformOpOrder` sit closer to parent
        // space (`M_local_usd = M_last * ... * M_first`), so in column-vector `glam`:
        // `M_local_col = M_first^T * ... * M_last^T` (left-to-right multiplication).
        mat *= step;
    }

    (mat, reset_stack)
}

fn eval_xform_op(attr_name: &str, val: &Value) -> Option<Mat4> {
    // Strip `xformOp:` prefix and optional `:suffix` (e.g. `xformOp:translate:pivot` -> `translate`).
    let rest = attr_name.strip_prefix("xformOp:")?;
    let op_kind = rest.split(':').next()?;

    match op_kind {
        "translate" => {
            let v = val.as_vec3_f32()?;
            Some(Mat4::from_translation(Vec3::from_array(v)))
        }
        "scale" => {
            let v = val.as_vec3_f32()?;
            Some(Mat4::from_scale(Vec3::from_array(v)))
        }
        "rotateX" => {
            let deg = val.as_f32()?;
            Some(Mat4::from_rotation_x(deg.to_radians()))
        }
        "rotateY" => {
            let deg = val.as_f32()?;
            Some(Mat4::from_rotation_y(deg.to_radians()))
        }
        "rotateZ" => {
            let deg = val.as_f32()?;
            Some(Mat4::from_rotation_z(deg.to_radians()))
        }
        // In OpenUSD `UsdGeomXformOp`, for all 6 `rotateABC` triples, vector elements are ALWAYS
        // `(rx, ry, rz)` in degrees around X, Y, Z respectively, and axis A is applied first (most
        // local), then B, then C (`Rc * Rb * Ra` in column-vector multiplication).
        "rotateXYZ" => {
            let [x, y, z] = val.as_vec3_f32()?;
            Some(
                Mat4::from_rotation_z(z.to_radians())
                    * Mat4::from_rotation_y(y.to_radians())
                    * Mat4::from_rotation_x(x.to_radians()),
            )
        }
        "rotateXZY" => {
            let [x, y, z] = val.as_vec3_f32()?;
            Some(
                Mat4::from_rotation_y(y.to_radians())
                    * Mat4::from_rotation_z(z.to_radians())
                    * Mat4::from_rotation_x(x.to_radians()),
            )
        }
        "rotateYXZ" => {
            let [x, y, z] = val.as_vec3_f32()?;
            Some(
                Mat4::from_rotation_z(z.to_radians())
                    * Mat4::from_rotation_x(x.to_radians())
                    * Mat4::from_rotation_y(y.to_radians()),
            )
        }
        "rotateYZX" => {
            let [x, y, z] = val.as_vec3_f32()?;
            Some(
                Mat4::from_rotation_x(x.to_radians())
                    * Mat4::from_rotation_z(z.to_radians())
                    * Mat4::from_rotation_y(y.to_radians()),
            )
        }
        "rotateZXY" => {
            let [x, y, z] = val.as_vec3_f32()?;
            Some(
                Mat4::from_rotation_y(y.to_radians())
                    * Mat4::from_rotation_x(x.to_radians())
                    * Mat4::from_rotation_z(z.to_radians()),
            )
        }
        "rotateZYX" => {
            let [x, y, z] = val.as_vec3_f32()?;
            Some(
                Mat4::from_rotation_x(x.to_radians())
                    * Mat4::from_rotation_y(y.to_radians())
                    * Mat4::from_rotation_z(z.to_radians()),
            )
        }
        "orient" => {
            let q = usd_quat_wxyz_to_glam(val.as_quat_wxyz()?);
            Some(Mat4::from_quat(q))
        }
        "transform" => {
            let m = val.as_matrix4()?;
            Some(usd_matrix_to_glam(&m))
        }
        _ => None,
    }
}
