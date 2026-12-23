//! Executable storage for a single, relocation-free native function.
//! A writable page is never callable. Publication occurs only after the
//! platform has switched permissions and synchronized instruction fetch.
use core::ffi::c_void;

#[cfg(unix)]
pub(super) fn map(code: &[u8]) -> Option<(*mut c_void, usize)> {
    publish(code.len(), |_| Some(std::borrow::Cow::Borrowed(code)))
}

// Assemble both halves before RX publication. The caller only receives
// the fixed child address for code generation, never for execution here.
#[cfg(all(unix, feature = "jit"))]
pub(super) fn pair(
    child: &[u8],
    lower: impl FnOnce(*mut c_void) -> Option<Vec<u8>>,
) -> Option<(*mut c_void, usize)> {
    if child.is_empty() || child.len() > 2048 {
        return None;
    }
    publish(4096, |base| {
        let mut parent = lower(base.wrapping_add(2048))?;
        if parent.is_empty() || parent.len() > 2048 {
            return None;
        }
        parent.resize(2048, 0);
        parent.extend_from_slice(child);
        Some(std::borrow::Cow::Owned(parent))
    })
}
#[cfg(unix)]
fn publish<'a>(
    size: usize,
    build: impl FnOnce(*mut c_void) -> Option<std::borrow::Cow<'a, [u8]>>,
) -> Option<(*mut c_void, usize)> {
    // SAFETY: sysconf reads a constant platform property.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
    if !page.is_power_of_two() {
        return None;
    }
    let len = size.checked_next_multiple_of(page)?;
    // SAFETY: Fresh private mapping of at least code.len() bytes. The
    // source is a distinct allocation. On any failure release exactly once.
    unsafe {
        let ptr = libc::mmap(
            core::ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        );
        if ptr == libc::MAP_FAILED {
            return None;
        }
        if ptr.is_null() {
            libc::munmap(ptr, len);
            return None;
        }
        let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build(ptr)))
            .ok()
            .flatten();
        let Some(code) = code.filter(|v| !v.is_empty() && v.len() <= len) else {
            libc::munmap(ptr, len);
            return None;
        };
        core::ptr::copy_nonoverlapping(code.as_ptr(), ptr.cast(), code.len());
        if libc::mprotect(ptr, len, libc::PROT_READ | libc::PROT_EXEC) != 0 {
            libc::munmap(ptr, len);
            return None;
        }
        #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
        {
            unsafe extern "C" {
                fn __clear_cache(start: *mut c_void, end: *mut c_void);
            }
            __clear_cache(ptr, ptr.add(code.len()));
        }
        #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
        {
            unsafe extern "C" {
                fn sys_icache_invalidate(start: *mut c_void, len: usize);
            }
            sys_icache_invalidate(ptr, code.len());
        }
        Some((ptr, len))
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, permissions: u32) -> *mut c_void;
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        permissions: u32,
        previous: *mut u32,
    ) -> i32;
    fn VirtualFree(address: *mut c_void, size: usize, kind: u32) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn FlushInstructionCache(process: *mut c_void, address: *const c_void, size: usize) -> i32;
}
#[cfg(windows)]
pub(super) fn map(code: &[u8]) -> Option<(*mut c_void, usize)> {
    let len = code.len().checked_next_multiple_of(4096)?;
    // SAFETY: Windows x64. Reserve and commit anonymous RW pages,
    // publish only after RX and instruction-cache synchronization.
    unsafe {
        let ptr = VirtualAlloc(core::ptr::null_mut(), len, 0x3000, 4);
        if ptr.is_null() {
            return None;
        }
        core::ptr::copy_nonoverlapping(code.as_ptr(), ptr.cast(), code.len());
        let mut old = 0;
        if VirtualProtect(ptr, len, 0x20, &mut old) == 0
            || FlushInstructionCache(GetCurrentProcess(), ptr, len) == 0
        {
            VirtualFree(ptr, 0, 0x8000);
            return None;
        }
        Some((ptr, len))
    }
}

/// The caller owns the mapping, with no active call or surviving alias.
pub(super) unsafe fn release(ptr: *mut c_void, _len: usize) {
    #[cfg(unix)]
    unsafe {
        libc::munmap(ptr, _len);
    }
    #[cfg(windows)]
    unsafe {
        VirtualFree(ptr, 0, 0x8000);
    }
}
