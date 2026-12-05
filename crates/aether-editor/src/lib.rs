//! Headless editor core.
//!
//! Every scene edit made by Aether Studio's panels, its command palette or an agent goes through
//! [`EditorSession::execute`] (or an interactive [`EditorSession::begin_drag`]) and lands on one
//! undo history. The history stores per-object before/after images, so undo costs the size of the
//! edit, not the size of the scene.
//!
//! Edits made by code that still writes to the scene directly are picked up by
//! [`EditorSession::absorb_external`], which diffs against a mirror and records them on the same
//! history.

pub mod commands;
pub mod fields;
pub mod jiggle_fields;
pub mod history;
pub mod math;
pub mod pick;
pub mod session;
pub mod tx;

pub use commands::{registry, spec, validate_args, CommandKind, CommandSpec, Param, ParamKind};
pub use fields::{field_specs, FieldKind, FieldSpec};
pub use history::{History, HistoryEntry};
pub use pick::ViewCamera;
pub use session::{EditorSession, SnapSettings, Space, TransformOp};
pub use tx::Tx;
