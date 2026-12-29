use std::ffi::c_void;
use std::ops::Range;
use std::ptr::{null_mut, with_exposed_provenance};
use std::time::Duration;

use framehop::ExplicitModuleSectionInfo;
use framehop::x86_64::{Reg, UnwindRegsX86_64};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_CONTROL_AMD64, CONTEXT_INTEGER_AMD64, GetThreadContext, IMAGE_NT_HEADERS64,
    IMAGE_SECTION_HEADER,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleHandleExW, GetModuleHandleW,
};
use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::SystemServices::IMAGE_DOS_HEADER;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, ResumeThread, SuspendThread};

use super::{Module, Section, StackCopy, Thread, is_in_syscall};

/// `GetThreadContext` requires this alignment.
#[repr(align(16))]
struct AlignedContext(CONTEXT);

pub struct StackCopier(Box<AlignedContext>);

impl StackCopier {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the Linux copier can fail to install its signal handler"
    )]
    pub fn new() -> Option<Self> {
        Some(Self(Box::new(AlignedContext(CONTEXT::default()))))
    }

    #[expect(
        clippy::unused_self,
        clippy::needless_pass_by_ref_mut,
        reason = "the Linux copier remembers stacks"
    )]
    pub const fn forget(&mut self, _: u64) {}

    /// Copies a thread's stack. Runs `while_stopped` before the thread continues.
    pub fn copy(
        &mut self,
        thread: &Thread,
        copy: &mut StackCopy,
        _: Duration,
        while_stopped: impl FnOnce(),
    ) -> bool {
        let context = &mut self.0.0;
        context.ContextFlags = CONTEXT_CONTROL_AMD64 | CONTEXT_INTEGER_AMD64;
        // SAFETY: The handle is open with suspend and context access. Until `ResumeThread`,
        // nothing here allocates or locks. `GetThreadContext` returns once the thread has
        // really stopped, so its stack does not change during the copy.
        unsafe {
            if SuspendThread(thread.handle()) == u32::MAX {
                return false;
            }
            let ok = GetThreadContext(thread.handle(), context) != 0;
            if ok {
                while_stopped();
                copy.in_syscall = is_in_syscall(context.Rip);
                copy.len = copy_stack(context.Rsp, &mut copy.bytes);
            }
            ResumeThread(thread.handle());
            if !ok {
                return false;
            }
        }
        copy.ip = context.Rip;
        copy.sp = context.Rsp;
        copy.registers = UnwindRegsX86_64::new(context.Rip, context.Rsp, context.Rbp);
        for (register, value) in [
            (Reg::RAX, context.Rax),
            (Reg::RBX, context.Rbx),
            (Reg::RCX, context.Rcx),
            (Reg::RDX, context.Rdx),
            (Reg::RSI, context.Rsi),
            (Reg::RDI, context.Rdi),
            (Reg::R8, context.R8),
            (Reg::R9, context.R9),
            (Reg::R10, context.R10),
            (Reg::R11, context.R11),
            (Reg::R12, context.R12),
            (Reg::R13, context.R13),
            (Reg::R14, context.R14),
            (Reg::R15, context.R15),
        ] {
            copy.registers.set(register, value);
        }
        true
    }
}

