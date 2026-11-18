//! The bus: the wire and the conversation over it.
pub mod message;

// Perform commands against hardware, so they exist only on the chip.
#[cfg(target_os = "none")]
pub mod handler;
#[cfg(target_os = "none")]
pub mod link;
