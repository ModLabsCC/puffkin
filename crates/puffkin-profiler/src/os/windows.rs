use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null_mut, slice_from_raw_parts};
use std::time::Duration;

use windows_sys::Win32::Foundation::{FILETIME, HANDLE, LocalFree};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, GetSystemTimes, GetThreadDescription, GetThreadId,
    THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};
#[cfg(not(target_arch = "x86_64"))]
use windows_sys::Win32::System::Threading::{GetProcessTimes, GetThreadTimes};
#[cfg(target_arch = "x86_64")]
use windows_sys::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};

use super::{Storage, SystemTimes, ThreadTimes};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    /// Opens the process's next thread after `thread`. Toolhelp would list the whole system.
    fn NtGetNextThread(
        process: HANDLE,
        thread: HANDLE,
        access: u32,
        attributes: u32,
        flags: u32,
        next: *mut HANDLE,
    ) -> i32;
}

const EMPTY_TIME: FILETIME = FILETIME {
    dwLowDateTime: 0,
    dwHighDateTime: 0,
};

/// The value in units of 100 ns.
const fn ticks(time: FILETIME) -> u64 {
    (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64
}

#[cfg(not(target_arch = "x86_64"))]
const fn duration(kernel: FILETIME, user: FILETIME) -> Duration {
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

pub fn current_thread() -> u64 {
    // SAFETY: No preconditions.
    u64::from(unsafe { GetCurrentThreadId() })
}

/// Converts thread and process cycles, which the time stamp counter measures.
///
/// Windows also reports CPU times, but it adds to them only at the 64 timer interrupts per
/// second. Work that repeats with every game tick falls in step with those, which can make the
/// same load read as almost nothing or as several times its size.
#[cfg(target_arch = "x86_64")]
fn cycle_time(cycles: u64) -> Duration {
    use crate::now_ns;
    use std::sync::OnceLock;

    const CALIBRATION: Duration = Duration::from_millis(10);
    static NANOS_PER_CYCLE: OnceLock<f64> = OnceLock::new();
    let nanos_per_cycle = NANOS_PER_CYCLE.get_or_init(|| {
        let (started, first) = (now_ns(), cpu_clock_now());
        std::thread::sleep(CALIBRATION);
        (now_ns() - started) as f64 / (cpu_clock_now() - first) as f64
    });
    Duration::from_nanos((cycles as f64 * nanos_per_cycle) as u64)
}

#[cfg(target_arch = "x86_64")]
pub fn process_cpu() -> Duration {
    let mut cycles = 0;
    // SAFETY: `cycles` is a valid place for the result.
    let ok = unsafe { QueryProcessCycleTime(GetCurrentProcess(), &raw mut cycles) };
    if ok == 0 {
        return Duration::ZERO;
    }
    cycle_time(cycles)
}

#[cfg(not(target_arch = "x86_64"))]
pub fn process_cpu() -> Duration {
    let [mut created, mut exited, mut kernel, mut user] = [EMPTY_TIME; 4];
    // SAFETY: All four pointers are valid places for the results.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if ok == 0 {
        return Duration::ZERO;
    }
    duration(kernel, user)
}

fn memory_counters() -> Option<PROCESS_MEMORY_COUNTERS> {
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    // SAFETY: `counters` is valid for `size` bytes.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, size) };
    (ok != 0).then_some(counters)
}

pub fn memory() -> Option<u64> {
    memory_counters().map(|counters| counters.WorkingSetSize as u64)
}

pub fn peak_memory() -> Option<u64> {
    memory_counters().map(|counters| counters.PeakWorkingSetSize as u64)
}

#[must_use]
pub fn storage(folder: &Path) -> Option<Storage> {
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let [mut free_bytes, mut total_bytes] = [0; 2];
    // SAFETY: `folder` ends with a zero and both results have a valid place.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            folder.as_ptr(),
            &raw mut free_bytes,
            &raw mut total_bytes,
            null_mut(),
        )
    };
    (ok != 0).then_some(Storage {
        free_bytes,
        total_bytes,
    })
}

