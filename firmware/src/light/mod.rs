//! The light: its state over time and its physics.
pub mod mixer;
pub mod ramp;

// Writes hardware registers, so it exists only on the chip.
#[cfg(target_os = "none")]
pub mod output;
