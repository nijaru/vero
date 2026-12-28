use std::ffi::{CStr, c_char, c_int};
use std::sync::OnceLock;
use vero_core::text::View;

struct Args {
    count: usize,
    argv: *const *const c_char,
}

// The hosted entry receives immutable, process-long argv storage.
unsafe impl Send for Args {}
unsafe impl Sync for Args {}
static ARGS: OnceLock<Args> = OnceLock::new();

#[unsafe(no_mangle)]
extern "C" fn __vero_env_init(argc: c_int, argv: *const *const c_char) {
    let _ = ARGS.set(Args {
        count: argc.max(0) as usize,
        argv,
    });
}

#[unsafe(no_mangle)]
extern "C" fn __vero_env_len() -> usize {
    // A C-hosted library has no Vero entry point. Do not initialize argv
    // (or change the host's SIGPIPE disposition) on a library call.
    ARGS.get().map_or(0, |args| args.count.saturating_sub(1))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_env_get(
    index: i64,
    program: i32,
    validate: i32,
    out: *mut View,
) -> i32 {
    let Some(args) = ARGS.get() else { return 0 };
    let index = if program != 0 {
        0
    } else {
        let Ok(index) = usize::try_from(index) else {
            return 0;
        };
        index + 1
    };
    if index >= args.count {
        return 0;
    }
    let ptr = unsafe { *args.argv.add(index) };
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    if validate != 0 && std::str::from_utf8(bytes).is_err() {
        return 2;
    }
    unsafe {
        out.write(View::of(bytes));
    }
    1
}
