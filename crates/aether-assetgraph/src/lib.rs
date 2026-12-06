//! Asset dependency graph keyed by `.aether.meta` UUIDs.
//!
//! [`catalog`] joins [`aether_core::asset_meta::AssetRegistry`] with the content
//! library index. Scene JSON, `.aether` text, glTF URIs, and OBJ/MTL refs from
//! [`aether_validate::load_assets`] become edges. Diagnostics are
//! [`aether_diag::Diagnostic`] values (`AE-REF-*`).

mod catalog;
mod cli;
mod graph;
mod migrate;
mod paths;
mod relocate;
mod scan;

pub use aether_core::asset_meta::AssetId;
pub use catalog::AssetRecord;
pub use cli::{cli, run, RunOutput, EXIT_ERRORS, EXIT_OK, EXIT_USAGE, SCHEMA};
pub use graph::{load, Edge, Graph};
pub use migrate::{migrate_guids, MigrateReport};
pub use relocate::{apply_move, plan_move, ApplyOptions, MoveEdit, MovePlan, Replacement};
pub use scan::MissingRef;
