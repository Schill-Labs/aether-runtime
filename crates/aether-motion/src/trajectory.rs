use crate::features::{facing, wrap_angle, RootTransform};
use crate::{FeatureSchema, MotionError, RootSample, TrajectorySample};
use aether_diag::codes::MM_TRAJECTORY;
use glam::{DVec2, Vec2};
use std::f64::consts::LN_2;

#[derive(Clone, Copy, Debug)]
pub struct GamepadInput {
    /// Left stick. X is camera-right, Y is camera-forward.
    pub movement: Vec2,
    /// Right stick overrides facing when outside the dead zone. Otherwise face movement.
    pub look: Vec2,
    pub camera_yaw: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TrajectorySettings {
    /// Stick magnitude that produces zero intent, in [0, 1).
    pub dead_zone: f32,
    /// Speed at full stick deflection, in metres per second.
    pub max_speed: f32,
    /// Seconds to halve the difference between current and requested velocity.
    pub velocity_half_life: f32,
    /// Seconds to halve the shortest angular distance to requested facing.
    pub facing_half_life: f32,
}

/// Analytic planar prediction for constant stick input over the schema horizon.
#[derive(Clone, Copy, Debug)]
pub struct TrajectoryPredictor {
    settings: TrajectorySettings,
}

impl TrajectoryPredictor {
    pub fn new(settings: TrajectorySettings) -> Result<Self, MotionError> {
        if !(0.0..1.0).contains(&settings.dead_zone)
            || !settings.max_speed.is_finite()
            || settings.max_speed < 0.0
            || [settings.velocity_half_life, settings.facing_half_life]
                .iter()
                .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(MotionError::new(&MM_TRAJECTORY, "provide a dead zone in [0, 1), a nonnegative finite speed and positive finite half-lives"));
        }
        Ok(Self { settings })
    }

    /// Write one root-local sample per schema offset. Velocity is in world XZ.
    pub fn predict(
        &self,
        schema: &FeatureSchema,
        root: RootSample,
        world_velocity: Vec2,
        input: GamepadInput,
        output: &mut [TrajectorySample],
    ) -> Result<(), MotionError> {
        if !root.is_finite()
            || !world_velocity.is_finite()
            || !input.movement.is_finite()
            || !input.look.is_finite()
            || !input.camera_yaw.is_finite()
            || output.len() != schema.trajectory.len()
        {
            return Err(MotionError::new(&MM_TRAJECTORY, "provide finite root, velocity and gamepad input and one output slot per trajectory offset"));
        }
        let yaw = RootTransform::from(root).yaw;
        let camera_relative = wrap_angle(f64::from(input.camera_yaw)) - yaw;
        let movement = stick(input.movement, self.settings.dead_zone);
        let look = stick(input.look, self.settings.dead_zone);
        let velocity = rotate(world_velocity.as_dvec2(), -yaw);
        let target_velocity =
            rotate(movement, camera_relative) * f64::from(self.settings.max_speed);
        let look = if look == DVec2::ZERO { movement } else { look };
        let turn = if look == DVec2::ZERO {
            0.0
        } else {
            wrap_angle(look.x.atan2(look.y) + camera_relative)
        };
        let longest = schema
            .trajectory
            .last()
            .map_or(0.0, |sample| f64::from(sample.seconds));
        if longest * velocity.length().max(target_velocity.length()) > f64::from(f32::MAX) {
            return Err(MotionError::new(
                &MM_TRAJECTORY,
                "predicted displacement can exceed the finite f32 range",
            ));
        }
        let velocity_rate = LN_2 / f64::from(self.settings.velocity_half_life);
        let facing_rate = LN_2 / f64::from(self.settings.facing_half_life);
        for (sample, channel) in output.iter_mut().zip(&schema.trajectory) {
            let time = f64::from(channel.seconds);
            let u = velocity_rate * time;
            let old_time = -(-u).exp_m1() / velocity_rate;
            // Evaluate the small difference between time and old_time without cancellation.
            let new_time = if u < 1.0e-4 {
                time * u * (0.5 - u * (1.0 / 6.0 - u / 24.0))
            } else {
                time - old_time
            };
            *sample = TrajectorySample {
                position: (velocity * old_time + target_velocity * new_time).as_vec2(),
                facing: facing(turn * -(-facing_rate * time).exp_m1()).as_vec2(),
            };
        }
        Ok(())
    }
}

fn stick(value: Vec2, dead_zone: f32) -> DVec2 {
    let value = value.as_dvec2();
    let length = value.length();
    let dead_zone = f64::from(dead_zone);
    if length <= dead_zone {
        return DVec2::ZERO;
    }
    value / length * ((length.min(1.0) - dead_zone) / (1.0 - dead_zone))
}

fn rotate(value: DVec2, yaw: f64) -> DVec2 {
    let (sin, cos) = yaw.sin_cos();
    DVec2::new(cos * value.x + sin * value.y, cos * value.y - sin * value.x)
}
