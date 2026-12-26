use std::path::Path;
use std::time::Duration;

use super::{Storage, SystemTimes, ThreadTimes};

pub const fn current_thread() -> u64 {
    0
}

#[cfg(unix)]
fn usage() -> Option<libc::rusage> {
    // SAFETY: `rusage` holds only integers, so zeroes are a valid value.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid place for the result.
    let result = unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) };
    (result == 0).then_some(usage)
}

#[cfg(unix)]
pub fn process_cpu() -> Duration {
    let time = |time: libc::timeval| Duration::new(time.tv_sec as u64, time.tv_usec as u32 * 1_000);
    usage().map_or(Duration::ZERO, |usage| {
        time(usage.ru_utime) + time(usage.ru_stime)
    })
}

#[cfg(not(unix))]
pub const fn process_cpu() -> Duration {
    Duration::ZERO
}

pub const fn memory() -> Option<u64> {
    None
}

pub const fn peak_memory() -> Option<u64> {
    None
}

#[must_use]
pub const fn storage(_: &Path) -> Option<Storage> {
    None
}

pub const fn system_times() -> Option<SystemTimes> {
    None
}

pub const fn threads() -> Vec<ThreadTimes> {
    Vec::new()
}
