//! Copies the stacks of running threads and unwinds the copies.
//!
//! A stopped thread can hold any lock, including the heap's. While one is stopped, this code
//! only copies memory into buffers that already exist.

#[cfg_attr(
    any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(windows, target_arch = "x86_64")
    ),
    path = "sampler/threads.rs"
)]
#[cfg_attr(
    not(any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(windows, target_arch = "x86_64")
    )),
    path = "sampler/unsupported.rs"
)]
mod imp;

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub use imp::watch_crashes;
pub use imp::{IS_SUPPORTED, Sampler};

use crate::scope::Tag;

/// The thread a sample belongs to.
#[derive(Clone, Copy)]
pub struct ThreadRef<'a> {
    pub id: u64,
    pub name: &'a str,
    pub tag: Tag,
}

/// One unwound stack, innermost frame first. Every address points into its call instruction.
#[derive(Clone, Copy)]
pub struct Stack<'a> {
    pub frames: &'a [u64],
    /// The thread was blocked in the operating system instead of running.
    pub waiting: bool,
}
