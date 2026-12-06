//! Canonical Look-Dev Calibration Stage scene builder, turntable camera maths, and validator.
//!
//! Emits a lossless `aether_scene v1` document loadable by `aether_core::world_doc::UnifiedScene::from_aether_text`
//! (`scenes/lookdev_stage.aether`), containing:
//! - Calibration sphere triad: Chrome (`metallic=1.0, roughness=0.04`), 18% Middle Grey (`0.18` linear),
//!   90% Diffuse White (`0.90` linear), plus 3.1% Matte Black (`0.031` linear).
//! - 10-sphere Metallic/Roughness PBR calibration ramp (5 dielectric + 5 conductor across roughness `0.1..0.9`).
//! - Full 24-patch Macbeth / X-Rite ColorChecker Classic chart mounted on a matte neutral frame.
//! - 4 Shader-model material test cards (`StandardPbr`, `SubsurfaceSkin`, `Clearcoat`, `ConductorGold`).
//! - 1.80 m human-scale articulated mannequin placeholder (Y-up, base-center pivot at origin).
//! - Neutral 5600 K 3-point look-dev lighting rig + deterministic turntable orbit camera.

use crate::color::{
    CHROME_ALBEDO_LINEAR, CHROME_ROUGHNESS, DIFFUSE_BLACK_LINEAR, DIFFUSE_WHITE_LINEAR, MACBETH_24,
    MIDDLE_GREY_LINEAR,
};
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Deterministic orbit specification for the look-dev turntable camera.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurntableCameraSpec {
    /// Horizontal orbit radius around the look-dev stage center in meters.
    pub radius_m: f64,
    /// Camera eye height above stage floor (`y = 0`) in meters.
    pub height_m: f64,
    /// Orbit look-at target point in world meters.
    pub target_m: [f64; 3],
    /// Constant turntable orbit angular speed in degrees per second.
    pub angular_speed_deg_s: f64,
    /// Initial azimuth angle at `t = 0` in degrees (`0` = +Z).
    pub start_azimuth_deg: f64,
    /// Vertical field of view in degrees (`40.0°` matches `public/scenes/photoreal_studio.json`).
    pub fov_deg: f64,
    /// Near clip plane in meters.
    pub znear_m: f64,
    /// Far clip plane in meters.
    pub zfar_m: f64,
}

impl Default for TurntableCameraSpec {
    fn default() -> Self {
        Self {
            radius_m: 4.2,
            height_m: 1.55,
            target_m: [0.0, 1.05, 0.0],
            angular_speed_deg_s: 18.0,
            start_azimuth_deg: 25.0,
            fov_deg: 40.0,
            znear_m: 0.1,
            zfar_m: 150.0,
        }
    }
}

/// Evaluated world-space camera pose on the turntable orbit at time `t_sec`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurntablePose {
    /// Camera eye position in world meters.
    pub eye_m: [f64; 3],
    /// Camera look-at target in world meters.
    pub target_m: [f64; 3],
    /// Unit quaternion `[x, y, z, w]` orienting local `-Z` toward `target_m` with Y-up.
    pub rotation_xyzw: [f64; 4],
    /// Current orbit azimuth in degrees wrapped to `[0, 360)`.
    pub azimuth_deg: f64,
}

impl TurntableCameraSpec {
    /// Deterministically evaluate camera position and look-at quaternion at elapsed time `t_sec`.
    pub fn evaluate_pose(&self, t_sec: f64) -> TurntablePose {
        let az_deg = (self.start_azimuth_deg + self.angular_speed_deg_s * t_sec).rem_euclid(360.0);
        let az_rad = az_deg.to_radians();
        let eye = [
            self.target_m[0] + self.radius_m * az_rad.sin(),
            self.height_m,
            self.target_m[2] + self.radius_m * az_rad.cos(),
        ];
        let rot = look_at_quat_rh(eye, self.target_m, [0.0, 1.0, 0.0]);
        TurntablePose {
            eye_m: eye,
            target_m: self.target_m,
            rotation_xyzw: rot,
            azimuth_deg: az_deg,
        }
    }
}

