use std::cell::UnsafeCell;
use std::ffi::{c_int, c_void};
use std::ptr::{null_mut, with_exposed_provenance};
use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use framehop::{ExplicitModuleSectionInfo, UnwindRegsNative};
use rustc_hash::FxHashMap;

use super::{Module, Section, StackCopy, Thread, is_in_syscall};
use crate::os;

const SIGNAL: c_int = libc::SIGPROF;
/// A thread in an uninterruptible kernel call does not run the handler until it returns.
const TIMEOUT: Duration = Duration::from_millis(5);

#[cfg(target_arch = "x86_64")]
pub const REGISTERS: usize = 17;
#[cfg(target_arch = "aarch64")]
pub const REGISTERS: usize = 33;

/// The one request that can be in flight.
///
/// `state` is [`IDLE`], the id of the thread that has to answer, [`COPYING`] or [`DONE`]. The
/// handler owns the other fields while the state is `COPYING`, the sampler at any other time.
struct Exchange {
    state: AtomicU64,
    buffer: AtomicPtr<u8>,
    capacity: AtomicUsize,
    /// The thread's stack as of its last sample. Outside it only the registers are copied.
    stack_start: AtomicU64,
    stack_end: AtomicU64,
    copied: AtomicUsize,
    in_syscall: AtomicUsize,
    registers: UnsafeCell<[u64; REGISTERS]>,
}

// SAFETY: `state` hands `registers` back and forth between the sampler and the handler.
unsafe impl Sync for Exchange {}

const IDLE: u64 = 0;
const COPYING: u64 = u64::MAX;
const DONE: u64 = u64::MAX - 1;

static EXCHANGE: Exchange = Exchange {
    state: AtomicU64::new(IDLE),
    buffer: AtomicPtr::new(null_mut()),
    capacity: AtomicUsize::new(0),
    stack_start: AtomicU64::new(0),
    stack_end: AtomicU64::new(0),
    copied: AtomicUsize::new(0),
    in_syscall: AtomicUsize::new(0),
    registers: UnsafeCell::new([0; REGISTERS]),
};

#[cfg(target_arch = "x86_64")]
pub fn read_registers(context: &libc::ucontext_t) -> [u64; REGISTERS] {
    let registers = &context.uc_mcontext.gregs;
    let read = |index: c_int| registers[index as usize] as u64;
    // In DWARF order, then the instruction pointer.
    [
        read(libc::REG_RAX),
        read(libc::REG_RDX),
        read(libc::REG_RCX),
        read(libc::REG_RBX),
        read(libc::REG_RSI),
        read(libc::REG_RDI),
        read(libc::REG_RBP),
        read(libc::REG_RSP),
        read(libc::REG_R8),
        read(libc::REG_R9),
        read(libc::REG_R10),
        read(libc::REG_R11),
        read(libc::REG_R12),
        read(libc::REG_R13),
        read(libc::REG_R14),
        read(libc::REG_R15),
        read(libc::REG_RIP),
    ]
}

#[cfg(target_arch = "x86_64")]
pub fn unwind_registers(values: &[u64; REGISTERS]) -> (u64, u64, UnwindRegsNative) {
    use framehop::x86_64::Reg;
    const ORDER: [Reg; 16] = [
        Reg::RAX,
        Reg::RDX,
        Reg::RCX,
        Reg::RBX,
        Reg::RSI,
        Reg::RDI,
        Reg::RBP,
        Reg::RSP,
        Reg::R8,
        Reg::R9,
        Reg::R10,
        Reg::R11,
        Reg::R12,
        Reg::R13,
        Reg::R14,
        Reg::R15,
    ];
    let [.., ip] = *values;
    let mut registers = UnwindRegsNative::new(ip, 0, 0);
    for (register, value) in ORDER.into_iter().zip(values) {
        registers.set(register, *value);
    }
    (ip, registers.sp(), registers)
}

#[cfg(target_arch = "aarch64")]
pub fn read_registers(context: &libc::ucontext_t) -> [u64; REGISTERS] {
    let mut values = [0; REGISTERS];
    values[..31].copy_from_slice(&context.uc_mcontext.regs);
    values[31] = context.uc_mcontext.sp;
    values[32] = context.uc_mcontext.pc;
    values
}

#[cfg(target_arch = "aarch64")]
pub fn unwind_registers(values: &[u64; REGISTERS]) -> (u64, u64, UnwindRegsNative) {
    let (sp, ip) = (values[31], values[32]);
    let mut registers = UnwindRegsNative::new(values[30], sp, values[29]);
    registers.set_callee_saved_from_sample(std::array::from_fn(|index| values[19 + index]));
    (ip, sp, registers)
}

pub fn empty_registers() -> UnwindRegsNative {
    unwind_registers(&[0; REGISTERS]).2
}

const fn stack_pointer(values: &[u64; REGISTERS]) -> u64 {
    values[if cfg!(target_arch = "x86_64") { 7 } else { 31 }]
}

