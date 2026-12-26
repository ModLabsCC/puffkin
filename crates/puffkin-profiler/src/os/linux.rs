use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use super::{Storage, SystemTimes, ThreadTimes};

pub fn current_thread() -> u64 {
    // SAFETY: `gettid` has no preconditions.
    let id = unsafe { libc::syscall(libc::SYS_gettid) };
    id as u64
}

fn read_clock(clock: libc::clockid_t) -> Option<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid place for the result.
    let result = unsafe { libc::clock_gettime(clock, &raw mut time) };
    (result == 0).then(|| Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

pub fn process_cpu() -> Duration {
    read_clock(libc::CLOCK_PROCESS_CPUTIME_ID).unwrap_or_default()
}

/// Reads a `kB` field of `/proc/self/status`.
fn status_kib(field: &str) -> Option<u64> {
    fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix(field))?
        .split_ascii_whitespace()
        .next()?
        .parse()
        .ok()
}

pub fn memory() -> Option<u64> {
    status_kib("VmRSS:").map(|kib| kib * 1024)
}

pub fn peak_memory() -> Option<u64> {
    status_kib("VmHWM:").map(|kib| kib * 1024)
}

#[must_use]
pub fn storage(folder: &Path) -> Option<Storage> {
    let folder = CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statvfs` holds only integers, so zeroes are a valid value.
    let mut found: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `folder` ends with a zero byte and `found` is a valid place for the result.
    let result = unsafe { libc::statvfs(folder.as_ptr(), &raw mut found) };
    let block = found.f_frsize as u64;
    (result == 0).then(|| Storage {
        free_bytes: found.f_bavail as u64 * block,
        total_bytes: found.f_blocks as u64 * block,
    })
}

pub fn system_times() -> Option<SystemTimes> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    // user nice system idle iowait irq softirq steal; guest time is already part of user.
    let fields: Vec<u64> = stat
        .lines()
        .next()?
        .split_ascii_whitespace()
        .skip(1)
        .take(8)
        .map_while(|field| field.parse().ok())
        .collect();
    let total = fields.iter().sum::<u64>();
    let idle = fields.get(3)? + fields.get(4)?;
    Some(SystemTimes {
        busy: total - idle,
        total,
    })
}

/// The current time in the unit of [`Thread::cpu_clock`].
pub fn cpu_clock_now() -> u64 {
    crate::now_ns()
}

/// A thread of this process. The id stays valid until the thread exits.
pub struct Thread {
    pub id: u64,
    pub name: String,
}

impl Thread {
    /// CPU time in nanoseconds, or `None` once the thread is gone.
    pub fn cpu_clock(&self) -> Option<u64> {
        // Linux `MAKE_THREAD_CPUCLOCK(tid, CPUCLOCK_SCHED)`.
        const CPUCLOCK_SCHED_PER_THREAD: libc::clockid_t = 2 | 4;
        let clock = (!(self.id as libc::clockid_t) << 3) | CPUCLOCK_SCHED_PER_THREAD;
        read_clock(clock).map(|time| time.as_nanos() as u64)
    }
}

pub fn open_threads() -> Vec<Thread> {
    let Ok(tasks) = fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    tasks
        .filter_map(|task| {
            let task = task.ok()?;
            let id = task.file_name().to_str()?.parse().ok()?;
            let name = fs::read_to_string(task.path().join("comm")).ok()?;
            Some(Thread {
                id,
                name: name.trim_end().to_owned(),
            })
        })
        .collect()
}

pub fn threads() -> Vec<ThreadTimes> {
    open_threads()
        .into_iter()
        .filter_map(|thread| {
            let cpu = Duration::from_nanos(thread.cpu_clock()?);
            Some(ThreadTimes {
                id: thread.id,
                name: thread.name,
                cpu,
            })
        })
        .collect()
}
