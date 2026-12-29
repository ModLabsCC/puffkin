//! Samples every thread for a while.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use rustc_hash::FxHashMap;

use crate::alloc;
use crate::clock::now_ns;
use crate::cost::{self, CostTable};
use crate::os;
use crate::sampler::{self, Sampler};
use crate::scope::{PhaseTotals, Tag};
use crate::stats::{ProcessUsage, UsageMeter};

/// Time between two samples of a thread.
pub const DEFAULT_INTERVAL: Duration = Duration::from_millis(4);
/// The longest capture, which bounds its memory use.
pub const MAX_DURATION: Duration = Duration::from_mins(10);

/// How often a capture without samples checks whether it should stop.
const UNSAMPLED_INTERVAL: Duration = Duration::from_millis(50);
const THREAD_REFRESH_NS: u64 = 250_000_000;
/// About 48 MiB of samples.
const MAX_SAMPLES: usize = 2_000_000;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Time between two samples of a thread. `None` only measures ticks, phases and threads,
    /// which costs almost nothing and works on every platform.
    pub interval: Option<Duration>,
    pub duration: Duration,
    /// Also record which code allocates memory.
    pub allocations: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    AlreadyRunning,
    UnsupportedPlatform,
    NoAllocator,
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::AlreadyRunning => "a capture is already running or still being saved",
            Self::UnsupportedPlatform => "thread sampling is not supported on this platform",
            Self::NoAllocator => "this build cannot record allocations",
        })
    }
}

impl std::error::Error for StartError {}

pub(crate) struct Sample {
    pub at_ns: u64,
    pub stack: u32,
    pub thread: u32,
    pub tag: Tag,
    pub micros: u32,
    pub waiting: bool,
}

pub(crate) struct ThreadRecord {
    pub id: u64,
    pub name: String,
    /// CPU time during the capture, from the operating system.
    pub cpu: Duration,
}

/// Everything a capture recorded, with addresses instead of names.
pub struct Recording {
    pub(crate) started_ns: u64,
    pub(crate) ended_ns: u64,
    pub(crate) interval: Option<Duration>,
    pub(crate) stacks: Vec<Box<[u64]>>,
    pub(crate) samples: Vec<Sample>,
    pub(crate) threads: Vec<ThreadRecord>,
    pub(crate) allocations: Option<FxHashMap<(Tag, u32), u64>>,
    pub(crate) dropped_allocations: u64,
    pub(crate) costs: CostTable,
    pub(crate) phases: PhaseTotals,
    pub(crate) phases_before: PhaseTotals,
    pub(crate) usage: ProcessUsage,
    pub(crate) sampler_cpu: Duration,
}

