//! The tile's system: the whole domain tree — the light's physics and
//! model, the bus, the measurements. Modules that touch registers carry
//! `#[cfg(target_os = "none")]` so the same tree builds for host tests.
//! `main.rs` is the doorway: entry point, init, spawn.
#![cfg_attr(not(test), no_std)]

pub mod light;
