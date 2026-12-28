use vero_core::{__vero_alloc_zeroed, __vero_dealloc};

static ATTEMPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, usize, usize, usize)>> =
    std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __vero_probe_pool_alloc(size: usize, align: usize) -> *mut u8 {
    let n = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n == 11 || n == 14 {
        return __vero_alloc_zeroed(usize::MAX, align);
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr as usize, n, size, align));
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_probe_pool_free(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let i = live
            .iter()
            .position(|entry| entry.0 == ptr as usize)
            .expect("duplicate or foreign free");
        let (_, n, original_size, original_align) = live.swap_remove(i);
        assert_eq!((size, align), (original_size, original_align));
        println!("{n}");
    }
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}
