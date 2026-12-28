use vero_core::{__vero_alloc_zeroed, __vero_dealloc};

static ATTEMPTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LIVE: std::sync::Mutex<Option<(usize, usize, usize)>> = std::sync::Mutex::new(None);

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_erasure_record(id: i64) {
    println!("event {id}");
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_erasure_alloc(size: usize, align: usize) -> *mut u8 {
    assert_ne!(size, 0);
    if matches!(
        ATTEMPTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        0 | 1 | 3
    ) {
        println!("refused");
        return std::ptr::null_mut();
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    assert!(
        LIVE.lock()
            .unwrap()
            .replace((ptr.addr(), size, align))
            .is_none()
    );
    println!("alloc");
    ptr
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_probe_erasure_free(ptr: *mut u8, size: usize, align: usize) {
    assert!(!ptr.is_null());
    assert_eq!(LIVE.lock().unwrap().take(), Some((ptr.addr(), size, align)));
    println!("free");
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}
