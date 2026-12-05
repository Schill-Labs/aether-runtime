//! Structured diagnostics and validation errors for `aether-ik`.
//!
//! All diagnostic codes use the unique prefix `AE-IKL-NNNN`, matching Aether's
//! diagnostic convention so findings can be forwarded directly into `aether-diag`
//! without pulling `aether-diag` as a compile-time dependency.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Stable diagnostic code constants emitted by `aether-ik`.
pub mod codes {
    /// Skeleton contains a parent cycle.
    pub const SKELETON_CYCLE: &str = "AE-IKL-0001";
    /// Joint index is out of bounds for the skeleton or pose.
    pub const JOINT_OUT_OF_RANGE: &str = "AE-IKL-0002";
    /// Pose joint count does not match the skeleton joint count.
    pub const POSE_LENGTH_MISMATCH: &str = "AE-IKL-0003";
    /// Chain has too few joints (must have at least 2 for chain solvers, 3 for two-bone).
    pub const CHAIN_TOO_SHORT: &str = "AE-IKL-0004";
    /// Chain contains duplicate joint indices or invalid hierarchy linkage.
    pub const CHAIN_INVALID_TOPOLOGY: &str = "AE-IKL-0005";
    /// Two-bone limb has degenerate (near-zero) bone length.
    pub const DEGENERATE_BONE_LENGTH: &str = "AE-IKL-0006";
    /// Non-finite (`NaN` or `Inf`) scalar, vector, or quaternion input detected.
    pub const NON_FINITE_INPUT: &str = "AE-IKL-0007";
    /// Invalid angular or stretch constraint bounds (`min > max`, negative cone, etc.).
    pub const INVALID_CONSTRAINT: &str = "AE-IKL-0008";
    /// Invalid solver configuration parameter (e.g. non-positive half-life or negative weight).
    pub const INVALID_CONFIG: &str = "AE-IKL-0009";
    /// Look-at configuration has no active bones or invalid aim/up axis.
    pub const INVALID_LOOK_AT_RIG: &str = "AE-IKL-0010";
    /// Foot IK configuration references invalid pelvis or limb bones.
    pub const INVALID_FOOT_RIG: &str = "AE-IKL-0011";
    /// Secondary motion stage was invoked out of canonical order (must run after IK).
    pub const PIPELINE_ORDER_VIOLATION: &str = "AE-IKL-0012";
}

/// Complete list of `AE-IKL-*` codes owned by this crate.
pub const ALL_CODES: &[&str] = &[
    codes::SKELETON_CYCLE,
    codes::JOINT_OUT_OF_RANGE,
    codes::POSE_LENGTH_MISMATCH,
    codes::CHAIN_TOO_SHORT,
    codes::CHAIN_INVALID_TOPOLOGY,
    codes::DEGENERATE_BONE_LENGTH,
    codes::NON_FINITE_INPUT,
    codes::INVALID_CONSTRAINT,
    codes::INVALID_CONFIG,
    codes::INVALID_LOOK_AT_RIG,
    codes::INVALID_FOOT_RIG,
    codes::PIPELINE_ORDER_VIOLATION,
];

/// Severity level for an IK diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IkSeverity {
    Error,
    Warning,
    Info,
}

/// Structured error or validation diagnostic produced by `aether-ik`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IkError {
    pub code: String,
    pub severity: IkSeverity,
    pub message: String,
    pub span: Option<String>,
}

impl IkError {
    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            severity: IkSeverity::Error,
            message: message.into(),
            span: None,
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            severity: IkSeverity::Warning,
            message: message.into(),
            span: None,
        }
    }

    pub fn with_span(mut self, span: impl Into<String>) -> Self {
        self.span = Some(span.into());
        self
    }
}

impl fmt::Display for IkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.span {
            Some(span) => write!(f, "{} [{}]: {}", self.code, span, self.message),
            None => write!(f, "{}: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for IkError {}

/// Convenience result alias for fallible IK construction and validation.
pub type IkResult<T> = Result<T, IkError>;