/// Right-handed Y-up look-at orientation quaternion `[x, y, z, w]` (camera looks down local `-Z`).
fn look_at_quat_rh(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> [f64; 4] {
    let f = normalize3([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let r = normalize3(cross3(f, up));
    let u = cross3(r, f);
    // Rotation matrix columns: +X = r, +Y = u, +Z = -f (so local -Z aligns with +f).
    let m00 = r[0];
    let m01 = u[0];
    let m02 = -f[0];
    let m10 = r[1];
    let m11 = u[1];
    let m12 = -f[1];
    let m20 = r[2];
    let m21 = u[2];
    let m22 = -f[2];

    let trace = m00 + m11 + m22;
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        ((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        (0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        ((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        ((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
    };
    let len = (x * x + y * y + z * z + w * w).sqrt().max(1.0e-12);
    [x / len, y / len, z / len, w / len]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1.0e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, -1.0]
    }
}

/// Required named calibration entities checked by [`validate_lookdev_stage_aether`].
pub const REQUIRED_STAGE_ENTITIES: &[&str] = &[
    "TurntableCamera",
    "GroundCyclorama",
    "Sphere_Chrome",
    "Sphere_Grey18",
    "Sphere_DiffuseWhite",
    "Sphere_MatteBlack",
    "ColorChecker_Frame",
    "Card_DielectricNeutral",
    "Card_ConductorGold",
    "Card_SubsurfaceSkin",
    "Card_ClearcoatPaint",
    "Mannequin_Root",
    "Mannequin_Torso",
    "Mannequin_Head",
    "KeyLight_5600K",
    "FillLight_6500K",
    "RimLight_6000K",
];

struct MatSpec {
    id: u64,
    name: String,
    preset: String,
    shader_model: &'static str,
    base_color: [f64; 4],
    metallic: f64,
    roughness: f64,
    sss_color: [f64; 3],
    sss_strength: f64,
    clearcoat: f64,
    clearcoat_roughness: f64,
}

impl MatSpec {
    fn standard(
        id: u64,
        name: impl Into<String>,
        rgb: [f64; 3],
        metallic: f64,
        roughness: f64,
    ) -> Self {
        let name = name.into();
        Self {
            id,
            preset: name.clone(),
            name,
            shader_model: "StandardPbr",
            base_color: [rgb[0], rgb[1], rgb[2], 1.0],
            metallic,
            roughness,
            sss_color: [0.0, 0.0, 0.0],
            sss_strength: 0.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.08,
        }
    }
}

/// Generate the canonical deterministic `aether_scene v1` look-dev calibration stage (`scenes/lookdev_stage.aether`).
pub fn generate_lookdev_stage_aether(cam: &TurntableCameraSpec) -> String {
    let mut mats: Vec<MatSpec> = Vec::new();
    let mut next_mat = 1u64;
    let mut push_mat = |m: MatSpec| -> u64 {
        let id = m.id;
        mats.push(m);
        id
    };

    let m_floor = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_cyclorama_grey18",
        [MIDDLE_GREY_LINEAR; 3],
        0.0,
        0.88,
    ));
    next_mat += 1;
    let m_chrome = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_chrome_sphere",
        CHROME_ALBEDO_LINEAR,
        1.0,
        CHROME_ROUGHNESS,
    ));
    next_mat += 1;
    let m_grey18 = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_grey18_sphere",
        [MIDDLE_GREY_LINEAR; 3],
        0.0,
        0.92,
    ));
    next_mat += 1;
    let m_white90 = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_diffuse_white90",
        [DIFFUSE_WHITE_LINEAR; 3],
        0.0,
        0.95,
    ));
    next_mat += 1;
    let m_black03 = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_matte_black03",
        [DIFFUSE_BLACK_LINEAR; 3],
        0.0,
        0.95,
    ));
    next_mat += 1;
    let m_mannequin = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_mannequin_clay",
        [0.24, 0.24, 0.24],
        0.0,
        0.62,
    ));
    next_mat += 1;
    let m_mannequin_visor = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_mannequin_visor",
        [0.06, 0.07, 0.08],
        0.0,
        0.12,
    ));
    next_mat += 1;
    let m_card_gold = push_mat(MatSpec::standard(
        next_mat,
        "lookdev_card_conductor_gold",
        [0.944, 0.776, 0.373],
        1.0,
        0.18,
    ));
    next_mat += 1;
    let mut sss_mat = MatSpec::standard(
        next_mat,
        "lookdev_card_subsurface_skin",
        [0.52, 0.31, 0.23],
        0.0,
        0.44,
    );
    sss_mat.shader_model = "SubsurfaceSkin";
    sss_mat.sss_color = [0.85, 0.28, 0.16];
    sss_mat.sss_strength = 0.65;
    let m_card_skin = push_mat(sss_mat);
    next_mat += 1;
    let mut cc_mat = MatSpec::standard(
        next_mat,
        "lookdev_card_clearcoat_paint",
        [0.62, 0.06, 0.05],
        0.15,
        0.38,
    );
    cc_mat.shader_model = "Clearcoat";
    cc_mat.clearcoat = 1.0;
    cc_mat.clearcoat_roughness = 0.05;
    let m_card_clearcoat = push_mat(cc_mat);
    next_mat += 1;

    // 5 dielectric + 5 metallic roughness ramp materials (roughness = 0.1, 0.3, 0.5, 0.7, 0.9)
    let mut ramp_diel_mats = [0u64; 5];
    let mut ramp_metal_mats = [0u64; 5];
    for (i, &r) in [0.1_f64, 0.3, 0.5, 0.7, 0.9].iter().enumerate() {
        ramp_diel_mats[i] = push_mat(MatSpec::standard(
            next_mat,
            format!("lookdev_ramp_dielectric_r{:02}", (r * 100.0).round() as u32),
            [MIDDLE_GREY_LINEAR; 3],
            0.0,
            r,
        ));
        next_mat += 1;
        ramp_metal_mats[i] = push_mat(MatSpec::standard(
            next_mat,
            format!("lookdev_ramp_metal_r{:02}", (r * 100.0).round() as u32),
            [0.86, 0.87, 0.89],
            1.0,
            r,
        ));
        next_mat += 1;
    }

    // 24 Macbeth ColorChecker Classic patch materials
    let mut macbeth_mats = [0u64; 24];
    for (idx, patch) in MACBETH_24.iter().enumerate() {
        let mut slug = String::new();
        let mut prev_us = false;
        for c in patch.name.to_ascii_lowercase().chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c);
                prev_us = false;
            } else if !prev_us && !slug.is_empty() {
                slug.push('_');
                prev_us = true;
            }
        }
        let slug = slug.trim_end_matches('_');
        macbeth_mats[idx] = push_mat(MatSpec::standard(
            next_mat,
            format!("macbeth_{:02}_{slug}", patch.index),
            patch.linear_rgb(),
            0.0,
            0.92,
        ));
        next_mat += 1;
    }

    // Count entities deterministically before emitting header.
    let mut entities_buf = String::new();
    let mut eid = 1u64;

    // Entity 1: TurntableCamera
    let pose0 = cam.evaluate_pose(0.0);
    let _ = writeln!(
        entities_buf,
        "entity {eid} \"TurntableCamera\" {{\n  parent = none\n  visible = true\n  t = [{:.4}, {:.4}, {:.4}]\n  r = [{:.6}, {:.6}, {:.6}, {:.6}]\n  s = [1.0, 1.0, 1.0]\n  tags = [\"lookdev\", \"turntable_camera\"]\n  camera {{\n    fov_deg = {:.2}\n    znear = {:.3}\n    zfar = {:.1}\n    aperture = 0.0\n    focus_distance = {:.2}\n    exposure = 1.0\n    is_primary = true\n  }}\n  script {{\n    script_id = \"lookdev_turntable_orbit\"\n    enabled = true\n    var \"angular_speed_deg_s\" = {:.2}\n    var \"height_m\" = {:.3}\n    var \"radius_m\" = {:.3}\n    var \"start_azimuth_deg\" = {:.2}\n    var \"target_x_m\" = {:.3}\n    var \"target_y_m\" = {:.3}\n    var \"target_z_m\" = {:.3}\n  }}\n}}",
        pose0.eye_m[0],
        pose0.eye_m[1],
        pose0.eye_m[2],
        pose0.rotation_xyzw[0],
        pose0.rotation_xyzw[1],
        pose0.rotation_xyzw[2],
        pose0.rotation_xyzw[3],
        cam.fov_deg,
        cam.znear_m,
        cam.zfar_m,
        cam.radius_m,
        cam.angular_speed_deg_s,
        cam.height_m,
        cam.radius_m,
        cam.start_azimuth_deg,
        cam.target_m[0],
        cam.target_m[1],
        cam.target_m[2],
    );
    eid += 1;

    // 3-Point Neutral Calibration Rig Lights (aimed exactly at stage center [0, 1.0, 0])
    let stage_center = [0.0, 1.0, 0.0];
    let key_pos = [2.4, 2.8, 2.6];
    let fill_pos = [-2.8, 1.8, 2.2];
    let rim_pos = [-1.2, 2.6, -2.8];
    write_light_entity(
        &mut entities_buf,
        &mut eid,
        "KeyLight_5600K",
        key_pos,
        look_at_quat_rh(key_pos, stage_center, [0.0, 1.0, 0.0]),
        "Area",
        [1.0, 0.96, 0.91],
        3.2,
        16.0,
        0.0,
        0.0,
        true,
        5600.0,
        [1.2, 1.2],
        &["lookdev", "key_light"],
    );
    write_light_entity(
        &mut entities_buf,
        &mut eid,
        "FillLight_6500K",
        fill_pos,
        look_at_quat_rh(fill_pos, stage_center, [0.0, 1.0, 0.0]),
        "Area",
        [0.97, 0.99, 1.0],
        1.1,
        16.0,
        0.0,
        0.0,
        false,
        6500.0,
        [1.8, 1.4],
        &["lookdev", "fill_light"],
    );
    write_light_entity(
        &mut entities_buf,
        &mut eid,
        "RimLight_6000K",
        rim_pos,
        look_at_quat_rh(rim_pos, stage_center, [0.0, 1.0, 0.0]),
        "Spot",
        [1.0, 0.98, 0.95],
        2.0,
        16.0,
        24.0,
        42.0,
        true,
        6000.0,
        [0.6, 0.6],
        &["lookdev", "rim_light"],
    );

    // Ground cyclorama floor + center plinth
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "GroundCyclorama",
        None,
        [0.0, -0.1, 0.0],
        [24.0, 0.2, 24.0],
        m_floor,
        "primitive:cube",
        false,
        &["lookdev", "ground"],
    );
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "StagePlinth",
        None,
        [0.0, 0.06, 0.0],
        [3.8, 0.12, 2.2],
        m_black03,
        "primitive:cube",
        true,
        &["lookdev", "plinth"],
    );

    // Core calibration spheres (Chrome, 18% Grey, 90% Diffuse White, 3.1% Matte Black)
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "Sphere_Chrome",
        None,
        [-1.35, 1.35, 0.45],
        [0.34, 0.34, 0.34],
        m_chrome,
        "primitive:sphere",
        true,
        &["lookdev", "calibration_sphere", "chrome"],
    );
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "Sphere_Grey18",
        None,
        [-0.90, 1.35, 0.45],
        [0.34, 0.34, 0.34],
        m_grey18,
        "primitive:sphere",
        true,
        &["lookdev", "calibration_sphere", "grey18"],
    );
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "Sphere_DiffuseWhite",
        None,
        [-1.35, 0.90, 0.45],
        [0.34, 0.34, 0.34],
        m_white90,
        "primitive:sphere",
        true,
        &["lookdev", "calibration_sphere", "diffuse_white"],
    );
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "Sphere_MatteBlack",
        None,
        [-0.90, 0.90, 0.45],
        [0.34, 0.34, 0.34],
        m_black03,
        "primitive:sphere",
        true,
        &["lookdev", "calibration_sphere", "matte_black"],
    );

    // 10-sphere Metallic/Roughness PBR ramp across the front edge
    for i in 0..5 {
        let x = -0.80 + (i as f64) * 0.40;
        let r_pct = [10, 30, 50, 70, 90][i];
        write_mesh_entity(
            &mut entities_buf,
            &mut eid,
            &format!("Ramp_Dielectric_R{r_pct:02}"),
            None,
            [x, 0.30, 0.85],
            [0.20, 0.20, 0.20],
            ramp_diel_mats[i],
            "primitive:sphere",
            true,
            &["lookdev", "pbr_ramp", "dielectric"],
        );
        write_mesh_entity(
            &mut entities_buf,
            &mut eid,
            &format!("Ramp_Metal_R{r_pct:02}"),
            None,
            [x, 0.56, 0.85],
            [0.20, 0.20, 0.20],
            ramp_metal_mats[i],
            "primitive:sphere",
            true,
            &["lookdev", "pbr_ramp", "metal"],
        );
    }

    // 4 Shader-model material test cards on the right side
    let cards = [
        ("Card_DielectricNeutral", [1.05, 1.45, 0.30], m_grey18),
        ("Card_ConductorGold", [1.45, 1.45, 0.30], m_card_gold),
        ("Card_SubsurfaceSkin", [1.05, 1.00, 0.30], m_card_skin),
        ("Card_ClearcoatPaint", [1.45, 1.00, 0.30], m_card_clearcoat),
    ];
    for (name, pos, mat_id) in cards {
        write_mesh_entity(
            &mut entities_buf,
            &mut eid,
            name,
            None,
            pos,
            [0.32, 0.38, 0.03],
            mat_id,
            "primitive:cube",
            true,
            &["lookdev", "material_card"],
        );
    }

    // Macbeth 24-Patch ColorChecker Classic board (mounted at left-rear facing +Z)
    let chart_frame_id = eid;
    write_mesh_entity(
        &mut entities_buf,
        &mut eid,
        "ColorChecker_Frame",
        None,
        [-1.12, 0.44, 0.25],
        [0.74, 0.52, 0.025],
        m_black03,
        "primitive:cube",
        true,
        &["lookdev", "colorchecker"],
    );
    for (idx, patch) in MACBETH_24.iter().enumerate() {
        let local_x = -0.275 + f64::from(patch.col) * 0.11;
        let local_y = 0.165 - f64::from(patch.row) * 0.11;
        write_mesh_entity(
            &mut entities_buf,
            &mut eid,
            &format!("ColorChecker_Patch_{:02}", patch.index),
            Some(chart_frame_id),
            [local_x, local_y, 0.018],
            [0.095, 0.095, 0.01],
            macbeth_mats[idx],
            "primitive:cube",
            false,
            &["lookdev", "colorchecker_patch"],
        );
    }

    // 1.80m Human-Scale Articulated Mannequin Placeholder (centered at [0, 0.12, -0.10], Y-up)
    let mannequin_root_id = eid;
    let _ = writeln!(
        entities_buf,
        "entity {eid} \"Mannequin_Root\" {{\n  parent = none\n  visible = true\n  t = [0.0, 0.12, -0.10]\n  r = [0.0, 0.0, 0.0, 1.0]\n  s = [1.0, 1.0, 1.0]\n  tags = [\"lookdev\", \"mannequin\", \"human_scale_180cm\"]\n}}"
    );
    eid += 1;
    struct MannequinPart<'a> {
        name: &'a str,
        pos: [f64; 3],
        scale: [f64; 3],
        mat: u64,
        prim: &'a str,
    }
    let mannequin_parts = [
        MannequinPart {
            name: "Mannequin_Leg_L",
            pos: [-0.12, 0.44, 0.0],
            scale: [0.14, 0.88, 0.16],
            mat: m_mannequin,
            prim: "primitive:cube",
        },
        MannequinPart {
            name: "Mannequin_Leg_R",
            pos: [0.12, 0.44, 0.0],
            scale: [0.14, 0.88, 0.16],
            mat: m_mannequin,
            prim: "primitive:cube",
        },
        MannequinPart {
            name: "Mannequin_Pelvis",
            pos: [0.0, 0.94, 0.0],
            scale: [0.34, 0.16, 0.22],
            mat: m_mannequin,
            prim: "primitive:cube",
        },
        MannequinPart {
            name: "Mannequin_Torso",
            pos: [0.0, 1.24, 0.0],
            scale: [0.40, 0.48, 0.24],
            mat: m_mannequin,
            prim: "primitive:cube",
        },
        MannequinPart {
            name: "Mannequin_Arm_L",
            pos: [-0.29, 1.18, 0.0],
            scale: [0.11, 0.62, 0.12],
            mat: m_mannequin,
            prim: "primitive:cube",
        },
        MannequinPart {
            name: "Mannequin_Arm_R",
            pos: [0.29, 1.18, 0.0],
            scale: [0.11, 0.62, 0.12],
            mat: m_mannequin,
            prim: "primitive:cube",
        },
        MannequinPart {
            name: "Mannequin_Head",
            pos: [0.0, 1.66, 0.0],
            scale: [0.22, 0.26, 0.23],
            mat: m_mannequin,
            prim: "primitive:sphere",
        },
        MannequinPart {
            name: "Mannequin_Visor",
            pos: [0.0, 1.67, 0.10],
            scale: [0.17, 0.08, 0.05],
            mat: m_mannequin_visor,
            prim: "primitive:cube",
        },
    ];
    for part in mannequin_parts {
        write_mesh_entity(
            &mut entities_buf,
            &mut eid,
            part.name,
            Some(mannequin_root_id),
            part.pos,
            part.scale,
            part.mat,
            part.prim,
            true,
            &["lookdev", "mannequin"],
        );
    }

    // Assemble full document with exact next_entity_id / next_material_id header.
    let mut doc = String::with_capacity(entities_buf.len() + mats.len() * 480 + 512);
    let _ = writeln!(
        doc,
        "aether_scene v1 \"LookDevCalibrationStage\" next_entity_id={eid} next_material_id={next_mat} active_camera=1"
    );
    doc.push_str(concat!(
        "weather {\n",
        "  preset = \"clear\"\n",
        "  time_of_day_hour = 12.0\n",
        "  latitude_deg = 45.0\n",
        "  day_of_year = 172\n",
        "  cloud_coverage = 0.0\n",
        "  cloud_density = 0.0\n",
        "  fog_density = 0.0\n",
        "  fog_height_falloff = 0.08\n",
        "  fog_color = [0.5, 0.5, 0.5]\n",
        "  rain_intensity = 0.0\n",
        "  snow_intensity = 0.0\n",
        "  wind_direction_xz = [1.0, 0.0]\n",
        "  wind_speed = 0.0\n",
        "  gust_strength = 0.0\n",
        "  surface_wetness = 0.0\n",
        "  puddle_level = 0.0\n",
        "  snow_coverage = 0.0\n",
        "  temperature_c = 20.0\n",
        "  humidity = 0.4\n",
        "}\n",
    ));

    for m in &mats {
        let _ = writeln!(
            doc,
            concat!(
                "material {} \"{}\" {{\n",
                "  preset = \"{}\"\n",
                "  shader_model = {}\n",
                "  base_color = [{:.5}, {:.5}, {:.5}, {:.3}]\n",
                "  metallic = {:.4}\n",
                "  roughness = {:.4}\n",
                "  emissive = [0.0, 0.0, 0.0]\n",
                "  ior = 1.5\n",
                "  sss_color = [{:.4}, {:.4}, {:.4}]\n",
                "  sss_strength = {:.4}\n",
                "  sss_wrap = 0.35\n",
                "  clearcoat = {:.4}\n",
                "  clearcoat_roughness = {:.4}\n",
                "  hair_strength = 0.0\n",
                "  hair_primary_shift = 0.0\n",
                "  hair_secondary_shift = 0.0\n",
                "  hair_scatter = 0.0\n",
                "  sheen_strength = 0.0\n",
                "  water_strength = 0.0\n",
                "  water_wave_scale = 1.0\n",
                "  water_wave_speed = 1.0\n",
                "  water_absorption = 0.35\n",
                "  detail_bump = 0.0\n",
                "  alpha_cutoff = 0.5\n",
                "  double_sided = false\n",
                "  alpha_blend = false\n",
                "}}",
            ),
            m.id,
            m.name,
            m.preset,
            m.shader_model,
            m.base_color[0],
            m.base_color[1],
            m.base_color[2],
            m.base_color[3],
            m.metallic,
            m.roughness,
            m.sss_color[0],
            m.sss_color[1],
            m.sss_color[2],
            m.sss_strength,
            m.clearcoat,
            m.clearcoat_roughness,
        );
    }

    doc.push_str(&entities_buf);
    doc
}

