//! Catches the signals of a crash and reads the stack of the thread that got one.

use std::cell::UnsafeCell;
use std::ffi::{c_int, c_void};
use std::io::{self, Read};
use std::os::fd::IntoRawFd;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

use framehop::{CacheNative, UnwinderNative};

use super::platform::{REGISTERS, copy_readable, modules, read_registers, unwind_registers};
use super::{Section, call_address};
use crate::crash::Crash;
use crate::os;
use crate::symbols::Symbols;

const SIGNALS: [c_int; 5] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGILL,
    libc::SIGFPE,
    libc::SIGABRT,
];
/// How long a crashed thread waits for its report, which can need a lock that the thread holds.
const TIMEOUT: Duration = Duration::from_secs(8);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// A thread that overflows its stack accesses memory at most this far from its stack pointer.
const STACK_REACH: u64 = 64 * 1024;
/// More than fit on a stack, in case the unwinder goes in circles.
const MAX_CALLS: usize = 1 << 20;
/// How many calls to name at each end of the stack. A recursion fills everything in between.
const NAMED_CALLS: usize = 50;

const RUNNING: u8 = 0;
const CRASHED: u8 = 1;
const REPORTED: u8 = 2;

/// The first crash. Its thread writes the other fields before it wakes the reporter.
struct FirstCrash {
    state: AtomicU8,
    signal: AtomicI32,
    address: AtomicU64,
    thread: AtomicU64,
    registers: UnsafeCell<[u64; REGISTERS]>,
}

// SAFETY: Only the thread that sets `state` to `CRASHED` writes `registers`, and the reporter
// reads them after that thread has woken it.
unsafe impl Sync for FirstCrash {}

static CRASH: FirstCrash = FirstCrash {
    state: AtomicU8::new(RUNNING),
    signal: AtomicI32::new(0),
    address: AtomicU64::new(0),
    thread: AtomicU64::new(0),
    registers: UnsafeCell::new([0; REGISTERS]),
};
/// The end of a pipe that wakes the reporter.
static WAKER: AtomicI32 = AtomicI32::new(-1);
static PREVIOUS: OnceLock<[libc::sigaction; SIGNALS.len()]> = OnceLock::new();

pub fn watch(report: fn(&Crash)) -> io::Result<()> {
    let (mut pipe, waker) = io::pipe()?;
    WAKER.store(waker.into_raw_fd(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("Crash-Reporter".into())
        .spawn(move || {
            if pipe.read_exact(&mut [0]).is_ok() {
                report(&read_crash());
                CRASH.state.store(REPORTED, Ordering::Release);
            }
        })?;

    let mut previous = [DEFAULT_ACTION; SIGNALS.len()];
    for (signal, previous) in SIGNALS.iter().zip(&mut previous) {
        // SAFETY: Reads the current action into a valid place.
        if unsafe { libc::sigaction(*signal, null_mut(), previous) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    PREVIOUS.get_or_init(|| previous);
    for signal in SIGNALS {
        let mut action = DEFAULT_ACTION;
        action.sa_sigaction = handle_signal as *const () as usize;
        // An overflowed stack has no room for a handler.
        action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        // SAFETY: The action is valid, and its handler is async-signal-safe.
        if unsafe { libc::sigaction(signal, &raw const action, null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The default action with an empty mask.
// SAFETY: Zeroes are a valid `sigaction`.
static DEFAULT_ACTION: libc::sigaction = unsafe { std::mem::zeroed() };

/// Wakes the reporter and waits for it. Only uses atomics and system calls, which are safe in a
/// signal handler.
extern "C" fn handle_signal(signal: c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
    // SAFETY: The kernel passes valid pointers.
    let (sent, address) = unsafe { ((*info).si_code <= 0, (*info).si_addr()) };
    if CRASH
        .state
        .compare_exchange(RUNNING, CRASHED, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        CRASH.signal.store(signal, Ordering::Relaxed);
        CRASH.address.store(address as u64, Ordering::Relaxed);
        CRASH.thread.store(os::current_thread(), Ordering::Relaxed);
        // SAFETY: The kernel passes a valid context, and the reporter does not read the registers
        // before the write below has woken it.
        unsafe {
            *CRASH.registers.get() = read_registers(&*context.cast::<libc::ucontext_t>());
            libc::write(WAKER.load(Ordering::Relaxed), [0u8].as_ptr().cast(), 1);
        }
    }
    let interval = libc::timespec {
        tv_sec: 0,
        tv_nsec: POLL_INTERVAL.as_nanos() as _,
    };
    for _ in 0..TIMEOUT.as_millis() / POLL_INTERVAL.as_millis() {
        if CRASH.state.load(Ordering::Acquire) == REPORTED {
            break;
        }
        // SAFETY: The time is valid.
        unsafe { libc::nanosleep(&raw const interval, null_mut()) };
    }

    // The failed instruction runs again after this, now without this handler.
    let previous = SIGNALS.iter().position(|it| *it == signal);
    let previous = previous.and_then(|index| Some(&PREVIOUS.get()?[index]));
    // SAFETY: The action was valid before. A signal that a program sent does not come again by
    // itself, and a raised one is held back until this handler returns.
    unsafe {
        libc::sigaction(signal, previous.unwrap_or(&DEFAULT_ACTION), null_mut());
        if sent {
            libc::raise(signal);
        }
    }
}

/// Reads the stack of the crashed thread, which waits in its signal handler.
fn read_crash() -> Crash {
    // SAFETY: The crashed thread has written the registers before it woke this one.
    let registers = unsafe { *CRASH.registers.get() };
    let (ip, sp, registers) = unwind_registers(&registers);

    let mut unwinder = UnwinderNative::<Section>::new();
    for module in modules() {
        unwinder.add_module(module);
    }
    let mut cache = CacheNative::new();
    let mut read = |address| {
        let mut value = [0; size_of::<u64>()];
        // SAFETY: The array has as many bytes as its length says.
        let copied = unsafe { copy_readable(address, value.as_mut_ptr(), value.len()) };
        (copied == value.len())
            .then(|| u64::from_ne_bytes(value))
            .ok_or(())
    };
    let mut frames = unwinder.iter_frames(ip, registers, &mut cache, &mut read);
    let mut calls = Vec::new();
    while calls.len() < MAX_CALLS
        && let Ok(Some(frame)) = frames.next()
    {
        calls.push(call_address(frame));
    }
    if calls.len() > 2 * NAMED_CALLS {
        calls.drain(NAMED_CALLS..calls.len() - NAMED_CALLS);
    }

    let mut symbols = Symbols::default();
    let mut functions = Vec::new();
    for call in calls {
        let names = symbols.resolve(call).iter();
        functions.extend(names.map(|function| function.name.clone()));
    }
    let thread = CRASH.thread.load(Ordering::Relaxed);
    Crash {
        cause: cause(
            CRASH.signal.load(Ordering::Relaxed),
            CRASH.address.load(Ordering::Relaxed).abs_diff(sp) <= STACK_REACH,
        ),
        thread: std::fs::read_to_string(format!("/proc/self/task/{thread}/comm"))
            .map_or_else(|_| thread.to_string(), |name| name.trim_end().to_owned()),
        functions,
    }
}

const fn cause(signal: c_int, is_near_stack: bool) -> &'static str {
    match signal {
        libc::SIGSEGV | libc::SIGBUS if is_near_stack => "Stack overflow",
        libc::SIGSEGV | libc::SIGBUS => "Invalid memory access",
        libc::SIGILL => "Invalid instruction",
        libc::SIGFPE => "Arithmetic error",
        _ => "Abort",
    }
}
