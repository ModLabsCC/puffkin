use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framehop::{CacheNative, FrameAddress, Module, UnwinderNative};
use rustc_hash::FxHashMap;

use super::{Stack, ThreadRef};
use crate::os::{self, Thread};
use crate::scope::{self, Tag, ThreadSlot};

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

#[cfg(target_os = "linux")]
#[path = "crash.rs"]
mod crash;

#[cfg(target_os = "linux")]
pub use crash::watch as watch_crashes;
use platform::StackCopier;

pub const IS_SUPPORTED: bool = true;

/// Deeper stacks lose their outermost frames.
const MAX_STACK_BYTES: usize = 256 * 1024;
const MAX_FRAMES: usize = 256;

/// An idle thread that used less than this share of an interval is still idle. Being sampled
/// costs the thread itself some time, which would otherwise get it sampled again and again.
const IDLE_SHARE: u64 = 64;

/// How long a thread can take to show its stack. It has to run for that, but not in an
/// uninterruptible kernel call.
const SAMPLE_TIMEOUT: Duration = Duration::from_millis(5);
/// A dump also needs the threads that wait for a processor on a busy computer.
const DUMP_TIMEOUT: Duration = Duration::from_millis(100);

/// How long a dump watches which threads run.
const DUMP_INTERVAL: Duration = Duration::from_millis(100);

/// Only one stack can be copied at a time, and a dump does not wait for a capture to end.
static COPYING: Mutex<()> = Mutex::new(());

/// Unwind information, borrowed from the executable or copied from a library that could unload.
type Section = Cow<'static, [u8]>;

/// A stopped thread's registers and stack memory.
struct StackCopy {
    ip: u64,
    sp: u64,
    registers: framehop::UnwindRegsNative,
    in_syscall: bool,
    /// Zero when the thread runs on a stack whose bounds are unknown.
    len: usize,
    bytes: Box<[u8]>,
}

impl StackCopy {
    fn read(&self, address: u64) -> Result<u64, ()> {
        let offset = usize::try_from(address.checked_sub(self.sp).ok_or(())?).map_err(|_| ())?;
        let bytes = self.bytes[..self.len]
            .get(offset..offset.checked_add(8).ok_or(())?)
            .ok_or(())?;
        bytes.try_into().map(u64::from_ne_bytes).map_err(|_| ())
    }
}

struct Target {
    thread: Thread,
    /// CPU time used and the time it was read, both in [`os::cpu_clock_now`] units.
    clock: u64,
    read_at: u64,
    slot: Option<Arc<ThreadSlot>>,
    /// Whether the last sample found the thread blocked.
    idle: bool,
}

pub struct Sampler {
    unwinder: UnwinderNative<Section>,
    cache: CacheNative,
    copier: StackCopier,
    copy: StackCopy,
    frames: Vec<u64>,
    targets: Vec<Target>,
}

impl Sampler {
    pub fn new() -> Option<Self> {
        let mut unwinder = UnwinderNative::new();
        for module in platform::modules() {
            unwinder.add_module(module);
        }
        let mut sampler = Self {
            unwinder,
            cache: CacheNative::new(),
            copier: StackCopier::new()?,
            copy: StackCopy {
                ip: 0,
                sp: 0,
                registers: platform::empty_registers(),
                in_syscall: false,
                len: 0,
                bytes: vec![0; MAX_STACK_BYTES].into_boxed_slice(),
            },
            frames: Vec::with_capacity(MAX_FRAMES),
            targets: Vec::new(),
        };
        sampler.refresh_threads();
        Some(sampler)
    }

    /// Picks up threads that started or exited.
    pub fn refresh_threads(&mut self) {
        let own_id = os::current_thread();
        let mut slots: FxHashMap<u64, Arc<ThreadSlot>> = scope::slots()
            .into_iter()
            .map(|slot| (slot.thread, slot))
            .collect();
        let mut known: FxHashMap<u64, (u64, u64, bool)> = self
            .targets
            .iter()
            .map(|target| {
                let state = (target.clock, target.read_at, target.idle);
                (target.thread.id, state)
            })
            .collect();
        self.targets = os::open_threads()
            .into_iter()
            .filter(|thread| thread.id != own_id)
            .filter_map(|thread| {
                let (clock, read_at, idle) = if let Some(state) = known.remove(&thread.id) {
                    state
                } else {
                    self.copier.forget(thread.id);
                    (thread.cpu_clock()?, os::cpu_clock_now(), false)
                };
                Some(Target {
                    clock,
                    read_at,
                    idle,
                    slot: slots.remove(&thread.id),
                    thread,
                })
            })
            .collect();
    }