#[allow(clippy::too_many_arguments)]
fn write_mesh_entity(
    out: &mut String,
    eid: &mut u64,
    name: &str,
    parent: Option<u64>,
    t: [f64; 3],
    s: [f64; 3],
    material_id: u64,
    asset_path: &str,
    cast_shadows: bool,
    tags: &[&str],
) {
    let parent_str = match parent {
        Some(pid) => pid.to_string(),
        None => "none".to_string(),
    };
    let tags_str = tags
        .iter()
        .map(|tg| format!("\"{tg}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        concat!(
            "entity {id} \"{name}\" {{\n",
            "  parent = {parent_str}\n",
            "  visible = true\n",
            "  t = [{tx:.4}, {ty:.4}, {tz:.4}]\n",
            "  r = [0.0, 0.0, 0.0, 1.0]\n",
            "  s = [{sx:.4}, {sy:.4}, {sz:.4}]\n",
            "  tags = [{tags_str}]\n",
            "  material = {material_id}\n",
            "  mesh {{\n",
            "    asset_path = \"{asset_path}\"\n",
            "    submesh_index = 0\n",
            "    lod_bias = 0.0\n",
            "    cast_shadows = {cast_shadows}\n",
            "    receive_shadows = true\n",
            "    bounds_min = [-0.5, -0.5, -0.5]\n",
            "    bounds_max = [0.5, 0.5, 0.5]\n",
            "  }}\n",
            "}}",
        ),
        id = *eid,
        name = name,
        parent_str = parent_str,
        tx = t[0],
        ty = t[1],
        tz = t[2],
        sx = s[0],
        sy = s[1],
        sz = s[2],
        tags_str = tags_str,
        material_id = material_id,
        asset_path = asset_path,
        cast_shadows = cast_shadows,
    );
    *eid += 1;
}