/// Copies memory of this process up to the first byte that cannot be read, and returns how much.
///
/// `/proc/self/maps` does not show guard pages that the C library installs with `madvise`, as newer
/// versions of glibc do for every thread. Only the kernel can copy without running into one.
///
/// # Safety
/// `target` must be valid for writes of `length` bytes.
pub unsafe fn copy_readable(address: u64, target: *mut u8, length: usize) -> usize {
    let local = libc::iovec {
        iov_base: target.cast(),
        iov_len: length,
    };
    let remote = libc::iovec {
        iov_base: std::ptr::with_exposed_provenance_mut(address as usize),
        iov_len: length,
    };
    // SAFETY: The caller provides the target, and the kernel checks the other addresses.
    let copied = unsafe {
        libc::process_vm_readv(libc::getpid(), &raw const local, 1, &raw const remote, 1, 0)
    };
    usize::try_from(copied).unwrap_or(0)
}

/// Copies the interrupted thread's registers and stack. Only uses atomics and system calls, which
/// are safe in a signal handler.
extern "C" fn handle_signal(_: c_int, _: *mut libc::siginfo_t, context: *mut c_void) {
    // SAFETY: `errno` belongs to this thread. The interrupted code may be about to read it.
    let errno = unsafe { *libc::__errno_location() };
    // A handler that runs after its request timed out finds a different state and leaves.
    if EXCHANGE
        .state
        .compare_exchange(
            os::current_thread(),
            COPYING,
            Ordering::Acquire,
            Ordering::Relaxed,
        )
        .is_ok()
    {
        // SAFETY: The kernel passes a valid context, and the `COPYING` state gives this handler
        // the other fields.
        let in_syscall = unsafe {
            let registers = read_registers(&*context.cast::<libc::ucontext_t>());
            *EXCHANGE.registers.get() = registers;
            let sp = stack_pointer(&registers);
            // Coroutines switch stacks, and between two of them memory can be unmapped.
            let stack = EXCHANGE.stack_start.load(Ordering::Relaxed)
                ..EXCHANGE.stack_end.load(Ordering::Relaxed);
            // The range can include the stacks behind this one. The C library keeps its data about a
            // thread at the end of the thread's stack.
            let end = Some(libc::pthread_self() as u64)
                .filter(|end| (sp..stack.end).contains(end))
                .unwrap_or(stack.end);
            let length = if stack.contains(&sp) {
                (end - sp).min(EXCHANGE.capacity.load(Ordering::Relaxed) as u64) as usize
            } else {
                0
            };
            let copied = copy_readable(sp, EXCHANGE.buffer.load(Ordering::Relaxed), length);
            EXCHANGE.copied.store(copied, Ordering::Relaxed);
            is_in_syscall(registers[REGISTERS - 1])
        };
        EXCHANGE
            .in_syscall
            .store(usize::from(in_syscall), Ordering::Relaxed);
        EXCHANGE.state.store(DONE, Ordering::Release);
    }
    // SAFETY: As above.
    unsafe { *libc::__errno_location() = errno };
}

pub struct StackCopier {
    /// The memory range of each thread's stack.
    stacks: FxHashMap<u64, (u64, u64)>,
}

impl StackCopier {
    /// Installs the signal handler. It stays installed, because a late signal without a
    /// handler would end the process.
    pub fn new() -> Option<Self> {
        // SAFETY: Zeroes are a valid `sigaction`, and the handler is async-signal-safe.
        let result = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle_signal as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART | libc::SA_ONSTACK;
            libc::sigemptyset(&raw mut action.sa_mask);
            libc::sigaction(SIGNAL, &raw const action, null_mut())
        };
        (result == 0).then(|| Self {
            stacks: FxHashMap::default(),
        })
    }

    /// Forgets the stack of a thread whose id a new thread got.
    pub fn forget(&mut self, thread: u64) {
        self.stacks.remove(&thread);
    }

    /// Copies a thread's stack. Runs `after_copy` right after the thread answered.
    pub fn copy(
        &mut self,
        thread: &Thread,
        copy: &mut StackCopy,
        after_copy: impl FnOnce(),
    ) -> bool {
        let stack = self.stacks.get(&thread.id).copied();
        let Some(registers) = request(thread.id, stack.unwrap_or_default(), copy) else {
            return false;
        };
        after_copy();
        (copy.ip, copy.sp, copy.registers) = unwind_registers(&registers);
        if stack.is_none_or(|(start, end)| !(start..end).contains(&copy.sp)) {
            // A new thread, a grown main stack or a coroutine stack: the next copy knows it.
            match find_mapping(copy.sp) {
                Some(mapping) => self.stacks.insert(thread.id, mapping),
                None => self.stacks.remove(&thread.id),
            };
        }
        true
    }
}