impl Recording {
    /// The capture's start and end on the [`now_ns`] clock.
    #[must_use]
    pub const fn span(&self) -> (u64, u64) {
        (self.started_ns, self.ended_ns)
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// The right to run the process's one capture. Keep it until the report is built, because
/// naming functions blocks recorded allocations of a next capture.
pub struct Permit(());

impl Permit {
    /// Reserves the capture, so a second one is refused before its thread starts.
    pub fn acquire(options: &Options) -> Result<Self, StartError> {
        if options.interval.is_some() && !sampler::IS_SUPPORTED {
            return Err(StartError::UnsupportedPlatform);
        }
        if options.allocations && !alloc::is_installed() {
            return Err(StartError::NoAllocator);
        }
        if RUNNING.swap(true, Relaxed) {
            return Err(StartError::AlreadyRunning);
        }
        Ok(Self(()))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        RUNNING.store(false, Relaxed);
    }
}

#[derive(Default)]
struct Stacks {
    ids: FxHashMap<Box<[u64]>, u32>,
}

impl Stacks {
    fn intern(&mut self, frames: &[u64]) -> u32 {
        if let Some(id) = self.ids.get(frames) {
            return *id;
        }
        let id = self.ids.len() as u32;
        self.ids.insert(frames.into(), id);
        id
    }

    fn into_list(self) -> Vec<Box<[u64]>> {
        let mut list = vec![Box::default(); self.ids.len()];
        for (stack, id) in self.ids {
            list[id as usize] = stack;
        }
        list
    }
}

/// Samples on the calling thread until the duration is over or `stop` is set.
pub fn run(_: &Permit, options: &Options, stop: &AtomicBool) -> Result<Recording, StartError> {
    let mut sampler = match options.interval {
        Some(_) => Some(Sampler::new().ok_or(StartError::UnsupportedPlatform)?),
        None => None,
    };
    let duration_ns = options.duration.min(MAX_DURATION).as_nanos() as u64;
    let interval_ns = options.interval.unwrap_or(UNSAMPLED_INTERVAL).as_nanos() as u64;

    let mut stacks = Stacks::default();
    let mut samples = Vec::new();
    let mut thread_ids: FxHashMap<u64, u32> = FxHashMap::default();
    let mut thread_names: Vec<(u64, String)> = Vec::new();
    let mut allocations = options.allocations.then(FxHashMap::default);
    let mut drained = Vec::new();

    alloc::ignore_current_thread();
    let threads_before = os::threads();
    let mut usage = UsageMeter::default();
    let phases_before = PhaseTotals::now();
    if sampler.is_some() {
        cost::start();
    }
    if options.allocations {
        alloc::start();
    }

    let started_ns = now_ns();
    let mut previous_ns = started_ns;
    let mut refreshed_ns = started_ns;
    while !stop.load(Relaxed) && samples.len() < MAX_SAMPLES {
        std::thread::sleep(Duration::from_nanos(
            (previous_ns + interval_ns).saturating_sub(now_ns()),
        ));
        let at_ns = now_ns();
        // Late rounds stand for all the time that passed since the last one.
        let micros = ((at_ns - previous_ns) / 1_000) as u32;
        previous_ns = at_ns;
        if at_ns - started_ns >= duration_ns {
            break;
        }
        if let Some(sampler) = &mut sampler {
            if at_ns - refreshed_ns >= THREAD_REFRESH_NS {
                sampler.refresh_threads();
                refreshed_ns = at_ns;
            }
            sampler.sample(|thread, stack| {
                let index = *thread_ids.entry(thread.id).or_insert_with(|| {
                    thread_names.push((thread.id, thread.name.to_owned()));
                    thread_names.len() as u32 - 1
                });
                samples.push(Sample {
                    at_ns,
                    stack: stacks.intern(stack.frames),
                    thread: index,
                    tag: thread.tag,
                    micros,
                    waiting: stack.waiting,
                });
            });
        }
        if let Some(allocations) = &mut allocations {
            alloc::drain(&mut drained);
            for sample in &drained {
                let stack = stacks.intern(sample.frames());
                *allocations.entry((sample.tag, stack)).or_default() += sample.bytes;
            }
            drained.clear();
        }
    }
    let ended_ns = now_ns();

    let dropped_allocations = if options.allocations {
        alloc::stop()
    } else {
        0
    };
    let costs = cost::stop();
    let phases = PhaseTotals::now();
    let usage = usage.process();
    let (mut threads, sampler_cpu) = threads_since(&threads_before);
    for (id, name) in thread_names {
        if !threads.iter().any(|thread| thread.id == id) {
            // It exited during the capture, so its final CPU time is unknown.
            threads.push(ThreadRecord {
                id,
                name,
                cpu: Duration::ZERO,
            });
        }
    }
    // `Sample::thread` is an index, so the sampled threads come first and in that order.
    threads.sort_by_key(|thread| thread_ids.get(&thread.id).copied().unwrap_or(u32::MAX));

    Ok(Recording {
        started_ns,
        ended_ns,
        interval: options.interval,
        stacks: stacks.into_list(),
        samples,
        threads,
        allocations,
        dropped_allocations,
        costs,
        phases,
        phases_before,
        usage,
        sampler_cpu,
    })
}

/// CPU time per thread since `before`, and that of the calling thread.
fn threads_since(before: &[os::ThreadTimes]) -> (Vec<ThreadRecord>, Duration) {
    let own_id = os::current_thread();
    let mut own_cpu = Duration::ZERO;
    let mut threads = Vec::new();
    for thread in os::threads() {
        let before = before
            .iter()
            .find(|before| before.id == thread.id)
            .map_or(Duration::ZERO, |before| before.cpu);
        let cpu = thread.cpu.saturating_sub(before);
        if thread.id == own_id {
            own_cpu = cpu;
        } else {
            threads.push(ThreadRecord {
                id: thread.id,
                name: thread.name,
                cpu,
            });
        }
    }
    (threads, own_cpu)
}

#[cfg(all(test, any(target_os = "linux", all(windows, target_arch = "x86_64"))))]
pub(crate) mod tests {
    use super::*;
    use crate::report::{Context, FunctionReport, PhaseReport, Report};
    use crate::scope::{Phase, WorldId};
    use crate::stats::TickHistory;
    use std::sync::{Arc, Barrier, Mutex, PoisonError};
    use std::time::Instant;

    /// The process has one capture slot, and tests run in parallel. A test that looks at all
    /// threads holds this as well.
    pub static CAPTURES: Mutex<()> = Mutex::new(());

    #[inline(never)]
    fn spin_in_a_known_function(until: Instant) -> u64 {
        let mut value = 1u64;
        while Instant::now() < until {
            for _ in 0..1_000 {
                value = std::hint::black_box(value.wrapping_mul(31).wrapping_add(7));
            }
        }
        value
    }

    /// Repeats `work` on threads called `name` until `test` returns or panics.
    fn while_busy<T>(
        name: &str,
        threads: usize,
        work: impl Fn() + Sync,
        test: impl FnOnce() -> T,
    ) -> T {
        struct StopOnDrop<'a>(&'a AtomicBool);
        impl Drop for StopOnDrop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Relaxed);
            }
        }

        let stop = AtomicBool::new(false);
        let started = Barrier::new(threads + 1);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                std::thread::Builder::new()
                    .name(name.into())
                    .spawn_scoped(scope, || {
                        // A capture only sees the tag of a thread that had one when it started.
                        work();
                        started.wait();
                        while !stop.load(Relaxed) {
                            work();
                        }
                    })
                    .unwrap();
            }
            let _stop = StopOnDrop(&stop);
            started.wait();
            test()
        })
    }

    fn capture_with(options: &Options) -> Report {
        let permit = Permit::acquire(options).unwrap();
        assert_eq!(
            Permit::acquire(options).err(),
            Some(StartError::AlreadyRunning)
        );
        let recording = run(&permit, options, &AtomicBool::new(false)).unwrap();
        Report::build(&recording, &TickHistory::default(), &Context::default())
    }

    /// Captures until what `measure` finds adds up to `enough`. A busy computer gives the
    /// threads of a test only a small part of the time.
    fn capture_until(
        enough: f64,
        options: &Options,
        measure: impl Fn(&Report) -> f64,
    ) -> Vec<Report> {
        const MAX_CAPTURES: usize = 40;
        let mut reports = Vec::new();
        let mut found = 0.0;
        while found < enough {
            assert!(reports.len() < MAX_CAPTURES, "only {found} of {enough}");
            let report = capture_with(options);
            found += measure(&report);
            reports.push(report);
        }
        reports
    }

    const fn sampling(duration: Duration) -> Options {
        Options {
            interval: Some(Duration::from_millis(2)),
            duration,
            allocations: false,
        }
    }

    fn sum(reports: &[Report], measure: impl Fn(&Report) -> f64) -> f64 {
        reports.iter().map(measure).sum()
    }

    fn phase<'a>(report: &'a Report, world: &str) -> Option<&'a PhaseReport> {
        report.phases.iter().find(|phase| phase.world == world)
    }

    #[test]
    fn a_busy_function_is_charged_to_its_thread_and_phase() {
        fn function(report: &Report) -> Option<&FunctionReport> {
            let mut functions = report.functions.iter();
            functions.find(|function| function.name.contains("spin_in_a_known_function"))
        }

        let _guard = CAPTURES.lock().unwrap_or_else(PoisonError::into_inner);
        let tag = Tag::new(WorldId::register("busy"), Phase::Entities);
        let spin = || {
            let _scope = tag.enter();
            spin_in_a_known_function(Instant::now() + Duration::from_millis(50));
        };
        let charged = |report: &Report| function(report).map_or(0.0, |it| it.total_cpu_ms);
        let options = sampling(Duration::from_millis(600));
        let reports = while_busy("Busy-7", 1, spin, || {
            capture_until(300.0, &options, charged)
        });

        for function in reports.iter().filter_map(function) {
            assert_eq!(function.hottest_in, "Busy / busy / entities");
        }
        let in_phase = sum(&reports, |it| phase(it, "busy").map_or(0.0, |it| it.cpu_ms));
        assert!(in_phase > 200.0, "{in_phase}");
    }

    #[test]
    fn a_blocked_marked_thread_counts_as_waiting() {
        let _guard = CAPTURES.lock().unwrap_or_else(PoisonError::into_inner);
        let lock = Arc::new(Mutex::new(()));
        let held = lock.lock().unwrap();
        let blocked = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                let _scope = Tag::new(WorldId::register("blocked"), Phase::Players).enter();
                drop(lock.lock().unwrap());
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        let waited = |report: &Report| phase(report, "blocked").map_or(0.0, |it| it.wait_ms);
        let reports = capture_until(200.0, &sampling(Duration::from_millis(400)), waited);
        drop(held);
        blocked.join().unwrap();

        let cpu_ms = sum(&reports, |it| {
            phase(it, "blocked").map_or(0.0, |it| it.cpu_ms)
        });
        assert!(cpu_ms < sum(&reports, waited) / 10.0, "{cpu_ms}");
    }

    #[inline(never)]
    fn allocate_in_a_known_function() {
        let numbers: Vec<u64> = (0..1u64 << 14).filter(|number| number % 3 != 7).collect();
        std::hint::black_box(&numbers);
    }

    #[test]
    fn allocations_are_charged_to_the_code_that_asked_for_them() {
        #[global_allocator]
        static ALLOCATOR: alloc::ProfilingAllocator = alloc::ProfilingAllocator;
        const ENOUGH_BYTES: f64 = 64.0 * 1024.0 * 1024.0;

        let _guard = CAPTURES.lock().unwrap_or_else(PoisonError::into_inner);
        alloc::mark_installed();
        let options = Options {
            interval: None,
            duration: Duration::from_millis(300),
            allocations: true,
        };
        let own_bytes = |report: &Report| {
            let functions = &report.allocations.as_ref().unwrap().functions;
            functions
                .iter()
                .find(|function| function.name.contains("allocate_in_a_known_function"))
                .map_or(0.0, |function| function.own_bytes as f64)
        };
        let reports = while_busy("Allocating", 1, allocate_in_a_known_function, || {
            capture_until(ENOUGH_BYTES, &options, own_bytes)
        });

        // Other tests allocate as well.
        let total = sum(&reports, |it| {
            it.allocations.as_ref().unwrap().total_bytes as f64
        });
        let own = sum(&reports, own_bytes);
        assert!(own > total / 2.0, "{own} of {total}");
    }

    /// A sampler that locks or allocates while a thread is stopped hangs here.
    #[test]
    fn sampling_threads_that_fight_over_the_heap_does_not_hang() {
        let _guard = CAPTURES.lock().unwrap_or_else(PoisonError::into_inner);
        let allocate = || {
            let blocks: Vec<_> = (1..64usize).map(|size| vec![0u8; size * 97]).collect();
            std::hint::black_box(&blocks);
        };
        let options = sampling(Duration::from_millis(500));
        while_busy("Allocating", 8, allocate, || {
            capture_until(300.0, &options, |report| report.capture.samples as f64)
        });
    }
}
