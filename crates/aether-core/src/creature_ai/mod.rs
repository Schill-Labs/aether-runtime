//! Gameplay AI components keyed by canonical world entities.
//!
//! The simulation runtime owns one [AiWorld](world::AiWorld) and calls its
//! fixed-step entry point with world queries. Spawn packs with existing entity
//! IDs. Use the animation sink for pose inputs and drain attack events in the
//! authoritative combat system. Weather supplies visibility in metres, while
//! building supplies ordered carve events. Neither callback owns the AI clock.
//!
//! The runtime should keep active agents and committed leap landings in loaded
//! sectors and reject build placements that overlap occupied agent capsules.
//! Leaps and drops commit to authored clear trajectories once started.
//!
//! Sector tiles contain a static bake and source geometry. Save them with
//! Serde and restore runtime structures separately before the first AI tick.
//! Carves rebuild overlapping voxels and restitch the loaded polygon graph.

pub mod archetype;
pub mod locomotion;
pub mod pack;
pub mod perception;
pub mod world;
