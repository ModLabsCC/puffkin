//! Authentication and HTTP client utilities for Puffkin.

#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::panic))]

pub mod client;
pub mod jwt;

pub use client::build_client;
pub use p384;
