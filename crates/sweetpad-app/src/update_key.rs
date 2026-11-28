//! The ed25519 public key used to verify downloaded release installers.
//!
//! Replaced by `xtask keygen` before the first public release (Task 41). While all zeros,
//! automatic update checks are disabled.

pub const PUBLIC_KEY: [u8; 32] = [0u8; 32];
