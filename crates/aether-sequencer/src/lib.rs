//! Headless cinematic timeline evaluation. See `docs/cinematics/sequencer.md`.

mod curve;
mod time;

pub use curve::{Curve, CurveKey, Interpolation, Tangent};
pub use time::{Rate, Tick, TimeRange, TICKS_PER_SECOND};

use aether_diag::{CodeInfo, Diagnostic};
use std::fmt;

/// Validation error with a stable machine-readable diagnostic.
#[derive(Clone, Debug, PartialEq)]
pub struct Error(Box<Diagnostic>);

impl Error {
    fn new(info: &CodeInfo, message: impl Into<String>) -> Self {
        Self(Box::new(Diagnostic::new(info, message)))
    }

    pub fn diagnostic(&self) -> &Diagnostic {
        &self.0
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.0.code, self.0.message)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
#[test]
fn diagnostic_catalog_matches_registry() {
    let catalog = include_str!("../../../docs/diag/codes.json").replace("\r\n", "\n");
    assert_eq!(aether_diag::catalog_pretty(), catalog);
}
