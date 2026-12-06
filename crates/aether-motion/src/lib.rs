//! Motion matching over uniformly sampled clips on a shared skeleton.

#![forbid(unsafe_code)]

mod database;
mod features;
mod inertial;
mod trajectory;

pub use database::{
    Clip, PoseDatabase, PoseId, PoseMatch, PoseQuery, SearchOptions, SearchScratch,
};
pub use features::{
    BoneChannel, ClipFrame, FeatureSchema, RootSample, TrajectoryChannel, TrajectorySample,
};
pub use inertial::{Inertialization, JointMotion};
pub use trajectory::{GamepadInput, TrajectoryPredictor, TrajectorySettings};

use aether_diag::{CodeInfo, Diagnostic};
use std::fmt;

/// Validation failure with a stable Aether diagnostic code.
#[derive(Debug)]
pub struct MotionError {
    info: &'static CodeInfo,
    message: String,
}

impl MotionError {
    fn new(info: &'static CodeInfo, message: impl Into<String>) -> Self {
        Self {
            info,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.info.code
    }

    pub fn into_diagnostic(self) -> Diagnostic {
        Diagnostic::new(self.info, self.message)
    }
}

impl fmt::Display for MotionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message)
    }
}

impl std::error::Error for MotionError {}