/// Copies from `sp` to the end of the stack and returns the number of bytes.
///
/// # Safety
/// `sp` must be the stack pointer of a stopped thread.
unsafe fn copy_stack(sp: u64, buffer: &mut [u8]) -> usize {
    let start = with_exposed_provenance::<c_void>(sp as usize);
    let mut region = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: `region` is a valid place of the given size.
    let written = unsafe {
        VirtualQuery(
            start,
            &raw mut region,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if written == 0 {
        return 0;
    }
    // The committed part of a stack is one region that ends at the stack's base.
    let end = region.BaseAddress.addr() + region.RegionSize;
    let length = (end - start.addr()).min(buffer.len());
    // SAFETY: The region is committed up to `end` and the thread is stopped.
    unsafe { std::ptr::copy_nonoverlapping(start.cast(), buffer.as_mut_ptr(), length) };
    length
}

pub fn empty_registers() -> UnwindRegsX86_64 {
    UnwindRegsX86_64::new(0, 0, 0)
}

/// Unwind information of every loaded module.
pub fn modules() -> Vec<Module<Section>> {
    let mut handles: Vec<HMODULE> = vec![null_mut(); 1024];
    let mut needed = 0;
    // SAFETY: `handles` is valid for the given number of bytes.
    let ok = unsafe {
        K32EnumProcessModules(
            GetCurrentProcess(),
            handles.as_mut_ptr(),
            size_of_val(handles.as_slice()) as u32,
            &raw mut needed,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    handles.truncate(needed as usize / size_of::<HMODULE>());
    // SAFETY: A null name asks for the executable.
    let executable = unsafe { GetModuleHandleW(std::ptr::null()) };
    handles
        .into_iter()
        .filter_map(|handle| {
            let mut pinned = null_mut();
            // SAFETY: Takes a reference to the module that contains the address, if there still
            // is one, so it cannot unload while its headers and sections are read.
            let ok = unsafe {
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                    handle.cast_const().cast(),
                    &raw mut pinned,
                )
            };
            if ok == 0 {
                return None;
            }
            // SAFETY: `pinned` is loaded and stays loaded until the reference is released.
            let module = unsafe { read_module(pinned, pinned == executable) };
            // SAFETY: Releases the reference taken above.
            unsafe { FreeLibrary(pinned) };
            module
        })
        .collect()
}

/// # Safety
/// `handle` must be a loaded module, and `is_executable` must only be set for the executable.
unsafe fn read_module(handle: HMODULE, is_executable: bool) -> Option<Module<Section>> {
    /// Large libraries go without the function prologue analysis that needs their code.
    const MAX_COPIED_SECTION: usize = 16 * 1024 * 1024;

    let base = handle.cast_const().cast::<u8>();
    // SAFETY: A loaded module starts with valid headers.
    #[expect(clippy::cast_ptr_alignment, reason = "the headers are read unaligned")]
    let (headers, sections) = unsafe {
        let dos = base.cast::<IMAGE_DOS_HEADER>().read_unaligned();
        let nt = base.offset(dos.e_lfanew as isize);
        let headers = nt.cast::<IMAGE_NT_HEADERS64>().read_unaligned();
        let sections = nt
            .add(std::mem::offset_of!(IMAGE_NT_HEADERS64, OptionalHeader))
            .add(headers.FileHeader.SizeOfOptionalHeader as usize)
            .cast::<IMAGE_SECTION_HEADER>();
        (headers, sections)
    };
    let start = base.addr() as u64;
    let find = |name: &[u8]| -> Option<(Range<u64>, Option<Section>)> {
        (0..headers.FileHeader.NumberOfSections as usize).find_map(|index| {
            // SAFETY: The header has `NumberOfSections` section headers.
            let section = unsafe { sections.add(index).read_unaligned() };
            if section.Name.split(|&byte| byte == 0).next() != Some(name) {
                return None;
            }
            // SAFETY: Every variant of the union is an integer.
            let length = unsafe { section.Misc.VirtualSize } as usize;
            let from = start + u64::from(section.VirtualAddress);
            // SAFETY: The loader maps the whole section, and it stays mapped for this function,
            // or for the life of the process if this is the executable.
            let bytes: &'static [u8] = unsafe {
                std::slice::from_raw_parts(base.add(section.VirtualAddress as usize), length)
            };
            let data = if is_executable {
                Some(Section::Borrowed(bytes))
            } else {
                (length <= MAX_COPIED_SECTION).then(|| Section::Owned(bytes.to_vec()))
            };
            Some((from..from + length as u64, data))
        })
    };
    let split = |section: Option<(Range<u64>, Option<Section>)>| {
        section.map_or((None, None), |(range, data)| (Some(range), data))
    };
    let (text_svma, text) = split(find(b".text"));
    let (rdata_svma, rdata) = split(find(b".rdata"));
    let (xdata_svma, xdata) = split(find(b".xdata"));
    let sections = ExplicitModuleSectionInfo {
        // Everything above is an address in this process already.
        base_svma: start,
        text_svma,
        text,
        pdata: find(b".pdata")?.1,
        rdata_svma,
        rdata,
        xdata_svma,
        xdata,
        ..Default::default()
    };
    let range = start..start + u64::from(headers.OptionalHeader.SizeOfImage);
    Some(Module::new(String::new(), range, start, sections))
}
