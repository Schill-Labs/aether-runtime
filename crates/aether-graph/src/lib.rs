//! Typed gameplay graphs for an explicitly ticked, deterministic runtime.
#![forbid(unsafe_code)]

mod model;
mod validate;
pub use model::*;

use aether_diag::{CodeInfo, Diagnostic};
use std::fmt;

/// A registered Aether diagnostic with an optional graph or source location.
#[derive(Clone, Debug)]
pub struct GraphError(Box<Diagnostic>);

impl GraphError {
    pub(crate) fn new(code: &CodeInfo, message: impl Into<String>) -> Self {
        Self(Box::new(Diagnostic::new(code, message)))
    }

    pub(crate) fn at(mut self, span: String) -> Self {
        self.0.span = Some(span);
        self
    }

    pub fn diagnostic(&self) -> &Diagnostic {
        &self.0
    }
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for GraphError {}
