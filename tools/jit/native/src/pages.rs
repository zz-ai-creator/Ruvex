//! Linux x86-64 publication only. No relocation, guest pointers or callbacks.
#![allow(unsafe_code)]
use std::ptr::NonNull;

pub(super) struct Pages {
    start: NonNull<libc::c_void>,
    len: usize,
}
// SAFETY: published mappings are immutable, contain no data pointers and
// are released only by the exclusive owner after all calls have returned.
unsafe impl Send for Pages {}
unsafe impl Sync for Pages {}
impl Pages {
    /// # Safety
    /// Bytes must implement the closed ABI of call, touch only the given
    /// bank within bounds, and never retain its address.
    pub(super) unsafe fn publish(bytes: &[u8]) -> Option<Self> {
        let len = bytes.len();
        if len == 0 {
            return None;
        }
        // SAFETY: anonymous private pages have no aliases before publication.
        unsafe {
            let ptr = libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            if ptr == libc::MAP_FAILED {
                return None;
            }
            let Some(start) = NonNull::new(ptr) else {
                libc::munmap(ptr, len);
                return None;
            };
            let owner = Self { start, len };
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), len);
            if libc::mprotect(ptr, len, libc::PROT_READ | libc::PROT_EXEC) != 0 {
                return None;
            }
            Some(owner)
        }
    }
    pub(super) fn call(&self, pc: u32, bank: &mut [f64; 256 + super::WINDOW], limit: u32) -> u32 {
        assert!((1..=super::WINDOW as u32).contains(&limit));
        // SAFETY: publish guarantees the ABI and bounds. An exclusive bank
        // lives for the call. x86-64 has coherent instruction/data caches.
        unsafe {
            let f: extern "C" fn(u32, *mut f64, u32) -> u32 =
                std::mem::transmute(self.start.as_ptr());
            f(pc, bank.as_mut_ptr(), limit)
        }
    }
}
impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: exact base and extent of the owned allocation.
        unsafe {
            libc::munmap(self.start.as_ptr(), self.len);
        }
    }
}
