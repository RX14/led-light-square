//! The tile's system: the whole domain tree — the light's physics and
//! model, the bus, the measurements. Modules that touch registers carry
//! `#[cfg(target_os = "none")]` so the same tree builds for host tests.
//! `main.rs` is the doorway: entry point, init, spawn.
#![cfg_attr(not(test), no_std)]

pub mod light;
pub mod bus;
pub mod error;

#[cfg(target_os = "none")]
pub mod watchdog;


#[cfg(target_os = "none")]
pub mod measure;

// Host tests link no RTT logger, so defmt needs one of its own.
#[cfg(test)]
#[defmt::global_logger]
struct TestLogger;

#[cfg(test)]
unsafe impl defmt::Logger for TestLogger {
    fn acquire() {}
    unsafe fn write(_bytes: &[u8]) {}
    unsafe fn flush() {}
    unsafe fn release() {}
}
