//! An allocator wrapper that samples which code allocates memory.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use crate::os;
use crate::scope::Tag;

/// Bytes a thread allocates between two recorded stacks.
const SAMPLE_BYTES: u64 = 512 * 1024;
const MAX_FRAMES: usize = 64;
/// Samples the buffer holds. The capture thread empties it every few milliseconds.
const BUFFER: usize = 4096;

/// Forwards to the system allocator. Set it as the global allocator and call
/// [`mark_installed`] to make allocation captures available.
pub struct ProfilingAllocator;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static SAMPLES: Mutex<Vec<AllocSample>> = Mutex::new(Vec::new());

thread_local! {
    static SINCE_SAMPLE: Cell<u64> = const { Cell::new(0) };
    static RECORDING: Cell<bool> = const { Cell::new(false) };
}

/// The stack that crossed the sampling threshold and the bytes it stands for.
#[derive(Clone, Copy)]
pub struct AllocSample {
    pub thread: u64,
    pub tag: Tag,
    pub bytes: u64,
    frames: [u64; MAX_FRAMES],
    len: usize,
}

impl AllocSample {
    pub(crate) fn frames(&self) -> &[u64] {
        &self.frames[..self.len]
    }
}

/// Tells the profiler that [`ProfilingAllocator`] is the global allocator.
pub fn mark_installed() {
    INSTALLED.store(true, Relaxed);
}

#[must_use]
pub fn is_installed() -> bool {
    INSTALLED.load(Relaxed)
}

pub(crate) fn start() {
    let mut samples = SAMPLES.lock().unwrap_or_else(PoisonError::into_inner);
    samples.clear();
    samples.reserve_exact(BUFFER);
    drop(samples);
    DROPPED.store(0, Relaxed);
    ENABLED.store(true, Relaxed);
}

/// Stops recording and returns the number of samples that did not fit in the buffer.
pub(crate) fn stop() -> u64 {
    ENABLED.store(false, Relaxed);
    DROPPED.load(Relaxed)
}

/// Leaves the calling thread's allocations out. The capture thread needs this, both to keep
/// itself out of the report and because it may allocate while it holds the sample buffer.
pub(crate) fn ignore_current_thread() {
    RECORDING.set(true);
}

/// Runs `action` without recording what the calling thread allocates in it.
pub(crate) fn without_recording<T>(action: impl FnOnce() -> T) -> T {
    let previous = RECORDING.replace(true);
    let result = action();
    RECORDING.set(previous);
    result
}

/// Moves the recorded samples to the end of `into`.
pub(crate) fn drain(into: &mut Vec<AllocSample>) {
    let mut samples = SAMPLES.lock().unwrap_or_else(PoisonError::into_inner);
    // Copying keeps the buffer's memory in place, so recording never allocates.
    into.extend_from_slice(&samples);
    samples.clear();
}

#[inline]
fn count(size: usize) {
    if ENABLED.load(Relaxed) {
        count_enabled(size as u64);
    }
}

#[cold]
fn count_enabled(size: u64) {
    let bytes = SINCE_SAMPLE.get() + size;
    if bytes < SAMPLE_BYTES || RECORDING.get() {
        SINCE_SAMPLE.set(bytes);
        return;
    }
    SINCE_SAMPLE.set(0);
    // Reading the thread's tag for the first time allocates.
    RECORDING.set(true);
    let mut sample = AllocSample {
        thread: os::current_thread(),
        tag: Tag::current(),
        bytes,
        frames: [0; MAX_FRAMES],
        len: 0,
    };
    backtrace::trace(|frame| {
        // Return addresses. One byte less is inside the call.
        sample.frames[sample.len] = (frame.ip().addr() as u64).saturating_sub(1);
        sample.len += 1;
        sample.len < MAX_FRAMES
    });
    let mut samples = SAMPLES.lock().unwrap_or_else(PoisonError::into_inner);
    if samples.len() < samples.capacity() {
        samples.push(sample);
    } else {
        DROPPED.fetch_add(1, Relaxed);
    }
    drop(samples);
    RECORDING.set(false);
}

// SAFETY: Every call goes to `System` unchanged, and `count` does not touch the memory.
unsafe impl GlobalAlloc for ProfilingAllocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: The caller upholds the contract.
        unsafe { System.alloc(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: The caller upholds the contract.
        unsafe { System.dealloc(pointer, layout) }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: The caller upholds the contract.
        unsafe { System.alloc_zeroed(layout) }
    }

    #[inline]
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size.saturating_sub(layout.size()));
        // SAFETY: The caller upholds the contract.
        unsafe { System.realloc(pointer, layout, new_size) }
    }
}