#[allow(clippy::too_many_arguments)]
fn write_light_entity(
    out: &mut String,
    eid: &mut u64,
    name: &str,
    t: [f64; 3],
    r: [f64; 4],
    kind: &str,
    color: [f64; 3],
    intensity: f64,
    radius: f64,
    inner_cone_deg: f64,
    outer_cone_deg: f64,
    cast_shadows: bool,
    temperature_kelvin: f64,
    area_extent: [f64; 2],
    tags: &[&str],
) {
    let tags_str = tags
        .iter()
        .map(|tg| format!("\"{tg}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        concat!(
            "entity {id} \"{name}\" {{\n",
            "  parent = none\n",
            "  visible = true\n",
            "  t = [{tx:.4}, {ty:.4}, {tz:.4}]\n",
            "  r = [{rx:.6}, {ry:.6}, {rz:.6}, {rw:.6}]\n",
            "  s = [1.0, 1.0, 1.0]\n",
            "  tags = [{tags_str}]\n",
            "  light {{\n",
            "    kind = {kind}\n",
            "    color = [{cr:.4}, {cg:.4}, {cb:.4}]\n",
            "    intensity = {intensity:.3}\n",
            "    radius = {radius:.2}\n",
            "    inner_cone_deg = {inner_cone_deg:.2}\n",
            "    outer_cone_deg = {outer_cone_deg:.2}\n",
            "    cast_shadows = {cast_shadows}\n",
            "    temperature_kelvin = {temperature_kelvin:.1}\n",
            "    area_extent = [{ax:.3}, {ay:.3}]\n",
            "  }}\n",
            "}}",
        ),
        id = *eid,
        name = name,
        tx = t[0],
        ty = t[1],
        tz = t[2],
        rx = r[0],
        ry = r[1],
        rz = r[2],
        rw = r[3],
        tags_str = tags_str,
        kind = kind,
        cr = color[0],
        cg = color[1],
        cb = color[2],
        intensity = intensity,
        radius = radius,
        inner_cone_deg = inner_cone_deg,
        outer_cone_deg = outer_cone_deg,
        cast_shadows = cast_shadows,
        temperature_kelvin = temperature_kelvin,
        ax = area_extent[0],
        ay = area_extent[1],
    );
    *eid += 1;
}

