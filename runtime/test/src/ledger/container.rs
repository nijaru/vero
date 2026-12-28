use vero_core::{__vero_alloc_zeroed, __vero_dealloc};
type ArenaHeader = std::ffi::c_void;
unsafe extern "C" {
    fn __vero_arena_reset(ptr: *mut ArenaHeader);
    fn __vero_arena_free(ptr: *mut ArenaHeader);
}
static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_container_record_drop(id: i64) {
    println!("drop {id}");
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_probe_container_arena_reset(ptr: *mut ArenaHeader) {
    println!("arena reset");
    unsafe {
        __vero_arena_reset(ptr);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_probe_container_arena_free(ptr: *mut ArenaHeader) {
    println!("arena free");
    unsafe {
        __vero_arena_free(ptr);
    }
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_container_alloc(size: usize, align: usize) -> *mut u8 {
    let id = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if matches!(id, 2 | 9 | 11 | 14 | 16 | 18 | 19 | 20) {
        println!("refused");
        return std::ptr::null_mut();
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr.addr(), id, size, align));
    ptr
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_probe_container_free(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let index = live
            .iter()
            .position(|entry| entry.0 == ptr.addr())
            .expect("duplicate or foreign deallocation");
        let (_, id, allocated_size, allocated_align) = live.swap_remove(index);
        assert_eq!((size, align), (allocated_size, allocated_align));
        println!("buffer {id} freed");
    }
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}
