//! Full Virtual Reality (VR / OpenXR 1.1) Core Runtime:
//! - Production headset profiles (PCVR Ultra, Meta Quest 3, PSVR2, Apple Vision Pro, Valve Index, Bigscreen Beyond)
//! - Exact OpenXR asymmetric off-axis stereo frustums (RH `[0, 1]` DX12/Vulkan/wgpu clip depth)
//! - 6-DOF HMD & controller pose prediction (linear + quaternion exponential angular velocity integration)
//! - Asynchronous Timewarp (ATW) late-latch rotational reprojection matrix
//! - 26-joint OpenXR hand skeleton (`XR_EXT_hand_tracking`), dynamic eye-tracked foveation gaze (`ETFR`)
//! - Physical two-handed VR weapon gripping, parabolic teleport arc, haptics, and comfort vignette.

use glam::{Mat4, Quat, Vec3, Vec4};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VrHeadsetPreset {
    PcvrUltra,
    MetaQuest3,
    PlayStationVr2,
    AppleVisionPro,
    ValveIndex,
    BigscreenBeyond,
}

impl VrHeadsetPreset {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "pcvr" | "pcvr_ultra" | "openxr" | "pcvr_openxr" => Some(Self::PcvrUltra),
            "quest3" | "meta_quest_3" | "meta_quest3" | "quest" => Some(Self::MetaQuest3),
            "psvr2" | "playstation_vr2" | "ps_vr2" => Some(Self::PlayStationVr2),
            "vision_pro" | "apple_vision_pro" | "visionos" => Some(Self::AppleVisionPro),
            "index" | "valve_index" => Some(Self::ValveIndex),
            "beyond" | "bigscreen_beyond" => Some(Self::BigscreenBeyond),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PcvrUltra => "pcvr_ultra",
            Self::MetaQuest3 => "meta_quest_3",
            Self::PlayStationVr2 => "playstation_vr2",
            Self::AppleVisionPro => "apple_vision_pro",
            Self::ValveIndex => "valve_index",
            Self::BigscreenBeyond => "bigscreen_beyond",
        }
    }

    pub fn spec(self) -> VrHeadsetSpec {
        let deg = |d: f32| d.to_radians();
        match self {
            Self::PcvrUltra => VrHeadsetSpec {
                preset: self,
                display_name: "PCVR OpenXR Ultra (DX12 DXR 1.1)",
                per_eye_width: 2448,
                per_eye_height: 2448,
                refresh_hz: 90,
                default_ipd_m: 0.064,
                left_fov: VrFov {
                    angle_left: deg(-52.0),
                    angle_right: deg(46.0),
                    angle_up: deg(49.0),
                    angle_down: deg(-49.0),
                },
                right_fov: VrFov {
                    angle_left: deg(-46.0),
                    angle_right: deg(52.0),
                    angle_up: deg(49.0),
                    angle_down: deg(-49.0),
                },
                eye_tracking: true,
                hdr_display: true,
                barrel_k1: 0.22,
                barrel_k2: 0.06,
                chromatic_aberration_rgb: [1.012, 1.0, 0.988],
            },
            Self::MetaQuest3 => VrHeadsetSpec {
                preset: self,
                display_name: "Meta Quest 3 (Pancake Optics / OpenXR)",
                per_eye_width: 2064,
                per_eye_height: 2208,
                refresh_hz: 90,
                default_ipd_m: 0.063,
                left_fov: VrFov {
                    angle_left: deg(-55.0),
                    angle_right: deg(45.0),
                    angle_up: deg(48.0),
                    angle_down: deg(-48.0),
                },
                right_fov: VrFov {
                    angle_left: deg(-45.0),
                    angle_right: deg(55.0),
                    angle_up: deg(48.0),
                    angle_down: deg(-48.0),
                },
                eye_tracking: false,
                hdr_display: false,
                barrel_k1: 0.16,
                barrel_k2: 0.04,
                chromatic_aberration_rgb: [1.008, 1.0, 0.992],
            },
            Self::PlayStationVr2 => VrHeadsetSpec {
                preset: self,
                display_name: "PlayStation VR2 (OLED HDR + Eye-Tracked Foveation)",
                per_eye_width: 2000,
                per_eye_height: 2040,
                refresh_hz: 90,
                default_ipd_m: 0.064,
                left_fov: VrFov {
                    angle_left: deg(-55.0),
                    angle_right: deg(48.0),
                    angle_up: deg(50.0),
                    angle_down: deg(-50.0),
                },
                right_fov: VrFov {
                    angle_left: deg(-48.0),
                    angle_right: deg(55.0),
                    angle_up: deg(50.0),
                    angle_down: deg(-50.0),
                },
                eye_tracking: true,
                hdr_display: true,
                barrel_k1: 0.24,
                barrel_k2: 0.07,
                chromatic_aberration_rgb: [1.014, 1.0, 0.986],
            },
            Self::AppleVisionPro => VrHeadsetSpec {
                preset: self,
                display_name: "Apple Vision Pro (Micro-OLED HDR + ETFR)",
                per_eye_width: 3660,
                per_eye_height: 3200,
                refresh_hz: 90,
                default_ipd_m: 0.063,
                left_fov: VrFov {
                    angle_left: deg(-50.0),
                    angle_right: deg(44.0),
                    angle_up: deg(45.0),
                    angle_down: deg(-47.0),
                },
                right_fov: VrFov {
                    angle_left: deg(-44.0),
                    angle_right: deg(50.0),
                    angle_up: deg(45.0),
                    angle_down: deg(-47.0),
                },
                eye_tracking: true,
                hdr_display: true,
                barrel_k1: 0.14,
                barrel_k2: 0.03,
                chromatic_aberration_rgb: [1.006, 1.0, 0.994],
            },
            Self::ValveIndex => VrHeadsetSpec {
                preset: self,
                display_name: "Valve Index (120/144 Hz Dual-Element Optics)",
                per_eye_width: 1440,
                per_eye_height: 1600,
                refresh_hz: 120,
                default_ipd_m: 0.064,
                left_fov: VrFov {
                    angle_left: deg(-54.0),
                    angle_right: deg(46.0),
                    angle_up: deg(52.0),
                    angle_down: deg(-52.0),
                },
                right_fov: VrFov {
                    angle_left: deg(-46.0),
                    angle_right: deg(54.0),
                    angle_up: deg(52.0),
                    angle_down: deg(-52.0),
                },
                eye_tracking: false,
                hdr_display: false,
                barrel_k1: 0.25,
                barrel_k2: 0.08,
                chromatic_aberration_rgb: [1.015, 1.0, 0.985],
            },
            Self::BigscreenBeyond => VrHeadsetSpec {
                preset: self,
                display_name: "Bigscreen Beyond (Micro-OLED Pancake)",
                per_eye_width: 2560,
                per_eye_height: 2560,
                refresh_hz: 90,
                default_ipd_m: 0.063,
                left_fov: VrFov {
                    angle_left: deg(-50.0),
                    angle_right: deg(44.0),
                    angle_up: deg(46.0),
                    angle_down: deg(-46.0),
                },
                right_fov: VrFov {
                    angle_left: deg(-44.0),
                    angle_right: deg(50.0),
                    angle_up: deg(46.0),
                    angle_down: deg(-46.0),
                },
                eye_tracking: false,
                hdr_display: true,
                barrel_k1: 0.15,
                barrel_k2: 0.04,
                chromatic_aberration_rgb: [1.007, 1.0, 0.993],
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrHeadsetSpec {
    pub preset: VrHeadsetPreset,
    pub display_name: &'static str,
    pub per_eye_width: u32,
    pub per_eye_height: u32,
    pub refresh_hz: u32,
    pub default_ipd_m: f32,
    pub left_fov: VrFov,
    pub right_fov: VrFov,
    pub eye_tracking: bool,
    pub hdr_display: bool,
    pub barrel_k1: f32,
    pub barrel_k2: f32,
    pub chromatic_aberration_rgb: [f32; 3],
}

/// OpenXR `XrFovf` asymmetric tangent-angle frustum in radians (`angle_left < 0`, `angle_right > 0`,
/// `angle_up > 0`, `angle_down < 0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrFov {
    pub angle_left: f32,
    pub angle_right: f32,
    pub angle_up: f32,
    pub angle_down: f32,
}

impl VrFov {
    /// Exact right-handed asymmetric off-axis projection matrix mapping view `-z` from
    /// `znear -> 0.0` and `zfar -> 1.0` (matching wgpu / DirectX 12 / Vulkan clip depth `[0, 1]`).
    pub fn projection_matrix(self, znear: f32, zfar: f32) -> Mat4 {
        let near = znear.max(1.0e-3);
        let far = zfar.max(near + 0.1);
        let tan_l = self.angle_left.tan();
        let tan_r = self.angle_right.tan();
        let tan_u = self.angle_up.tan();
        let tan_d = self.angle_down.tan();

        let w = (tan_r - tan_l).max(1.0e-4);
        let h = (tan_u - tan_d).max(1.0e-4);

        let sx = 2.0 / w;
        let sy = 2.0 / h;
        let ox = (tan_r + tan_l) / w;
        let oy = (tan_u + tan_d) / h;
        let dz = far / (near - far);
        let tz = (far * near) / (near - far);

        Mat4::from_cols(
            Vec4::new(sx, 0.0, 0.0, 0.0),
            Vec4::new(0.0, sy, 0.0, 0.0),
            Vec4::new(ox, oy, dz, -1.0),
            Vec4::new(0.0, 0.0, tz, 0.0),
        )
    }
}

/// 6-DOF VR pose with linear & angular velocity for motion-to-photon latency prediction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrPose6D {
    pub position: Vec3,
    pub orientation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
}

impl Default for VrPose6D {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 1.65, 0.0),
            orientation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
        }
    }
}

