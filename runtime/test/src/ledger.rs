//! Only the separate qualification sysroot contains these ABI interposers.
mod container;
mod deque;
mod erasure;
mod map;
mod pool;
mod sync;
mod table;

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

fn refused(key: &str, attempt: u64) -> bool {
    std::env::var(key).is_ok_and(|list| list.split(',').any(|n| n.parse() == Ok(attempt)))
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_init() {
    unsafe extern "C" {
        fn __vero_io_init();
    }
    unsafe { __vero_io_init() };
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_header() -> bool {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    refused("VERO_LEDGER_FAULTS", COUNT.fetch_add(1, Relaxed) + 1)
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_snapshot() -> bool {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    std::env::var("VERO_LEDGER_FAULTS").as_deref() == Ok("snapshot")
        && COUNT.fetch_add(1, Relaxed) == 0
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_shared() -> bool {
    std::env::var("VERO_LEDGER_FAULTS").as_deref() == Ok("shared")
}
