use super::*;
use std::alloc::{GlobalAlloc, System};

struct FailNth;
#[global_allocator]
static ALLOCATOR: FailNth = FailNth;

thread_local! {
    // Only the admitting thread is under test, not background workers.
    static REMAINING: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every successful allocation and corresponding free uses System.
unsafe impl GlobalAlloc for FailNth {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REMAINING.with(|n| n.replace(n.get().saturating_sub(1))) == 1 {
            return ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}

#[test]
#[ignore = "run alone with an empty scheduler queue"]
fn admission_storage_refusal() {
    static ENTRIES: AtomicUsize = AtomicUsize::new(0);
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn enter(env: *mut u8, result: *mut u8) {
        ENTRIES.fetch_add(1, Ordering::Relaxed);
        unsafe { result.cast::<usize>().write(env.cast::<usize>().read()) };
    }
    unsafe extern "C" fn release(_: *mut u8) {
        DROPS.fetch_add(1, Ordering::Relaxed);
    }
    // Darwin initializes pthread locks lazily. Exercise scheduler storage,
    // not the host's infallible mutex initialization or worker startup.
    let scheduler = Scheduler::get().unwrap();
    drop(scheduler.stacks.lock().unwrap());
    drop(scheduler.inject.lock().unwrap());
    let input = 42usize;
    let attempt = |scope| unsafe {
        __vero_scope_spawn(
            scope,
            ptr::from_ref(&input).cast(),
            size_of::<usize>(),
            Some(release),
            Some(enter),
            size_of::<usize>(),
            None,
        )
    };
    // Fresh scopes force handle table growth. Queue storage is reserved last.
    // Refuse payload, result, task, fiber, handle table and queue in turn.
    for nth in 1..=6 {
        let scope = __vero_scope_enter(u64::MAX);
        drop(unsafe { &*scope }.scope.state.lock().unwrap());
        REMAINING.set(nth);
        let task = attempt(scope);
        assert_eq!(REMAINING.replace(0), 0);
        assert!(task.is_null(), "allocation {nth}");
        unsafe { __vero_scope_drain(scope) };
        assert_eq!(ENTRIES.load(Ordering::Relaxed), 0);
        assert_eq!(DROPS.load(Ordering::Relaxed), 0);
    }
    let scope = __vero_scope_enter(u64::MAX);
    drop(unsafe { &*scope }.scope.state.lock().unwrap());
    // A successful admission must not grow anything after reserving the queue.
    REMAINING.set(7);
    let task = attempt(scope);
    assert_eq!(REMAINING.replace(0), 1);
    assert!(!task.is_null());
    let mut result = 0usize;
    unsafe {
        __vero_task_join(task, ptr::from_mut(&mut result).cast());
        __vero_scope_drain(scope);
    }
    assert_eq!(input, result);
    assert_eq!(ENTRIES.load(Ordering::Relaxed), 1);
    assert_eq!(DROPS.load(Ordering::Relaxed), 1);
}
