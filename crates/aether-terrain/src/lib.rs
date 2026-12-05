#![warn(missing_docs)]
//! Pure-Rust, deterministic heightmap terrain and procedural foliage/prop scatter for Aether.
//!
//! Zero GPU requirement: all heightfield storage, sampling, erosion, quadtree CDLOD/geoclipmap
//! selection, render-ready mesh & morph data, collision heightfield queries, auto-splat layering,
//! and tile-seamless scatter placement run purely on the CPU with fixed seeds and reproducible
//! outputs across platforms.