    /// Reports the stack of every thread that is running or that is marked with a tag.
    pub fn sample(&mut self, report: impl FnMut(ThreadRef<'_>, Stack<'_>)) {
        self.visit(false, report);
    }

    /// Reports the stack of every thread.
    pub fn dump(&mut self, report: impl FnMut(ThreadRef<'_>, Stack<'_>)) {
        // The first copy of a stack only finds out where it is.
        self.visit(true, |_, _| {});
        std::thread::sleep(DUMP_INTERVAL);
        self.visit(true, report);
    }

    fn visit(&mut self, with_idle: bool, mut report: impl FnMut(ThreadRef<'_>, Stack<'_>)) {
        let timeout = if with_idle {
            DUMP_TIMEOUT
        } else {
            SAMPLE_TIMEOUT
        };
        let mut targets = std::mem::take(&mut self.targets);
        for target in &mut targets {
            let tag = || {
                target
                    .slot
                    .as_ref()
                    .map_or_else(Tag::default, |slot| slot.tag())
            };
            let Some(clock) = target.thread.cpu_clock() else {
                continue;
            };
            let now = os::cpu_clock_now();
            let used = clock.saturating_sub(target.clock);
            let elapsed = now.saturating_sub(target.read_at);
            target.read_at = now;
            let still_idle = used == 0 || target.idle && used < elapsed / IDLE_SHARE;
            if still_idle && tag().is_none() && !with_idle {
                target.clock = clock;
                continue;
            }
            // The tag read while the thread is stopped belongs to the copied stack.
            let mut stopped_tag = Tag::default();
            let copying = COPYING.lock().unwrap_or_else(PoisonError::into_inner);
            let copied = self
                .copier
                .copy(&target.thread, &mut self.copy, timeout, || {
                    stopped_tag = tag();
                });
            drop(copying);
            // The copy itself can cost the thread time, which must not count as progress.
            target.clock = target.thread.cpu_clock().unwrap_or(clock);
            if !copied {
                continue;
            }
            // Inside a system call the thread is either blocked or keeping the kernel busy.
            let waiting = used == 0 || self.copy.in_syscall && used < elapsed / 2;
            target.idle = waiting;
            if waiting && stopped_tag.is_none() && !with_idle {
                continue;
            }
            self.unwind();
            report(
                ThreadRef {
                    id: target.thread.id,
                    name: &target.thread.name,
                    tag: stopped_tag,
                },
                Stack {
                    frames: &self.frames,
                    waiting,
                },
            );
        }
        self.targets = targets;
    }

    fn unwind(&mut self) {
        self.frames.clear();
        let copy = &self.copy;
        let mut read = |address| copy.read(address);
        let mut frames =
            self.unwinder
                .iter_frames(copy.ip, copy.registers, &mut self.cache, &mut read);
        while self.frames.len() < MAX_FRAMES
            && let Ok(Some(frame)) = frames.next()
        {
            self.frames.push(call_address(frame));
        }
    }
}

/// An address inside of the frame's call instruction.
const fn call_address(frame: FrameAddress) -> u64 {
    match frame {
        FrameAddress::InstructionPointer(address) => address,
        FrameAddress::ReturnAddress(address) => address.get() - 1,
    }
}

