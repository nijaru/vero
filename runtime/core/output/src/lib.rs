//! Separate core.a member so plain C links need no allocator or panic runtime.
#![no_std]
use core::ffi::{c_int, c_void};

unsafe extern "C" {
    fn write(fd: c_int, data: *const c_void, len: usize) -> isize;
    #[cfg_attr(target_os = "macos", link_name = "__error")]
    #[cfg_attr(target_os = "linux", link_name = "__errno_location")]
    fn errno_location() -> *mut c_int;
}

/// # Safety
/// `data` must be readable for `len` bytes for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_standard_write(
    fd: c_int,
    mut data: *const u8,
    mut len: usize,
) -> i32 {
    const EINTR: c_int = 4;
    while len != 0 {
        let n = unsafe { write(fd, data.cast(), len) };
        if n > 0 {
            // POSIX guarantees that write accepts at most len bytes.
            data = unsafe { data.add(n as usize) };
            len = len.wrapping_sub(n as usize);
        } else if n == 0 || unsafe { *errno_location() } != EINTR {
            return 1;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_io_init() {
    unsafe extern "C" {
        fn abort() -> !;
        fn signal(sig: c_int, handler: *mut c_void) -> *mut c_void;
    }
    // The generated C entry point does not run Rust's startup code. On
    // macOS and Linux use SIG_IGN for SIGPIPE so write can report EPIPE.
    const SIGPIPE: c_int = 13;
    let sig_ign = core::ptr::without_provenance_mut(1);
    if unsafe { signal(SIGPIPE, sig_ign) }.addr() == usize::MAX {
        unsafe { abort() };
    }
}
