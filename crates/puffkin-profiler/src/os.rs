//! CPU and memory numbers from the operating system.

use std::time::Duration;

#[cfg_attr(any(target_os = "linux", target_os = "android"), path = "os/linux.rs")]
#[cfg_attr(windows, path = "os/windows.rs")]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "android", windows)),
    path = "os/other.rs"
)]
mod platform;

pub use platform::current_thread;
#[cfg(any(target_os = "linux", all(windows, target_arch = "x86_64")))]
pub use platform::{Thread, cpu_clock_now, open_threads};
pub use platform::{memory, peak_memory, process_cpu, storage, system_times, threads};

/// Running CPU totals of the machine, in the same arbitrary unit.
#[derive(Clone, Copy, Debug)]
pub struct SystemTimes {
    pub busy: u64,
    pub total: u64,
}

/// The disk or volume a folder is on.
#[derive(Clone, Copy, Debug)]
pub struct Storage {
    /// What this process may still use.
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// CPU time a thread has used since it started.
#[derive(Clone, Debug)]
pub struct ThreadTimes {
    pub id: u64,
    pub name: String,
    pub cpu: Duration,
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;
    use std::sync::mpsc::TryRecvError;
    use std::time::Instant;

    const DEADLINE: Duration = Duration::from_secs(20);

    /// A game tick is often shorter than the timer interval some system clocks advance by.
    #[cfg(any(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn a_short_burst_of_work_is_counted() {
        let started = Instant::now();
        let mut last = process_cpu();
        let mut smallest_step = Duration::MAX;
        // Threads of other tests can make a step longer, but none shorter than the clock's.
        while smallest_step > Duration::from_millis(2) {
            assert!(started.elapsed() < DEADLINE, "{smallest_step:?}");
            std::hint::spin_loop();
            let now = process_cpu();
            let step = now.saturating_sub(last);
            if !step.is_zero() {
                smallest_step = smallest_step.min(step);
                last = now;
            }
        }
    }

    #[test]
    fn storage_belongs_to_the_folder() {
        let storage = storage(&std::env::temp_dir()).unwrap();
        assert!(storage.free_bytes <= storage.total_bytes, "{storage:?}");
        assert!(storage.total_bytes > 1 << 20, "{storage:?}");
        assert!(super::storage(std::path::Path::new("does/not/exist")).is_none());
    }

    #[test]
    fn a_named_busy_thread_is_charged_its_cpu_time() {
        let started = Instant::now();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let busy = std::thread::Builder::new()
            .name("busy-thread".into())
            .spawn(move || {
                while stopped.try_recv() == Err(TryRecvError::Empty) {
                    std::hint::spin_loop();
                }
            })
            .unwrap();
        // How long this takes depends on what else the computer does.
        let thread = loop {
            assert!(started.elapsed() < DEADLINE, "{:?}", threads());
            std::thread::sleep(Duration::from_millis(10));
            let thread = threads().into_iter().find(|it| it.name == "busy-thread");
            if let Some(thread) = thread.filter(|it| it.cpu >= Duration::from_millis(100)) {
                break thread;
            }
        };
        let elapsed = started.elapsed();
        // The cycles that Windows counts are converted with a measured rate.
        assert!(thread.cpu <= elapsed + elapsed / 10, "{thread:?}");
        assert!(process_cpu() >= thread.cpu);
        assert!(memory().unwrap() > 1 << 20);
        assert!(peak_memory().unwrap() >= memory().unwrap() / 2);
        drop(stop);
        busy.join().unwrap();
    }
}