/// Validate an `.aether` look-dev calibration stage text document for required calibration elements.
///
/// Emits `AE-LKD-0401` diagnostics for any missing calibration sphere, Macbeth patch, material card,
/// mannequin placeholder, or turntable camera.
pub fn validate_lookdev_stage_aether(scene_text: &str, asset_hint: &str) -> Report {
    let mut diags = Vec::new();
    let first_line = scene_text.lines().next().unwrap_or_default().trim();
    if !first_line.starts_with("aether_scene v1 ") {
        diags.push(
            Diagnostic::new(
                &codes::LKD_SCENE_MISSING_REF,
                "scene does not start with valid 'aether_scene v1' header",
            )
            .with_asset(asset_hint)
            .with_span("header"),
        );
    }

    for &required in REQUIRED_STAGE_ENTITIES {
        let needle = format!("\"{required}\" {{");
        if !scene_text.contains(&needle) {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_SCENE_MISSING_REF,
                    format!("look-dev stage is missing required calibration entity '{required}'"),
                )
                .with_asset(asset_hint)
                .with_span(required),
            );
        }
    }

    // Verify all 24 Macbeth patches exist.
    for idx in 1..=24u8 {
        let patch_name = format!("ColorChecker_Patch_{idx:02}");
        if !scene_text.contains(&format!("\"{patch_name}\" {{")) {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_SCENE_MISSING_REF,
                    format!("look-dev stage is missing Macbeth chart entity '{patch_name}'"),
                )
                .with_asset(asset_hint)
                .with_span(patch_name),
            );
        }
    }

    if !scene_text.contains("lookdev_turntable_orbit") {
        diags.push(
            Diagnostic::new(
                &codes::LKD_SCENE_MISSING_REF,
                "look-dev stage camera is missing 'lookdev_turntable_orbit' script binding",
            )
            .with_asset(asset_hint)
            .with_span("TurntableCamera.script"),
        );
    }

    // Brace balance sanity check.
    let opens = scene_text.matches('{').count();
    let closes = scene_text.matches('}').count();
    if opens != closes {
        diags.push(
            Diagnostic::new(
                &codes::LKD_SCENE_MISSING_REF,
                format!("unbalanced braces in .aether scene ({opens} '{{' vs {closes} '}}')"),
            )
            .with_asset(asset_hint)
            .with_span("syntax"),
        );
    }

    Report::from_diagnostics(diags)
}
