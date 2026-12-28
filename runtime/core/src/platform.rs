use alloc::vec::Vec;
use core::{
    alloc::{GlobalAlloc, Layout},
    ffi::{c_int, c_void},
    fmt, ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

unsafe extern "C" {
    pub(super) fn abort() -> !;
    fn posix_memalign(out: *mut *mut u8, align: usize, size: usize) -> c_int;
    fn calloc(count: usize, size: usize) -> *mut u8;
    fn free(p: *mut c_void);

}

pub struct Posix;
unsafe impl GlobalAlloc for Posix {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { dealloc(p, layout) }
    }
}

pub(super) unsafe fn alloc(layout: Layout) -> *mut u8 {
    let mut p = ptr::null_mut();
    let align = layout.align().max(size_of::<usize>());
    if unsafe { posix_memalign(&mut p, align, layout.size()) } == 0 {
        p
    } else {
        ptr::null_mut()
    }
}

pub(super) unsafe fn alloc_zeroed(layout: Layout) -> *mut u8 {
    if layout.align() <= align_of::<usize>() {
        return unsafe { calloc(1, layout.size()) };
    }
    let p = unsafe { alloc(layout) };
    if !p.is_null() {
        unsafe { p.write_bytes(0, layout.size()) };
    }
    p
}

pub(super) unsafe fn dealloc(p: *mut u8, _layout: Layout) {
    unsafe { free(p.cast()) }
}

pub use vero_output::__vero_standard_write;

pub(super) struct Stderr;
impl fmt::Write for Stderr {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if unsafe { __vero_standard_write(2, s.as_ptr(), s.len()) } == 0 {
            Ok(())
        } else {
            Err(fmt::Error)
        }
    }
}

pub(super) struct DebugWriter<'a>(pub &'a mut Vec<u8>);
impl fmt::Write for DebugWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

pub(super) struct FloatWriter {
    pub out: *mut u8,
    pub used: usize,
}
impl fmt::Write for FloatWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if s.len() > 512 - self.used {
            return Err(fmt::Error);
        }
        unsafe { ptr::copy_nonoverlapping(s.as_ptr(), self.out.add(self.used), s.len()) };
        self.used += s.len();
        Ok(())
    }
}

type Confirmation = unsafe extern "C" fn(i32, *const u8, usize);
static CONFIRM: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
pub fn set_confirmation(confirm: Confirmation) {
    CONFIRM.store(confirm as *mut (), Ordering::Release);
}
pub(super) fn confirm_failure(message: &[u8]) {
    let f = CONFIRM.load(Ordering::Acquire);
    if !f.is_null() {
        // Only set_confirmation publishes pointers, for the process lifetime.
        unsafe {
            core::mem::transmute::<*mut (), Confirmation>(f)(1, message.as_ptr(), message.len())
        };
    }
}