impl VrPose6D {
    /// Predict future 6-DOF pose `delta_s` seconds ahead using constant linear + angular velocity.
    pub fn predict(self, delta_s: f32) -> Self {
        let dt = delta_s.clamp(-0.05, 0.08);
        let pos = self.position + self.linear_velocity * dt;
        let omega = self.angular_velocity;
        let speed = omega.length();
        let dq = if speed > 1.0e-5 {
            Quat::from_axis_angle(omega / speed, speed * dt)
        } else {
            Quat::IDENTITY
        };
        Self {
            position: pos,
            orientation: (dq * self.orientation).normalize(),
            linear_velocity: self.linear_velocity,
            angular_velocity: self.angular_velocity,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrEyePose {
    pub position: Vec3,
    pub orientation: Quat,
    pub fov: VrFov,
}

impl VrEyePose {
    pub fn view_matrix(self) -> Mat4 {
        let q = self.orientation.normalize();
        let inv_q = q.conjugate();
        let rot = Mat4::from_quat(inv_q);
        let trans = Mat4::from_translation(-self.position);
        rot * trans
    }

    pub fn view_proj(self, znear: f32, zfar: f32) -> Mat4 {
        self.fov.projection_matrix(znear, zfar) * self.view_matrix()
    }
}

/// Compute exact Left and Right binocular eye poses separated by `±ipd_m * 0.5` along head-local X.
pub fn compute_stereo_eyes(
    head: &VrPose6D,
    ipd_m: f32,
    left_fov: VrFov,
    right_fov: VrFov,
) -> (VrEyePose, VrEyePose) {
    let q = head.orientation.normalize();
    let half_ipd = ipd_m.clamp(0.050, 0.080) * 0.5;
    let right_axis = q * Vec3::X;
    let left = VrEyePose {
        position: head.position - right_axis * half_ipd,
        orientation: q,
        fov: left_fov,
    };
    let right = VrEyePose {
        position: head.position + right_axis * half_ipd,
        orientation: q,
        fov: right_fov,
    };
    (left, right)
}

/// Compute Asynchronous Timewarp (ATW) late-latch rotational reprojection matrix transforming rays
/// from `latest_orient` back into the `rendered_orient` frame.
pub fn compute_atw_reprojection(rendered_orient: Quat, latest_orient: Quat) -> Mat4 {
    let delta = rendered_orient.normalize().conjugate() * latest_orient.normalize();
    Mat4::from_quat(delta.normalize())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VrHandSide {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VrHapticPulse {
    pub amplitude: f32,
    pub frequency_hz: f32,
    pub duration_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrControllerState {
    pub side: VrHandSide,
    pub pose: VrPose6D,
    pub trigger: f32,
    pub grip: f32,
    pub thumbstick: [f32; 2],
    pub primary_button: bool,
    pub secondary_button: bool,
    pub haptic: VrHapticPulse,
}

impl VrControllerState {
    pub fn new(side: VrHandSide, position: Vec3) -> Self {
        Self {
            side,
            pose: VrPose6D {
                position,
                orientation: Quat::IDENTITY,
                linear_velocity: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
            },
            trigger: 0.0,
            grip: 0.0,
            thumbstick: [0.0, 0.0],
            primary_button: false,
            secondary_button: false,
            haptic: VrHapticPulse::default(),
        }
    }

    pub fn trigger_haptic(&mut self, amplitude: f32, frequency_hz: f32, duration_s: f32) {
        self.haptic = VrHapticPulse {
            amplitude: amplitude.clamp(0.0, 1.0),
            frequency_hz: frequency_hz.clamp(20.0, 400.0),
            duration_s: duration_s.clamp(0.0, 2.0),
        };
    }
}

pub const VR_HAND_JOINT_COUNT: usize = 26;

/// OpenXR `XR_EXT_hand_tracking` 26-joint articulated hand skeleton (Palm, Wrist, 5 fingers).
#[derive(Clone, Debug, PartialEq)]
pub struct VrHandSkeleton {
    pub side: VrHandSide,
    pub joint_positions: [Vec3; VR_HAND_JOINT_COUNT],
    pub joint_rotations: [Quat; VR_HAND_JOINT_COUNT],
    pub pinch_strength: f32,
    pub grip_strength: f32,
}

impl VrHandSkeleton {
    /// Synthesize a realistic 26-joint OpenXR articulated hand pose from controller 6-DOF pose + trigger/grip.
    pub fn from_controller(ctrl: &VrControllerState) -> Self {
        let q = ctrl.pose.orientation.normalize();
        let p = ctrl.pose.position;
        let side_sign = match ctrl.side {
            VrHandSide::Left => -1.0f32,
            VrHandSide::Right => 1.0f32,
        };
        let mut joint_positions = [p; VR_HAND_JOINT_COUNT];
        let mut joint_rotations = [q; VR_HAND_JOINT_COUNT];

        // 0 = Palm, 1 = Wrist
        joint_positions[0] = p;
        joint_positions[1] = p + q * Vec3::new(0.0, -0.02, 0.065);

        // 5 fingers: Thumb (4 joints: 2..6), Index (5: 6..11), Middle (5: 11..16), Ring (5: 16..21), Little (5: 21..26)
        let finger_specs: [(usize, usize, f32, f32, f32); 5] = [
            (2, 4, -0.036 * side_sign, -0.015, ctrl.trigger * 0.45 + ctrl.grip * 0.35),
            (6, 5, -0.024 * side_sign, -0.055, ctrl.trigger),
            (11, 5, -0.006 * side_sign, -0.060, ctrl.grip),
            (16, 5, 0.012 * side_sign, -0.056, ctrl.grip),
            (21, 5, 0.028 * side_sign, -0.048, ctrl.grip),
        ];

        for (start, len, base_x, base_z, curl) in finger_specs {
            let curl_clamped = curl.clamp(0.0, 1.0);
            let mut cur_pos = p + q * Vec3::new(base_x, 0.0, base_z);
            let mut cur_rot = q;
            let seg_len = 0.022f32;
            for seg in 0..len {
                let idx = start + seg;
                if seg > 0 {
                    let bend = -curl_clamped * 0.85;
                    cur_rot = (cur_rot * Quat::from_rotation_x(bend)).normalize();
                    cur_pos += cur_rot * Vec3::new(0.0, 0.0, -seg_len);
                }
                joint_positions[idx] = cur_pos;
                joint_rotations[idx] = cur_rot;
            }
        }

        Self {
            side: ctrl.side,
            joint_positions,
            joint_rotations,
            pinch_strength: ctrl.trigger.clamp(0.0, 1.0),
            grip_strength: ctrl.grip.clamp(0.0, 1.0),
        }
    }
}

/// Eye-tracked binocular gaze state for Dynamic Eye-Tracked Foveated Rendering (ETFR).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrEyeGaze {
    pub origin: Vec3,
    pub direction: Vec3,
    /// Normalized foveal gaze center in Left/Right eye UV space `[0.0, 1.0]` (`[0.5, 0.5]` = center).
    pub left_uv: [f32; 2],
    pub right_uv: [f32; 2],
    pub convergence_dist_m: f32,
    pub confidence: f32,
}

impl Default for VrEyeGaze {
    fn default() -> Self {
        Self {
            origin: Vec3::new(0.0, 1.65, 0.0),
            direction: Vec3::NEG_Z,
            left_uv: [0.5, 0.5],
            right_uv: [0.5, 0.5],
            convergence_dist_m: 8.0,
            confidence: 1.0,
        }
    }
}

/// Physical two-handed VR weapon alignment result (dominant hand grip + support hand forend).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrTwoHandWeaponPose {
    pub position: Vec3,
    pub orientation: Quat,
    pub stabilized: bool,
}

/// Solve physical two-handed VR weapon pose: when `secondary` (support hand) is gripping the forend,
/// aligns the weapon's `-Z` barrel axis cleanly along `(secondary - primary)` with shoulder stabilization
/// and physical recoil pitch kick.
pub fn solve_two_handed_vr_weapon(
    primary: &VrPose6D,
    secondary: Option<&VrPose6D>,
    stock_shoulder: Option<Vec3>,
    recoil_kick_rad: f32,
) -> VrTwoHandWeaponPose {
    let mut pos = primary.position;
    let mut stabilized = false;
    let base_orient = if let Some(sec) = secondary {
        let aim_vec = sec.position - primary.position;
        if aim_vec.length_squared() > 0.015 {
            stabilized = true;
            let fwd = aim_vec.normalize();
            let roll_up = (primary.orientation * Vec3::Y).normalize_or_zero();
            let right = fwd.cross(roll_up).try_normalize().unwrap_or(Vec3::X);
            let up = right.cross(fwd).normalize();
            if let Some(shoulder) = stock_shoulder {
                pos = pos.lerp(shoulder + fwd * 0.28, 0.25);
            }
            Quat::from_mat3(&glam::Mat3::from_cols(right, up, -fwd)).normalize()
        } else {
            primary.orientation.normalize()
        }
    } else {
        primary.orientation.normalize()
    };

    let recoil_q = Quat::from_rotation_x(recoil_kick_rad.clamp(0.0, 0.45));
    VrTwoHandWeaponPose {
        position: pos,
        orientation: (base_orient * recoil_q).normalize(),
        stabilized,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VrTeleportArc {
    pub points: Vec<Vec3>,
    pub landing: Option<Vec3>,
    pub valid: bool,
}

/// Compute parabolic VR comfort teleport arc landing on `floor_y`.
pub fn compute_teleport_arc(
    origin: Vec3,
    direction: Vec3,
    launch_speed: f32,
    gravity: f32,
    floor_y: f32,
) -> VrTeleportArc {
    let dir = direction.try_normalize().unwrap_or(Vec3::NEG_Z);
    let vel = dir * launch_speed.clamp(2.0, 18.0);
    let g = gravity.abs().max(1.0);
    let mut points = Vec::with_capacity(24);
    let mut landing = None;
    let dt = 0.06f32;
    let mut prev = origin;
    points.push(prev);
    for step in 1..=24 {
        let t = step as f32 * dt;
        let cur = origin + vel * t + Vec3::new(0.0, -0.5 * g * t * t, 0.0);
        if cur.y <= floor_y && prev.y > floor_y {
            let frac = ((prev.y - floor_y) / (prev.y - cur.y).max(1.0e-5)).clamp(0.0, 1.0);
            let hit = prev.lerp(cur, frac);
            points.push(hit);
            landing = Some(hit);
            break;
        }
        points.push(cur);
        prev = cur;
    }
    VrTeleportArc {
        points,
        valid: landing.is_some(),
        landing,
    }
}

/// Complete deterministic VR session tying together HMD tracking, asymmetric stereo eyes,
/// eye-tracked foveation, 6-DOF controllers, 26-joint hand skeletons, physical two-handed weapon grip,
/// comfort vignette, and Asynchronous Timewarp (ATW).
#[derive(Clone, Debug)]
pub struct VrSession {
    pub spec: VrHeadsetSpec,
    pub ipd_m: f32,
    pub foveated_rendering: bool,
    pub barrel_distortion_enabled: bool,
    pub chromatic_aberration_enabled: bool,
    pub head_pose: VrPose6D,
    pub predicted_head_pose: VrPose6D,
    pub last_rendered_orient: Quat,
    pub left_eye: VrEyePose,
    pub right_eye: VrEyePose,
    pub eye_gaze: VrEyeGaze,
    pub left_controller: VrControllerState,
    pub right_controller: VrControllerState,
    pub left_hand: VrHandSkeleton,
    pub right_hand: VrHandSkeleton,
    pub two_hand_weapon: VrTwoHandWeaponPose,
    pub teleport_arc: VrTeleportArc,
    pub comfort_vignette: f32,
    pub atw_matrix: Mat4,
    pub prediction_horizon_s: f32,
    pub sim_time_s: f32,
}

impl Default for VrSession {
    fn default() -> Self {
        Self::new(VrHeadsetPreset::PcvrUltra)
    }
}

impl VrSession {
    pub fn new(preset: VrHeadsetPreset) -> Self {
        let spec = preset.spec();
        let head = VrPose6D::default();
        let (left_eye, right_eye) = compute_stereo_eyes(&head, spec.default_ipd_m, spec.left_fov, spec.right_fov);
        let left_ctrl = VrControllerState::new(VrHandSide::Left, head.position + Vec3::new(-0.18, -0.22, -0.52));
        let right_ctrl = VrControllerState::new(VrHandSide::Right, head.position + Vec3::new(0.16, -0.24, -0.32));
        let left_hand = VrHandSkeleton::from_controller(&left_ctrl);
        let right_hand = VrHandSkeleton::from_controller(&right_ctrl);
        let two_hand_weapon = solve_two_handed_vr_weapon(&right_ctrl.pose, Some(&left_ctrl.pose), None, 0.0);
        let teleport_arc = compute_teleport_arc(left_ctrl.pose.position, Vec3::new(0.0, 0.3, -1.0), 7.5, 9.81, 0.0);
        Self {
            spec,
            ipd_m: spec.default_ipd_m,
            foveated_rendering: true,
            barrel_distortion_enabled: true,
            chromatic_aberration_enabled: true,
            head_pose: head,
            predicted_head_pose: head,
            last_rendered_orient: head.orientation,
            left_eye,
            right_eye,
            eye_gaze: VrEyeGaze::default(),
            left_controller: left_ctrl,
            right_controller: right_ctrl,
            left_hand,
            right_hand,
            two_hand_weapon,
            teleport_arc,
            comfort_vignette: 0.0,
            atw_matrix: Mat4::IDENTITY,
            prediction_horizon_s: 0.011,
            sim_time_s: 0.0,
        }
    }

    pub fn set_preset(&mut self, preset: VrHeadsetPreset) {
        self.spec = preset.spec();
        self.ipd_m = self.spec.default_ipd_m;
    }

    pub fn set_gaze_ndc(&mut self, ndc: [f32; 2]) {
        let u = (ndc[0].clamp(-0.9, 0.9) * 0.5 + 0.5).clamp(0.05, 0.95);
        let v = (0.5 - ndc[1].clamp(-0.9, 0.9) * 0.5).clamp(0.05, 0.95);
        self.eye_gaze.left_uv = [u, v];
        self.eye_gaze.right_uv = [u, v];
    }

    pub fn step(&mut self, dt_s: f32, locomotion_speed_mps: f32, recoil_kick_rad: f32) {
        let dt = dt_s.clamp(1.0e-4, 0.1);
        self.sim_time_s += dt;
        self.predicted_head_pose = self.head_pose.predict(self.prediction_horizon_s);
        let (l, r) = compute_stereo_eyes(
            &self.predicted_head_pose,
            self.ipd_m,
            self.spec.left_fov,
            self.spec.right_fov,
        );
        self.left_eye = l;
        self.right_eye = r;
        let dot = self
            .last_rendered_orient
            .dot(self.predicted_head_pose.orientation)
            .abs()
            .clamp(0.0, 1.0);
        let angle_rad = 2.0 * dot.acos();
        if self.sim_time_s <= dt * 1.5 || angle_rad > 0.45 {
            self.atw_matrix = compute_atw_reprojection(
                self.head_pose.orientation,
                self.predicted_head_pose.orientation,
            );
        } else {
            self.atw_matrix = compute_atw_reprojection(
                self.last_rendered_orient,
                self.predicted_head_pose.orientation,
            );
        }
        self.last_rendered_orient = self.predicted_head_pose.orientation;

        // Decay controller haptics & update 26-joint hand skeletons.
        for c in [&mut self.left_controller, &mut self.right_controller] {
            if c.haptic.duration_s > 0.0 {
                c.haptic.duration_s = (c.haptic.duration_s - dt).max(0.0);
                if c.haptic.duration_s <= 0.0 {
                    c.haptic.amplitude = 0.0;
                }
            }
        }
        self.left_hand = VrHandSkeleton::from_controller(&self.left_controller);
        self.right_hand = VrHandSkeleton::from_controller(&self.right_controller);

        let shoulder = self.predicted_head_pose.position
            + self.predicted_head_pose.orientation * Vec3::new(0.16, -0.18, 0.05);
        let support = (self.left_controller.grip > 0.25).then_some(&self.left_controller.pose);
        self.two_hand_weapon = solve_two_handed_vr_weapon(
            &self.right_controller.pose,
            support,
            Some(shoulder),
            recoil_kick_rad,
        );

        let tele_dir = (self.left_controller.pose.orientation * Vec3::new(0.0, 0.25, -1.0)).normalize();
        self.teleport_arc = compute_teleport_arc(self.left_controller.pose.position, tele_dir, 7.5, 9.81, 0.0);

        // Smooth motion-sickness comfort vignette during fast artificial locomotion.
        let target_vig = ((locomotion_speed_mps.abs() - 0.8) / 3.5).clamp(0.0, 0.65);
        self.comfort_vignette += (target_vig - self.comfort_vignette) * (dt * 8.0).clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_openxr_projection_maps_wgpu_depth_zero_to_one_and_is_invertible() {
        let fov = VrHeadsetPreset::PcvrUltra.spec().left_fov;
        let proj = fov.projection_matrix(0.05, 100.0);
        assert!(proj.determinant().abs() > 1.0e-5, "projection must be invertible");
        // Near plane point (0, 0, -0.05) -> clip z/w == 0.0
        let p_near = proj * Vec4::new(0.0, 0.0, -0.05, 1.0);
        assert!((p_near.z / p_near.w).abs() < 1.0e-4, "near z/w={}", p_near.z / p_near.w);
        // Far plane point (0, 0, -100.0) -> clip z/w == 1.0
        let p_far = proj * Vec4::new(0.0, 0.0, -100.0, 1.0);
        assert!((p_far.z / p_far.w - 1.0).abs() < 1.0e-4, "far z/w={}", p_far.z / p_far.w);
        // Off-axis asymmetry: left eye angle_left (-52 deg) != -angle_right (-46 deg) -> col2.x != 0
        assert!(proj.col(2).x.abs() > 0.02, "asymmetric frustum should shift horizontal center");
    }

    #[test]
    fn stereo_ipd_separation_produces_positive_binocular_disparity() {
        let spec = VrHeadsetPreset::MetaQuest3.spec();
        let head = VrPose6D::default();
        let (l, r) = compute_stereo_eyes(&head, 0.064, spec.left_fov, spec.right_fov);
        assert!(((r.position.x - l.position.x) - 0.064).abs() < 1.0e-5);
        // A foreground point at (0, 1.65, -2.0) projects further right in the left eye than in the right eye.
        let pt = Vec4::new(0.0, 1.65, -2.0, 1.0);
        let cl = l.view_proj(0.05, 100.0) * pt;
        let cr = r.view_proj(0.05, 100.0) * pt;
        let ndc_l = cl.x / cl.w;
        let ndc_r = cr.x / cr.w;
        assert!(ndc_l > ndc_r, "positive stereo parallax required: ndc_l={ndc_l} ndc_r={ndc_r}");
    }

    #[test]
    fn six_dof_pose_prediction_integrates_linear_and_angular_velocity() {
        let p = VrPose6D {
            position: Vec3::new(1.0, 1.6, 2.0),
            orientation: Quat::IDENTITY,
            linear_velocity: Vec3::new(2.0, 0.0, -4.0),
            angular_velocity: Vec3::new(0.0, 1.5, 0.0),
        };
        let pred = p.predict(0.02);
        assert!((pred.position.x - 1.04).abs() < 1.0e-4);
        assert!((pred.position.z - 1.92).abs() < 1.0e-4);
        assert!(pred.orientation.angle_between(Quat::IDENTITY) > 0.025);
        assert!(pred.orientation.is_normalized());
    }

    #[test]
    fn atw_reprojection_identity_and_exact_delta() {
        let q0 = Quat::from_rotation_y(0.2);
        let id = compute_atw_reprojection(q0, q0);
        assert!((id - Mat4::IDENTITY).abs_diff_eq(Mat4::ZERO, 1.0e-5));
        let q1 = Quat::from_rotation_y(0.35);
        let delta = compute_atw_reprojection(q0, q1);
        let v = delta.transform_vector3(Vec3::NEG_Z);
        let expected = Quat::from_rotation_y(0.15) * Vec3::NEG_Z;
        assert!(v.distance(expected) < 1.0e-4);
    }

    #[test]
    fn hand_skeleton_26_joints_curl_with_trigger_and_grip() {
        let mut ctrl = VrControllerState::new(VrHandSide::Right, Vec3::new(0.2, 1.3, -0.4));
        let open = VrHandSkeleton::from_controller(&ctrl);
        ctrl.trigger = 1.0;
        ctrl.grip = 1.0;
        let closed = VrHandSkeleton::from_controller(&ctrl);
        assert_eq!(open.joint_positions.len(), VR_HAND_JOINT_COUNT);
        // Index fingertip (joint 10) moves closer to palm when trigger is pulled.
        let dist_open = open.joint_positions[10].distance(open.joint_positions[0]);
        let dist_closed = closed.joint_positions[10].distance(closed.joint_positions[0]);
        assert!(dist_closed < dist_open, "curled finger should retract toward palm");
    }

    #[test]
    fn two_handed_vr_weapon_aligns_along_support_hand_axis() {
        let primary = VrPose6D {
            position: Vec3::new(0.15, 1.4, -0.3),
            ..VrPose6D::default()
        };
        let secondary = VrPose6D {
            position: Vec3::new(0.15, 1.4, -0.8),
            ..VrPose6D::default()
        };
        let pose = solve_two_handed_vr_weapon(&primary, Some(&secondary), None, 0.0);
        assert!(pose.stabilized);
        let barrel_fwd = pose.orientation * Vec3::NEG_Z;
        assert!(barrel_fwd.dot(Vec3::NEG_Z) > 0.999);
    }

    #[test]
    fn teleport_arc_lands_on_floor_and_comfort_vignette_tracks_speed() {
        let arc = compute_teleport_arc(Vec3::new(0.0, 1.2, 0.0), Vec3::new(0.0, 0.2, -1.0), 7.5, 9.81, 0.0);
        assert!(arc.valid);
        let hit = arc.landing.expect("should hit floor");
        assert!(hit.y.abs() < 1.0e-3 && hit.z < -2.0);

        let mut sess = VrSession::new(VrHeadsetPreset::PlayStationVr2);
        sess.left_controller.grip = 1.0;
        for _ in 0..20 {
            sess.step(0.05, 3.5, 0.04);
        }
        assert!(sess.comfort_vignette > 0.35);
        assert!(sess.two_hand_weapon.stabilized);
    }

    #[test]
    fn atw_clamps_initial_snap_turn_to_motion_to_photon_delta() {
        let mut sess = VrSession::new(VrHeadsetPreset::PcvrUltra);
        sess.head_pose.orientation = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2).normalize();
        sess.head_pose.angular_velocity = Vec3::new(0.0, 0.08, 0.0);
        sess.step(1.0 / 90.0, 0.0, 0.0);
        let m = sess.atw_matrix;
        let trace = m.x_axis.x + m.y_axis.y + m.z_axis.z + m.w_axis.w;
        assert!(trace > 3.98, "expected small ATW delta after snap-turn, got trace={trace}");
    }
}
