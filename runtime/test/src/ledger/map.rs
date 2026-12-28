use vero_core::{__vero_alloc_zeroed, __vero_dealloc};

static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __vero_probe_map_alloc(size: usize, align: usize) -> *mut u8 {
    let count = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if super::refused("VERO_REFUSE_ALLOC", count) {
        return __vero_alloc_zeroed(usize::MAX, align);
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock()
        .unwrap()
        .push((ptr as usize, count, size, align));
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_probe_map_free(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let index = live
            .iter()
            .position(|entry| entry.0 == ptr as usize)
            .expect("duplicate or foreign deallocation");
        let (_, id, allocated_size, allocated_align) = live.swap_remove(index);
        assert_eq!((size, align), (allocated_size, allocated_align));
        println!("{id}");
    }
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}
