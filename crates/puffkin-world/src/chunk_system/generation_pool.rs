use std::{num::NonZero, sync::LazyLock, thread};

/// Every thread keeps a few MiB of scratch memory.
const MAX_THREADS: usize = 16;

/// All dimensions share the threads, so that more worlds don't need more of them.
static GENERATION_POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
    let cpus = thread::available_parallelism().map_or(1, NonZero::get);
    rayon::ThreadPoolBuilder::new()
        .num_threads(thread_count(cpus, usable_cpus()))
        .thread_name(|i| format!("ChunkGen-{i}"))
        .start_handler(|_| yield_to_other_threads())
        .build()
        .expect("Failed to build Chunk Generation ThreadPool")
});

pub(super) fn generation_pool() -> &'static rayon::ThreadPool {
    &GENERATION_POOL
}

/// `cpus` is how many CPUs the server can keep busy, and `usable` on how many it can run.
fn thread_count(cpus: usize, usable: usize) -> usize {
    // The tick goes first on a busy CPU. But a server that used up its CPU quota stops with all
    // threads, so there the tick needs a core that generation leaves alone.
    let has_quota = cpus < usable;
    (cpus - usize::from(has_quota)).clamp(2, MAX_THREADS)
}

#[cfg(target_os = "linux")]
fn usable_cpus() -> usize {
    // SAFETY: a CPU set is an array of integers, so zeroes are a valid value.
    let mut cpus: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    // SAFETY: `cpus` is a valid place for a result of its size.
    let result = unsafe { libc::sched_getaffinity(0, size_of_val(&cpus), &raw mut cpus) };
    if result == 0 {
        // SAFETY: only reads the set.
        unsafe { libc::CPU_COUNT(&cpus) as usize }
    } else {
        0
    }
}

/// Other systems have no quota that `available_parallelism` knows of.
#[cfg(not(target_os = "linux"))]
const fn usable_cpus() -> usize {
    0
}

/// Lets the tick and the network go first on a busy CPU.
pub(crate) fn yield_to_other_threads() {
    #[cfg(target_os = "linux")]
    {
        const NICE: libc::c_int = 10;
        // SAFETY: has no preconditions. On Linux, 0 is the calling thread.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, NICE) };
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        // SAFETY: the handle always stands for the calling thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}

#[cfg(test)]
mod tests {
    use super::thread_count;

    #[test]
    fn a_cpu_quota_keeps_a_core_for_the_tick() {
        assert_eq!(thread_count(4, 4), 4);
        assert_eq!(thread_count(4, 32), 3);
        assert_eq!(thread_count(2, 32), 2);
        assert_eq!(thread_count(1, 1), 2);
        assert_eq!(thread_count(64, 64), 16);
    }
}
