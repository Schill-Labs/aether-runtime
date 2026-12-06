use crate::MotionError;
use aether_diag::codes::MM_SCHEMA;
use glam::{DQuat, DVec2, DVec3, Vec2, Vec3};
use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

/// Selects a skeleton joint and assigns separate weights to position and velocity.
#[derive(Clone, Copy, Debug)]
pub struct BoneChannel {
    pub joint: usize,
    pub position_weight: f32,
    pub velocity_weight: f32,
}

/// A future root sample with separate planar position and facing weights.
#[derive(Clone, Copy, Debug)]
pub struct TrajectoryChannel {
    pub seconds: f32,
    pub position_weight: f32,
    pub facing_weight: f32,
}

/// Root transform in metres and radians. +Y is up, and yaw zero faces +Z.
#[derive(Clone, Copy, Debug)]
pub struct RootSample {
    pub position: Vec3,
    pub yaw: f32,
}

/// Root and component-space joint positions expressed in the same coordinates.
#[derive(Clone, Copy, Debug)]
pub struct ClipFrame<'a> {
    pub root: RootSample,
    pub bone_positions: &'a [Vec3],
}

/// Future root displacement (metres) and unit facing in current root-local XZ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrajectorySample {
    pub position: Vec2,
    pub facing: Vec2,
}

/// Defines the feature order shared by offline indexing and live queries.
#[derive(Clone, Debug)]
pub struct FeatureSchema {
    pub(crate) bones: Vec<BoneChannel>,
    pub(crate) trajectory: Vec<TrajectoryChannel>,
}

impl FeatureSchema {
    pub fn new(
        bones: Vec<BoneChannel>,
        trajectory: Vec<TrajectoryChannel>,
    ) -> Result<Self, MotionError> {
        let mut joints = BTreeSet::new();
        if bones.iter().any(|bone| !joints.insert(bone.joint)) {
            return Err(MotionError::new(
                &MM_SCHEMA,
                "bone channels must select distinct joints",
            ));
        }
        let mut last = 0.0;
        for channel in &trajectory {
            if !channel.seconds.is_finite() || channel.seconds <= last {
                return Err(MotionError::new(
                    &MM_SCHEMA,
                    "trajectory offsets must be finite, positive and strictly increasing",
                ));
            }
            last = channel.seconds;
        }
        let schema = Self { bones, trajectory };
        if !schema
            .groups()
            .all(|(_, weight)| weight.is_finite() && weight >= 0.0)
            || !schema.groups().any(|(_, weight)| weight > 0.0)
        {
            return Err(MotionError::new(
                &MM_SCHEMA,
                "weights must be finite and nonnegative, with at least one positive weight",
            ));
        }
        Ok(schema)
    }

    pub fn bones(&self) -> &[BoneChannel] {
        &self.bones
    }

    pub fn trajectory(&self) -> &[TrajectoryChannel] {
        &self.trajectory
    }

    pub(crate) fn groups(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.bones
            .iter()
            .flat_map(|bone| [(3, bone.position_weight), (3, bone.velocity_weight)])
            .chain(
                self.trajectory
                    .iter()
                    .flat_map(|sample| [(2, sample.position_weight), (2, sample.facing_weight)]),
            )
    }
}

impl RootSample {
    pub(crate) fn is_finite(self) -> bool {
        self.position.is_finite() && self.yaw.is_finite()
    }
}

impl ClipFrame<'_> {
    pub(crate) fn is_valid(self, schema: &FeatureSchema) -> bool {
        self.root.is_finite()
            && schema.bones.iter().all(|bone| {
                self.bone_positions
                    .get(bone.joint)
                    .is_some_and(|position| position.is_finite())
            })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RootTransform {
    pub(crate) position: DVec3,
    pub(crate) yaw: f64,
}

impl From<RootSample> for RootTransform {
    fn from(sample: RootSample) -> Self {
        Self {
            position: sample.position.as_dvec3(),
            yaw: wrap_angle(f64::from(sample.yaw)),
        }
    }
}

impl RootTransform {
    pub(crate) const IDENTITY: Self = Self {
        position: DVec3::ZERO,
        yaw: 0.0,
    };

    pub(crate) fn point(self, position: DVec3) -> DVec3 {
        self.position + DQuat::from_rotation_y(self.yaw) * position
    }

    pub(crate) fn then(self, local: Self) -> Self {
        Self {
            position: self.point(local.position),
            yaw: wrap_angle(self.yaw + local.yaw),
        }
    }

    pub(crate) fn inverse(self) -> Self {
        Self {
            position: DQuat::from_rotation_y(-self.yaw) * -self.position,
            yaw: -self.yaw,
        }
    }

    pub(crate) fn repeat(mut self, mut times: u64) -> Self {
        let mut result = Self::IDENTITY;
        while times != 0 {
            if times & 1 != 0 {
                result = result.then(self);
            }
            times >>= 1;
            self = self.then(self);
        }
        result
    }

    pub(crate) fn interpolate(self, next: Self, fraction: f64) -> Self {
        Self {
            position: self.position.lerp(next.position, fraction),
            yaw: self.yaw + wrap_angle(next.yaw - self.yaw) * fraction,
        }
    }
}

pub(crate) fn wrap_angle(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

pub(crate) fn facing(yaw: f64) -> DVec2 {
    let (sin, cos) = yaw.sin_cos();
    DVec2::new(sin, cos)
}
