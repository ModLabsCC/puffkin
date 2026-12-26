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
    use std::time::Instant;

    /// A game tick is often shorter than the timer interval some system clocks advance by.
    #[cfg(any(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn a_short_burst_of_work_is_counted() {
        for _ in 0..5 {
            let before = process_cpu();
            let started = Instant::now();
            while started.elapsed() < Duration::from_millis(5) {
                std::hint::spin_loop();
            }
            let used = process_cpu().saturating_sub(before);
            assert!(used >= Duration::from_millis(2), "{used:?}");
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
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let busy = std::thread::Builder::new()
            .name("busy-thread".into())
            .spawn(move || {
                let started = Instant::now();
                while started.elapsed() < Duration::from_millis(300) {
                    std::hint::spin_loop();
                }
                let _ = stopped.recv();
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let threads = threads();
        let thread = threads
            .iter()
            .find(|thread| thread.name == "busy-thread")
            .unwrap();
        assert!(thread.cpu >= Duration::from_millis(100), "{thread:?}");
        assert!(thread.cpu <= Duration::from_millis(400), "{thread:?}");
        assert!(process_cpu() >= thread.cpu);
        assert!(memory().unwrap() > 1 << 20);
        assert!(peak_memory().unwrap() >= memory().unwrap() / 2);
        drop(stop);
        busy.join().unwrap();
    }
}
