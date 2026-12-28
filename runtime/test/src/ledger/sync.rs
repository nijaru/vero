use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use vero_core::{__vero_alloc_zeroed, __vero_dealloc};
#[repr(C)]
struct RcHeader {
    strong: AtomicUsize,
    weak: AtomicUsize,
}
unsafe extern "C" {
    fn __vero_rc_update(header: *mut RcHeader, atomic: bool, op: u8) -> bool;
}

static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, usize, usize, usize)>> =
    std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_sync_alloc(size: usize, align: usize) -> *mut u8 {
    let id = ATTEMPTS.fetch_add(1, Relaxed) + 1;
    if matches!(id, 2 | 4 | 6 | 7) {
        println!("refused {id}");
        return std::ptr::null_mut();
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr.addr(), size, align, id));
    ptr
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_probe_sync_free(ptr: *mut u8, size: usize, align: usize) {
    let mut live = LIVE.lock().unwrap();
    let index = live
        .iter()
        .position(|entry| entry.0 == ptr.addr())
        .expect("duplicate or foreign deallocation");
    let (_, s, a, id) = live.swap_remove(index);
    assert_eq!((s, a), (size, align));
    println!("free {id}");
    unsafe {
        __vero_dealloc(ptr, size, align);
    }
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_sync_observe(id: i64) {
    println!("drop {id}");
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_sync_cancel_sleep(_: u64) -> bool {
    false
}

#[unsafe(no_mangle)]
extern "C" fn __vero_probe_sync_race() {
    assert!(LIVE.lock().unwrap().is_empty());
    for _ in 0..128 {
        // A stack header isolates the counter protocol: no allocator or
        // Vero scheduler is involved. Each side owns a distinct handle.
        let mut header = RcHeader {
            strong: AtomicUsize::new(1),
            weak: AtomicUsize::new(2),
        };
        let bits = &mut header as *mut RcHeader as usize;
        let start = std::sync::Barrier::new(2);
        let drops = AtomicUsize::new(0);
        let last = |header: *mut RcHeader| {
            if unsafe { __vero_rc_update(header, true, 3) } {
                drops.fetch_add(1, Relaxed);
                unsafe { __vero_rc_update(header, true, 4) }
            } else {
                false
            }
        };
        let frees = std::thread::scope(|s| {
            let upgrade = s.spawn(|| {
                let header = bits as *mut RcHeader;
                start.wait();
                if unsafe { __vero_rc_update(header, true, 2) } {
                    assert!(!last(header)); // the explicit weak is still live
                }
                start.wait();
                assert!(!unsafe { __vero_rc_update(header, true, 2) });
                usize::from(unsafe { __vero_rc_update(header, true, 4) })
            });
            start.wait();
            let freed = last(bits as *mut RcHeader);
            start.wait();
            usize::from(freed) + upgrade.join().unwrap()
        });
        assert_eq!(drops.load(Relaxed), 1);
        assert_eq!(frees, 1);
    }
}
