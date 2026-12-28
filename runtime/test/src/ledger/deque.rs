use vero_core::{__vero_alloc_zeroed, __vero_dealloc};

static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_deque_alloc(size: usize, align: usize) -> *mut u8 {
    let id = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if matches!(id, 1 | 3 | 4 | 5 | 6) {
        println!("refused {id}");
        return std::ptr::null_mut();
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr.addr(), id, size, align));
    ptr
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_probe_deque_free(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let pos = live
            .iter()
            .position(|entry| entry.0 == ptr.addr())
            .expect("duplicate or foreign free");
        let (_, id, bytes, alignment) = live.swap_remove(pos);
        assert_eq!((size, align), (bytes, alignment));
        println!("free {id}");
    }
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}