pub fn system_times() -> Option<SystemTimes> {
    let [mut idle, mut kernel, mut user] = [EMPTY_TIME; 3];
    // SAFETY: All three pointers are valid places for the results.
    let ok = unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) };
    // Kernel time includes idle time.
    let total = ticks(kernel) + ticks(user);
    (ok != 0).then(|| SystemTimes {
        busy: total - ticks(idle),
        total,
    })
}

/// The current time in the unit of [`Thread::cpu_clock`].
#[cfg(target_arch = "x86_64")]
pub fn cpu_clock_now() -> u64 {
    // SAFETY: Every x86-64 processor has a time stamp counter, which also drives thread cycles.
    unsafe { std::arch::x86_64::_rdtsc() }
}

/// An open handle to a thread of this process.
pub struct Thread {
    pub id: u64,
    pub name: String,
    handle: OwnedHandle,
}

impl Thread {
    pub fn handle(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    /// CPU cycles used so far. Unlike the thread times it advances continuously.
    #[cfg(target_arch = "x86_64")]
    pub fn cpu_clock(&self) -> Option<u64> {
        let mut cycles = 0;
        // SAFETY: The handle is open and `cycles` is a valid place for the result.
        let ok = unsafe { QueryThreadCycleTime(self.handle(), &raw mut cycles) };
        (ok != 0).then_some(cycles)
    }

    #[cfg(target_arch = "x86_64")]
    fn cpu(&self) -> Option<Duration> {
        self.cpu_clock().map(cycle_time)
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn cpu(&self) -> Option<Duration> {
        let [mut created, mut exited, mut kernel, mut user] = [EMPTY_TIME; 4];
        // SAFETY: The handle is open and all four pointers are valid places for the results.
        let ok = unsafe {
            GetThreadTimes(
                self.handle(),
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        };
        (ok != 0).then(|| duration(kernel, user))
    }
}

fn name(thread: &OwnedHandle, id: u64) -> String {
    let mut description = null_mut();
    // SAFETY: The handle is open and `description` is a valid place for the result.
    let result = unsafe { GetThreadDescription(thread.as_raw_handle(), &raw mut description) };
    let mut name = String::new();
    if result >= 0 && !description.is_null() {
        // SAFETY: On success the description is a null-terminated string that we own.
        unsafe {
            let mut length = 0;
            while *description.add(length) != 0 {
                length += 1;
            }
            name = String::from_utf16_lossy(&*slice_from_raw_parts(description, length));
            LocalFree(description.cast());
        }
    }
    if name.is_empty() {
        name = format!("thread-{id}");
    }
    name
}

pub fn open_threads() -> Vec<Thread> {
    const ACCESS: u32 = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
    let mut threads: Vec<Thread> = Vec::new();
    loop {
        let previous = threads.last().map_or(null_mut(), Thread::handle);
        let mut next = null_mut();
        // SAFETY: `previous` is null or an open thread handle, and `next` is a valid place.
        let status =
            unsafe { NtGetNextThread(GetCurrentProcess(), previous, ACCESS, 0, 0, &raw mut next) };
        if status < 0 {
            return threads;
        }
        // SAFETY: On success `next` is a new handle that nothing else owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(next) };
        // SAFETY: The handle is open.
        let id = u64::from(unsafe { GetThreadId(handle.as_raw_handle()) });
        threads.push(Thread {
            id,
            name: name(&handle, id),
            handle,
        });
    }
}

pub fn threads() -> Vec<ThreadTimes> {
    open_threads()
        .into_iter()
        .filter_map(|thread| {
            let cpu = thread.cpu()?;
            Some(ThreadTimes {
                id: thread.id,
                name: thread.name,
                cpu,
            })
        })
        .collect()
}
