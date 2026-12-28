use vero_core::{__vero_alloc_zeroed, __vero_dealloc};

static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __vero_probe_table_alloc(size: usize, align: usize) -> *mut u8 {
    let id = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if (7..=10).contains(&id) {
        let live = LIVE.lock().unwrap();
        for original in [3, 4] {
            let &(_, _, old_size, old_align) = live.iter().find(|e| e.1 == original).unwrap();
            assert_eq!((size, align), (old_size * 2, old_align));
        }
    }
    if id == 8 || id == 28 {
        println!("refuse {id}");
        return __vero_alloc_zeroed(usize::MAX, align);
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr as usize, id, size, align));
    println!("alloc {id}");
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_probe_table_free(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let index = live
            .iter()
            .position(|e| e.0 == ptr as usize)
            .expect("duplicate or foreign free");
        let (_, id, original_size, original_align) = live.swap_remove(index);
        assert_eq!((size, align), (original_size, original_align));
        println!("free {id}");
    }
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}
