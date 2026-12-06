//! Budgeted world partition streaming and open-world authoring.

pub mod actor;
pub mod grid;
pub mod hlod;
pub mod instance;
pub mod stream;

use aether_diag::{CodeInfo, Diagnostic};
use std::fmt;

pub use aether_core::large_world::WorldPos;

/// A typed diagnostic emitted by a world partition operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldError {
    info: &'static CodeInfo,
    message: String,
}

impl WorldError {
    pub(crate) fn new(info: &'static CodeInfo, message: impl Into<String>) -> Self {
        Self {
            info,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.info.code
    }

    pub fn diagnostic(&self) -> Diagnostic {
        Diagnostic::new(self.info, &self.message)
    }
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message)
    }
}

impl std::error::Error for WorldError {}
