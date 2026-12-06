//! `aether-asset` CLI front end.
//!
//! The library lives in `aether_host::assetkit` so the host's agent tools (`asset_inspect`,
//! `asset_validate`, `asset_fix`, `asset_plan`, `asset_gameready`) call the very same functions
//! the CLI does. A separate crate cannot be linked into the host binary while it depends on the
//! host, so the code moved into the host and this crate re-exports it.

pub use aether_host::assetkit::*;
