//! Pure, WASM-safe core of Fjord.
//!
//! Holds schema parsing, ignore rules, encryption envelopes, key wrapping,
//! access policy, merge logic and privacy detectors (`SPEC.md` §2, §5).
//!
//! This crate MUST compile for `wasm32-unknown-unknown` and MUST NOT use the
//! filesystem, network, threads or process spawning.

#![no_std]

extern crate alloc;

pub mod access;
pub mod capture;
pub mod config;
pub mod extract;
pub mod id;
pub mod ignore;
pub mod manifest;
pub mod note;
pub mod sidecar;
pub mod time;
pub mod vault;
pub mod zone;

/// Fjord version, taken from the workspace package version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::VERSION;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
