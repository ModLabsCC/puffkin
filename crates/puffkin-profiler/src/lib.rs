//! Tick statistics, thread sampling and profile reports.
//!
//! Game code marks what it is doing with [`scope`]. [`stats`] keeps the always-on numbers and
//! [`capture`] samples every thread on demand and turns the samples into a [`report::Report`].

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::panic))]

pub mod alloc;
pub mod capture;
mod clock;
pub mod cost;
pub mod crash;
pub mod dump;
mod os;
pub mod report;
mod sampler;
pub mod scope;
pub mod stats;
mod symbols;

pub use clock::now_ns;
pub use os::{Storage, storage};
