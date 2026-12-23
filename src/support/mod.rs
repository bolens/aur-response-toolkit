//! In-house replacements for third-party crates.
//!
//! Rattle has no package registry, so everything outside its standard library
//! lives here. `tests-rust/support.rs` compares each with the crate it replaced.

pub mod clock;
#[cfg_attr(not(feature = "rattle"), path = "../../foreign/system.rs")]
mod foreign;
pub mod gzip;
pub mod json;
pub mod process;
pub mod regex;
pub mod sha256;
pub mod toml;
mod unicode_digits;
pub mod walk;
