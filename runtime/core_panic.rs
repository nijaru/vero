//! Archive fallback for links without the std panic runtime.
#![no_std]

unsafe extern "C" {
    fn abort() -> !;
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { abort() }
}

// The producer binds this to the toolchain's private alloc error symbol.
#[unsafe(no_mangle)]
extern "C" fn allocation_failure(_: usize, _: usize) -> ! {
    unsafe { abort() }
}

#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() -> ! {
    unsafe { abort() }
}
