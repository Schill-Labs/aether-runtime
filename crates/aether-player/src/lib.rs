//! The runtime parts of the player that other crates reuse, so the editor viewport draws a scene
//! with exactly the code the shipped game runs.

pub mod cli;
pub mod pak_loader;
pub mod plugin_host;
pub mod scene_runtime;
