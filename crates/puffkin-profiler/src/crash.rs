//! Crashes that are no panics, like an overflowed stack or an abort. The operating system ends the
//! process for them without running the panic hook.

use std::io;

/// What the system ended the process for.
#[derive(Debug)]
pub struct Crash {
    pub cause: &'static str,
    pub thread: String,
    /// The names of the running functions, innermost first, without the middle of a deep stack.
    pub functions: Vec<String>,
}

/// Calls `report` on a thread of its own when the process crashes, and lets it crash afterwards.
/// Only Linux supports this, on other systems it does nothing.
///
/// Call it once, before anything else that handles the signals of a crash, like the Wasm runtime.
/// They pass on what is not theirs.
#[cfg_attr(
    not(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )),
    expect(unused_variables, clippy::unnecessary_wraps)
)]
pub fn watch(report: fn(&Crash)) -> io::Result<()> {
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    crate::sampler::watch_crashes(report)?;
    Ok(())
}
