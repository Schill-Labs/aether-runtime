//! CPU-side authoring and compilation of fragment material graphs for Standard PBR.
#![forbid(unsafe_code)]

mod compile;
mod fold;
mod graph;
mod validate;
mod wgsl;

pub use compile::{CompiledMaterial, InstanceBindings, MaterialInstance, PermutationKey};

pub use graph::{
    BinaryOp, ColorSpace, Input, MaterialFunction, MaterialGraph, Node, NodeId, PbrSlot,
    TextureParameter, UnaryOp, Value, ValueType,
};
pub use validate::ValidatedGraph;
pub use wgsl::{BindingLayout, ParameterBinding, TextureBinding, MATERIAL_GROUP};

use aether_diag::{CodeInfo, Diagnostic};
use std::fmt;

/// A compiler or instance error with a registered diagnostic and authoring location.
#[derive(Clone, Debug)]
pub struct MaterialError(Box<Diagnostic>);

impl MaterialError {
    pub fn diagnostic(&self) -> &Diagnostic {
        &self.0
    }

    fn new(code: &CodeInfo, span: impl Into<String>, message: impl Into<String>) -> Self {
        Self(Box::new(Diagnostic::new(code, message).with_span(span)))
    }
}

impl fmt::Display for MaterialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = self.diagnostic();
        write!(
            f,
            "{}: {}: {}",
            d.code,
            d.span.as_deref().unwrap_or("material"),
            d.message
        )
    }
}

impl std::error::Error for MaterialError {}
type Result<T> = std::result::Result<T, MaterialError>;
