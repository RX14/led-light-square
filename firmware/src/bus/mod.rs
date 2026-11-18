//! The bus: the wire and the conversation over it.
pub mod message;
pub mod handler;

// Touches registers, so it exists only on the chip.
#[cfg(target_os = "none")]
pub mod link;
