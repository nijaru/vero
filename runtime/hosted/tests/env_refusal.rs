//! Single-threaded so the environment and allocator belong to this test alone.
extern crate vero_hosted;

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use vero_core::text::{__vero_text_release, Buffer};

unsafe extern "C" {
    fn __vero_env_get_var(name: *const u8, len: usize, out: *mut *mut std::ffi::c_void) -> i32;
}

struct RefuseSize;
static REFUSE: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static ALLOCATOR: RefuseSize = RefuseSize;

// SAFETY: delegate unchanged layouts to System except for the selected refusal.
unsafe impl GlobalAlloc for RefuseSize {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REFUSE
            .compare_exchange(layout.size(), 0, Relaxed, Relaxed)
            .is_ok()
        {
            return ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}

fn main() {
    let name = "K".repeat(1023);
    let value = "x".repeat(7919);
    // SAFETY: no test harness, workers or other threads can read the environment.
    unsafe { std::env::set_var(&name, &value) };
    for refused in [value.len(), name.len() + 1, size_of::<Buffer>()] {
        let mut out = ptr::dangling_mut();
        REFUSE.store(refused, Relaxed);
        let status = unsafe { __vero_env_get_var(name.as_ptr(), name.len(), &mut out) };
        assert_eq!(REFUSE.swap(0, Relaxed), 0, "missed allocation of {refused}");
        assert_eq!(status, 19, "expected IoError.Allocation");
        assert_eq!(out, ptr::dangling_mut(), "published a result on refusal");
        assert_eq!(
            unsafe { __vero_env_get_var(name.as_ptr(), name.len(), &mut out) },
            0
        );
        assert!(!out.is_null());
        unsafe { __vero_text_release(out.cast()) };
    }
}
