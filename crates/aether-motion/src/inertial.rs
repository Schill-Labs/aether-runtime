use crate::MotionError;
use aether_diag::codes::MM_BLEND;
use glam::{DQuat, DVec3, Quat, Vec3};

/// Joint-local transform and its time derivatives, expressed in the parent frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointMotion {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub linear_velocity: Vec3,
    /// Parent-space angular velocity in radians per second.
    pub angular_velocity: Vec3,
    pub scale_velocity: Vec3,
}

impl JointMotion {
    fn is_valid(self) -> bool {
        self.rotation.is_finite()
            && self.rotation.to_array() != [0.0; 4]
            && [
                self.translation,
                self.scale,
                self.linear_velocity,
                self.angular_velocity,
                self.scale_velocity,
            ]
            .into_iter()
            .all(Vec3::is_finite)
    }
}

/// One joint's inertial residual after a cut. Keep one per joint until the blend settles.
#[derive(Clone, Copy, Debug)]
pub struct Inertialization {
    translation: Residual,
    rotation: Residual,
    scale: Residual,
    rate: f64,
}

#[derive(Clone, Copy, Debug)]
struct Residual {
    offset: DVec3,
    velocity: DVec3,
}

impl Residual {
    fn decay(self, rate: f64, elapsed: f64, falloff: f64) -> (DVec3, DVec3) {
        let slope = self.velocity + self.offset * rate;
        (
            (self.offset + slope * elapsed) * falloff,
            (self.velocity - slope * (rate * elapsed)) * falloff,
        )
    }
}

impl Inertialization {
    /// Capture outgoing minus incoming offsets and velocities at the cut.
    /// A stationary residual reaches half its initial magnitude at `half_life` seconds.
    pub fn new(
        outgoing: JointMotion,
        incoming: JointMotion,
        half_life: f32,
    ) -> Result<Self, MotionError> {
        if !outgoing.is_valid()
            || !incoming.is_valid()
            || !half_life.is_finite()
            || half_life <= 0.0
        {
            return Err(MotionError::new(&MM_BLEND, "provide finite joint transforms, nonzero rotations, finite velocities and a positive finite half-life"));
        }
        let rotation = (outgoing.rotation.as_dquat().normalize()
            * incoming.rotation.as_dquat().normalize().conjugate())
        .normalize();
        let shortest = if rotation.w.is_sign_negative() {
            -rotation
        } else {
            rotation
        };
        let vector = DVec3::new(shortest.x, shortest.y, shortest.z);
        let length = vector.length();
        let log = if length < 1.0e-8 {
            // The small-angle limit retains offsets below glam's axis-angle cutoff.
            2.0 * vector
        } else {
            vector * (2.0 * length.atan2(shortest.w) / length)
        };
        let angular =
            outgoing.angular_velocity.as_dvec3() - shortest * incoming.angular_velocity.as_dvec3();
        Ok(Self {
            translation: Residual {
                offset: outgoing.translation.as_dvec3() - incoming.translation.as_dvec3(),
                velocity: outgoing.linear_velocity.as_dvec3() - incoming.linear_velocity.as_dvec3(),
            },
            rotation: Residual {
                offset: log,
                velocity: inverse_left_jacobian(log, angular),
            },
            scale: Residual {
                offset: outgoing.scale.as_dvec3() - incoming.scale.as_dvec3(),
                velocity: outgoing.scale_velocity.as_dvec3() - incoming.scale_velocity.as_dvec3(),
            },
            // Positive solution of (1 + x) exp(-x) = 0.5.
            rate: 1.678_346_990_016_660_5 / f64::from(half_life),
        })
    }

    /// Evaluate the residual using elapsed seconds since the cut and the incoming joint at that time.
    /// Returned velocities can seed another cut without evaluating the original clip again.
    pub fn sample(&self, incoming: JointMotion, elapsed: f32) -> Result<JointMotion, MotionError> {
        if !incoming.is_valid() || !elapsed.is_finite() || elapsed < 0.0 {
            return Err(MotionError::new(
                &MM_BLEND,
                "provide a valid incoming joint and finite nonnegative elapsed time",
            ));
        }
        let time = f64::from(elapsed);
        let falloff = (-self.rate * time).exp();
        let (position, velocity) = self.translation.decay(self.rate, time, falloff);
        let (scale, scale_velocity) = self.scale.decay(self.rate, time, falloff);
        let (log, log_velocity) = self.rotation.decay(self.rate, time, falloff);
        let offset = DQuat::from_scaled_axis(log);
        let result = JointMotion {
            translation: (incoming.translation.as_dvec3() + position).as_vec3(),
            rotation: (offset * incoming.rotation.as_dquat().normalize())
                .normalize()
                .as_quat(),
            scale: (incoming.scale.as_dvec3() + scale).as_vec3(),
            linear_velocity: (incoming.linear_velocity.as_dvec3() + velocity).as_vec3(),
            angular_velocity: (left_jacobian(log, log_velocity)
                + offset * incoming.angular_velocity.as_dvec3())
            .as_vec3(),
            scale_velocity: (incoming.scale_velocity.as_dvec3() + scale_velocity).as_vec3(),
        };
        if !result.is_valid() {
            return Err(MotionError::new(
                &MM_BLEND,
                "the blended joint exceeds the finite f32 range",
            ));
        }
        Ok(result)
    }
}

// Convert between rotation-vector rates and parent-space angular velocity.
fn left_jacobian(log: DVec3, rate: DVec3) -> DVec3 {
    let theta = log.length();
    let square = theta * theta;
    let (a, b) = if theta < 1.0e-3 {
        (0.5 - square / 24.0, 1.0 / 6.0 - square / 120.0)
    } else {
        (
            (1.0 - theta.cos()) / square,
            (1.0 - theta.sin() / theta) / square,
        )
    };
    let cross = log.cross(rate);
    rate + a * cross + b * log.cross(cross)
}

fn inverse_left_jacobian(log: DVec3, angular: DVec3) -> DVec3 {
    let theta = log.length();
    let square = theta * theta;
    let c = if theta < 1.0e-3 {
        1.0 / 12.0 + square / 720.0
    } else {
        let half = theta * 0.5;
        (1.0 - half / half.tan()) / square
    };
    let cross = log.cross(angular);
    angular - 0.5 * cross + c * log.cross(cross)
}