fn request(
    thread: u64,
    (stack_start, stack_end): (u64, u64),
    copy: &mut StackCopy,
) -> Option<[u64; REGISTERS]> {
    EXCHANGE
        .buffer
        .store(copy.bytes.as_mut_ptr(), Ordering::Relaxed);
    EXCHANGE.capacity.store(copy.bytes.len(), Ordering::Relaxed);
    EXCHANGE.stack_start.store(stack_start, Ordering::Relaxed);
    EXCHANGE.stack_end.store(stack_end, Ordering::Relaxed);
    EXCHANGE.state.store(thread, Ordering::Release);
    // SAFETY: Signals a thread of this process. An exited thread only returns an error.
    let result =
        unsafe { libc::syscall(libc::SYS_tgkill, libc::getpid(), thread as c_int, SIGNAL) };
    if result != 0 {
        EXCHANGE.state.store(IDLE, Ordering::Relaxed);
        return None;
    }
    let started = Instant::now();
    while EXCHANGE.state.load(Ordering::Acquire) != DONE {
        if started.elapsed() > TIMEOUT
            && EXCHANGE
                .state
                .compare_exchange(thread, IDLE, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            return None;
        }
        if started.elapsed() > Duration::from_micros(20) {
            std::thread::yield_now();
        }
        std::hint::spin_loop();
    }
    copy.len = EXCHANGE.copied.load(Ordering::Relaxed);
    copy.in_syscall = EXCHANGE.in_syscall.load(Ordering::Relaxed) != 0;
    // SAFETY: The handler is finished with the registers in the `DONE` state.
    let registers = unsafe { *EXCHANGE.registers.get() };
    EXCHANGE.state.store(IDLE, Ordering::Relaxed);
    Some(registers)
}

fn find_mapping(address: u64) -> Option<(u64, u64)> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    maps.lines().find_map(|line| {
        let (start, end) = line.split_ascii_whitespace().next()?.split_once('-')?;
        let start = u64::from_str_radix(start, 16).ok()?;
        let end = u64::from_str_radix(end, 16).ok()?;
        (start..end).contains(&address).then_some((start, end))
    })
}

/// Unwind information of every loaded module.
pub fn modules() -> Vec<Module<Section>> {
    let mut modules: Vec<Module<Section>> = Vec::new();
    // SAFETY: The callback matches the expected signature and gets a pointer to `modules`,
    // which outlives the call.
    unsafe { libc::dl_iterate_phdr(Some(add_module), (&raw mut modules).cast()) };
    modules
}

unsafe extern "C" fn add_module(
    info: *mut libc::dl_phdr_info,
    _: usize,
    modules: *mut c_void,
) -> c_int {
    // SAFETY: The loader passes a valid entry, and `modules` comes from the caller above.
    unsafe {
        let modules = &mut *modules.cast::<Vec<Module<Section>>>();
        // The executable is always reported first.
        let is_executable = modules.is_empty();
        modules.extend(read_module(&*info, is_executable));
        0
    }
}

/// # Safety
/// `info` must describe a loaded module that stays loaded during the call, and `is_executable`
/// must only be set for the executable.
unsafe fn read_module(info: &libc::dl_phdr_info, is_executable: bool) -> Option<Module<Section>> {
    /// `DW_EH_PE_pcrel | DW_EH_PE_sdata4`, which every common linker writes.
    const PC_RELATIVE_I32: u8 = 0x1B;

    let base = info.dlpi_addr;
    // SAFETY: The loader provides `dlpi_phnum` headers.
    let headers = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
    let segments = || {
        headers
            .iter()
            .filter(|header| header.p_type == libc::PT_LOAD)
            .map(|header| header.p_vaddr..header.p_vaddr + header.p_memsz)
    };
    let first = segments().map(|segment| segment.start).min()?;
    let last = segments().map(|segment| segment.end).max()?;

    let index = headers
        .iter()
        .find(|header| header.p_type == libc::PT_GNU_EH_FRAME)?;
    let index = index.p_vaddr..index.p_vaddr + index.p_memsz;
    let bytes = |range: &std::ops::Range<u64>| -> &'static [u8] {
        // SAFETY: Only used with ranges inside a loaded segment. The result does not leave this
        // function unless the module is the executable, which is never unloaded.
        unsafe {
            std::slice::from_raw_parts(
                with_exposed_provenance((base + range.start) as usize),
                (range.end - range.start) as usize,
            )
        }
    };
    let index_bytes = bytes(&index);
    let [_, PC_RELATIVE_I32, _, _, offset @ ..] = index_bytes else {
        return None;
    };
    let offset = i32::from_ne_bytes(offset.first_chunk().copied()?);
    let frames_start = (index.start + 4).checked_add_signed(i64::from(offset))?;
    // The section's length is not in the program headers. The index has the position of every
    // entry, so reading on to the end of the segment is harmless.
    let frames = frames_start
        ..segments()
            .find(|segment| segment.contains(&frames_start))?
            .end;

    let section = |range: &std::ops::Range<u64>| {
        if is_executable {
            Section::Borrowed(bytes(range))
        } else {
            Section::Owned(bytes(range).to_vec())
        }
    };
    let sections = ExplicitModuleSectionInfo {
        eh_frame: Some(section(&frames)),
        eh_frame_svma: Some(frames),
        eh_frame_hdr: Some(section(&index)),
        eh_frame_hdr_svma: Some(index),
        ..Default::default()
    };
    Some(Module::new(
        String::new(),
        base + first..base + last,
        base,
        sections,
    ))
}