/// Whether the thread is in a system call. The instruction pointer is behind the instruction
/// that entered the kernel, or on it if a signal interrupted a call that starts over.
///
/// # Safety
/// `ip` must be the instruction pointer of a stopped thread.
unsafe fn is_in_syscall(ip: u64) -> bool {
    const PAGE_SIZE: u64 = 4096;
    #[cfg(target_arch = "x86_64")]
    const SYSCALL: [u8; 2] = [0x0F, 0x05];
    #[cfg(target_arch = "aarch64")]
    const SYSCALL: [u8; 4] = 0xD400_0001_u32.to_le_bytes();

    let length = SYSCALL.len() as u64;
    let is_syscall = |address: u64| {
        // The neighbours of the current page may not be mapped.
        address / PAGE_SIZE == ip / PAGE_SIZE
            && (address + length - 1) / PAGE_SIZE == ip / PAGE_SIZE
            // SAFETY: The bytes are on the mapped page the thread is executing.
            && unsafe {
                std::ptr::read_unaligned(std::ptr::with_exposed_provenance::<
                    [u8; SYSCALL.len()],
                >(address as usize))
            } == SYSCALL
    };
    is_syscall(ip.wrapping_sub(length)) || cfg!(target_os = "linux") && is_syscall(ip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::Duration;

    #[test]
    fn a_refresh_does_not_turn_a_sleeping_thread_into_a_busy_one() {
        const ROUNDS: usize = 50;
        let stop = Arc::new(AtomicBool::new(false));
        let sleeper = {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("Sleeper".into())
                .spawn(move || {
                    while !stop.load(Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                })
                .unwrap()
        };
        let mut sampler = Sampler::new().unwrap();
        let mut running = 0;
        for _ in 0..ROUNDS {
            std::thread::sleep(Duration::from_millis(4));
            sampler.refresh_threads();
            sampler.sample(|thread, stack| {
                running += usize::from(thread.name == "Sleeper" && !stack.waiting);
            });
        }
        stop.store(true, Relaxed);
        sleeper.join().unwrap();
        assert!(running <= ROUNDS / 5, "running in {running} rounds");
    }

    /// On a busy computer it takes a while until a thread runs and can show its stack.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_dump_waits_for_a_thread_that_answers_late() {
        const DELAY: Duration = Duration::from_millis(20);
        let stop = Arc::new(AtomicBool::new(false));
        let late = {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("Late".into())
                .spawn(move || {
                    // SAFETY: Zeroes are a valid signal set, and the calls only change this thread.
                    unsafe {
                        let mut signal: libc::sigset_t = std::mem::zeroed();
                        libc::sigemptyset(&raw mut signal);
                        libc::sigaddset(&raw mut signal, libc::SIGPROF);
                        while !stop.load(Relaxed) {
                            libc::pthread_sigmask(
                                libc::SIG_BLOCK,
                                &raw const signal,
                                std::ptr::null_mut(),
                            );
                            let mut pending: libc::sigset_t = std::mem::zeroed();
                            libc::sigpending(&raw mut pending);
                            if libc::sigismember(&raw const pending, libc::SIGPROF) == 1 {
                                std::thread::sleep(DELAY);
                                libc::pthread_sigmask(
                                    libc::SIG_UNBLOCK,
                                    &raw const signal,
                                    std::ptr::null_mut(),
                                );
                            }
                        }
                    }
                })
                .unwrap()
        };
        std::thread::sleep(DELAY);
        let mut is_found = false;
        let mut sampler = Sampler::new().unwrap();
        sampler.dump(|thread, _| is_found |= thread.name == "Late");
        stop.store(true, Relaxed);
        late.join().unwrap();
        assert!(is_found);
    }

    /// Wasm plugins run on coroutine stacks.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn a_thread_that_switches_to_a_small_stack_can_be_sampled() {
        use std::ptr::null_mut;

        const STACK: usize = 64 * 1024;
        static STOP: AtomicBool = AtomicBool::new(false);
        extern "C" fn spin_on_the_small_stack() {
            let until = std::time::Instant::now() + Duration::from_millis(5);
            while std::time::Instant::now() < until {
                std::hint::spin_loop();
            }
        }

        let switcher = std::thread::spawn(|| {
            // SAFETY: The memory above the small stack stays inaccessible, both contexts
            // outlive their use, and the function returns to `main` through `uc_link`.
            unsafe {
                let memory = libc::mmap(
                    null_mut(),
                    STACK + 2 * MAX_STACK_BYTES,
                    libc::PROT_NONE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                );
                assert_ne!(memory, libc::MAP_FAILED);
                let access = libc::PROT_READ | libc::PROT_WRITE;
                assert_eq!(libc::mprotect(memory, STACK, access), 0);
                while !STOP.load(Relaxed) {
                    let mut main: libc::ucontext_t = std::mem::zeroed();
                    let mut small: libc::ucontext_t = std::mem::zeroed();
                    libc::getcontext(&raw mut small);
                    small.uc_stack.ss_sp = memory;
                    small.uc_stack.ss_size = STACK;
                    small.uc_link = &raw mut main;
                    libc::makecontext(&raw mut small, spin_on_the_small_stack, 0);
                    libc::swapcontext(&raw mut main, &raw const small);
                    spin_on_the_small_stack();
                }
            }
        });
        let mut sampler = Sampler::new().unwrap();
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(2));
            sampler.sample(|_, _| {});
        }
        STOP.store(true, Relaxed);
        switcher.join().unwrap();
    }
}
