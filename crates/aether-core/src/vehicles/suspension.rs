use glam::{Quat, Vec3};
use parry3d::shape::Ball;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{chassis::DT, Cast, CastHit, ChassisState, VehicleWorld};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Suspension {
    #[schemars(range(min = 0.01, max = 10))]
    pub rest_length: f32,
    /// Must not exceed rest_length.
    #[schemars(range(min = 0.001, max = 10))]
    pub bump_travel: f32,
    #[schemars(range(min = 0.001, max = 5))]
    pub droop_travel: f32,
    #[schemars(range(min = 1, max = 10000000.0))]
    pub spring_rate: f32,
    #[schemars(range(min = 0, max = 1000000.0))]
    pub damper_rate: f32,
    #[schemars(range(min = 0, max = 10000000.0))]
    pub bump_rate: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WheelDefinition {
    /// Suspension top mount relative to the center of mass.
    pub mount: [f32; 3],
    /// Index of an axle defined in the vehicle.
    #[schemars(range(min = 0, max = 63))]
    pub axle: usize,
    #[schemars(range(min = 0.03, max = 10))]
    pub radius: f32,
    #[schemars(range(min = 0.005, max = 1000000.0))]
    pub inertia: f32,
    pub suspension: Suspension,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AxleDefinition {
    /// Signed steering multiplier. A negative value gives rear counter-steer.
    #[schemars(range(min = -1, max = 1))]
    pub steer: f32,
    #[schemars(range(min = 0, max = 10000000.0))]
    pub anti_roll_rate: f32,
    pub handbrake: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WheelState {
    pub angular_speed: f32,
    pub rotation: f32,
    pub compression: f32,
    pub load: f32,
    pub grounded: bool,
    pub material: Option<u32>,
    pub collider: Option<u64>,
}

impl WheelState {
    pub(super) fn spin(&mut self, inertia: f32, torque: f32, brake: f32) {
        self.angular_speed += torque * DT / inertia;
        let delta = (brake * DT / inertia).min(self.angular_speed.abs());
        self.angular_speed -= self.angular_speed.signum() * delta;
        self.rotation = (self.rotation + self.angular_speed * DT).rem_euclid(std::f32::consts::TAU);
    }
}

#[derive(Clone, Copy)]
pub(super) struct WheelContact {
    pub hit: CastHit,
    pub arm: Vec3,
    pub velocity: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
}

pub(super) fn steering_angle(center_angle: f32, wheelbase: f32, lateral: f32) -> f32 {
    let turn = center_angle.tan();
    (wheelbase * turn).atan2(wheelbase - lateral * turn)
}

pub(super) fn contact(
    world: &impl VehicleWorld,
    body: &ChassisState,
    angular_velocity: Vec3,
    wheel: &WheelDefinition,
    state: &mut WheelState,
    steer: f32,
) -> Option<WheelContact> {
    let up = body.orientation * Vec3::Y;
    let spring = &wheel.suspension;
    let min_length = spring.rest_length - spring.bump_travel;
    let travel = spring.bump_travel + spring.droop_travel;
    let mount = body.position + body.orientation * Vec3::from_array(wheel.mount);
    state.grounded = false;
    state.material = None;
    state.collider = None;
    state.compression = -spring.droop_travel;
    state.load = 0.0;
    let hit = world.shape_cast(Cast {
        shape: &Ball::new(wheel.radius),
        origin: mount - up * min_length,
        orientation: Quat::IDENTITY,
        displacement: -up * travel,
    })?;
    let normal_alignment = hit.normal.dot(up);
    if normal_alignment < 0.1 {
        return None;
    }
    let arm = hit.point - body.position;
    let velocity = body.linear_velocity + angular_velocity.cross(arm);
    let compression = spring.bump_travel - hit.fraction * travel;
    // The progressive stop starts before the end of bump travel.
    let bump = (compression - spring.bump_travel * 0.75).max(0.0);
    let compression_rate = -velocity.dot(hit.normal) / normal_alignment;
    state.load = (spring.spring_rate * compression
        + spring.damper_rate * compression_rate
        + spring.bump_rate * bump)
        .max(0.0);
    state.compression = compression;
    state.grounded = true;
    state.material = Some(hit.material);
    state.collider = Some(hit.collider);

    let aim = body.orientation * (Quat::from_rotation_y(steer) * Vec3::Z);
    let right = hit.normal.cross(aim).normalize_or_zero();
    let forward = right.cross(hit.normal);
    Some(WheelContact {
        hit,
        arm,
        velocity,
        forward,
        right,
    })
}

pub(super) fn anti_roll(
    wheels: &[WheelDefinition],
    axles: &[AxleDefinition],
    states: &mut [WheelState],
) {
    for (axle_id, axle) in axles.iter().enumerate() {
        let mut left = None;
        let mut right = None;
        for (i, wheel) in wheels.iter().enumerate().filter(|(_, w)| w.axle == axle_id) {
            if wheel.mount[0] < 0.0 {
                left = Some(i);
            } else if wheel.mount[0] > 0.0 {
                right = Some(i);
            }
        }
        if let (Some(left), Some(right)) = (left, right) {
            let transfer =
                axle.anti_roll_rate * (states[left].compression - states[right].compression);
            if states[left].grounded {
                states[left].load = (states[left].load + transfer).max(0.0);
            }
            if states[right].grounded {
                states[right].load = (states[right].load - transfer).max(0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ackermann_inner_wheel_steers_more_in_each_direction() {
        assert!(steering_angle(0.4, 2.5, 0.8) > steering_angle(0.4, 2.5, -0.8));
        assert!(steering_angle(-0.4, 2.5, -0.8) < steering_angle(-0.4, 2.5, 0.8));
        assert_eq!(steering_angle(0.0, 2.5, 0.8), 0.0);
    }

    #[test]
    fn wheel_impulse_respects_inertia_and_brake_cannot_reverse_rotation() {
        let mut wheel = WheelState::default();
        wheel.spin(2.0, 120.0, 0.0);
        assert!((wheel.angular_speed - 0.25).abs() < 1e-6);
        assert!(wheel.rotation > 0.0);
        wheel.spin(2.0, 0.0, 1e4);
        assert_eq!(wheel.angular_speed, 0.0);
    }
}
