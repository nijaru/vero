// The lexical list and affine observer hold independent references. Only
// wait or the owning drain may retire work. A defer observing a drained
// command sees the saved status, never a second publication. List links
// belong to the activation, not the thread on which its fiber is running.
use vero_hosted::qualification::probe;
use std::sync::{Arc,Mutex};

struct Registration {
    head: *mut Id,
    next: std::cell::Cell<Id>,
    backend: Backend,
    read: usize,
    state: Mutex<CompletionState>,
}

enum CompletionState {
    Reserved,
    Pending(Work, Option<Publication>),
    Retired(i32),
}

enum Work {
    Submitted(Id),
    // Test-only: keep both resources alive without blocking sibling commands.
    Deferred(Arc<Handle>, Arc<Handle>, i64, *mut u8),
    Quiescent(i32),
}
struct Publication {
    bytes: Vec<u8>,
    destination: *mut u8,
}

unsafe fn register(
    head: *mut Id,
    backend: Backend,
    read: usize,
    publication: Option<Publication>,
    dispatch: impl FnOnce() -> Option<Work>,
) -> Id {
    let next = if head.is_null() {
        null_mut()
    } else {
        unsafe { *head }
    };
    let node = Arc::new(Registration {
        head,
        next: std::cell::Cell::new(next),
        backend,
        read,
        state: Mutex::new(CompletionState::Reserved),
    });
    // The activation owns its list exclusively. Publish before entering the
    // driver and keep retirement out until the ticket has been attached.
    let mut state = node.state.lock().unwrap();
    if !head.is_null() {
        unsafe {
            *head = Arc::into_raw(node.clone()).cast_mut().cast();
        }
    }
    let Some(work) = dispatch() else {
        if !head.is_null() {
            unsafe {
                debug_assert_eq!((*head).cast_const().cast(), Arc::as_ptr(&node));
                drop(Arc::from_raw((*head).cast::<Registration>()));
                *head = next;
            }
        }
        return null_mut();
    };
    *state = CompletionState::Pending(work, publication);
    drop(state);
    if let Some(p) = probe() {
        p.lock().unwrap().live += 1;
    }
    Arc::into_raw(node).cast_mut().cast()
}

#[cfg(all(test, any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
#[test]
fn refusal_restores_the_lexical_head_after_dispatch() {
    let mut head = null_mut();
    let slot = &raw mut head;
    unsafe {
        let first = register(slot, Backend::Vulkan, 0, None, || {
            assert!(!(*slot).is_null());
            Some(Work::Quiescent(OK))
        });
        assert_eq!(head, first);
        let refused = register(slot, Backend::Vulkan, 0, None, || {
            assert_ne!(*slot, first);
            assert_eq!((*(*slot).cast::<Registration>()).next.get(), first);
            None
        });
        assert!(refused.is_null());
        assert_eq!(head, first);
        assert_eq!(__vero_gpu_wait(first), OK);
        assert!(head.is_null());
    }
}

unsafe fn retire(node: &Registration, reason: &'static str) -> i32 {
    unsafe {
        let mut state = node.state.lock().unwrap();
        let (work, publication) = match &mut *state {
            CompletionState::Reserved => unreachable!("dispatch holds the state lock"),
            CompletionState::Retired(code) => return *code,
            CompletionState::Pending(work, publication) => (work, publication.take()),
        };
        let (head, backend, read) = (node.head, node.backend, node.read);
        if read == 1
            && let Some(p) = probe()
        {
            let mut p = p.lock().unwrap();
            if let Some((phase, release)) = p.hold {
                assert_eq!(release, reason);
                assert_eq!(p.last, 3);
                assert!(matches!(
                    (phase, &*work),
                    ("hardware", Work::Deferred(..)) | ("publish", Work::Quiescent(OK))
                ));
                p.gates += 1;
                p.line(format!(
                    "read={read} gate={phase} release={reason} last_retired={} hits={}",
                    p.last, p.gates
                ));
            }
        }
        let mut result = match work {
            Work::Submitted(raw) => dispatch!(backend, __vero_gpu_wait(*raw)),
            Work::Quiescent(code) => *code,
            Work::Deferred(dev, src, count, dst) => {
                let mut code = ADMISSION;
                let raw = dispatch!(
                    backend,
                    __vero_gpu_download(dev.raw, src.raw, *count, *dst, *count, &mut code)
                );
                if raw.is_null() {
                    EXECUTION
                } else {
                    probe().unwrap().lock().unwrap().copies += 1;
                    dispatch!(backend, __vero_gpu_wait(raw))
                }
            }
        };
        // Backends have consumed the hardware ticket. A suppressed private
        // copy can no longer be retried by any backend destructor.
        if let Some(stage) = publication
            && result == OK
        {
            let mut p = probe().unwrap().lock().unwrap();
            if p.fault == format!("late:{read}") {
                result = EXECUTION;
                p.hit(format!("late:{read}"));
            } else if !stage.bytes.is_empty() {
                std::ptr::copy_nonoverlapping(
                    stage.bytes.as_ptr(),
                    stage.destination,
                    stage.bytes.len(),
                );
            }
        }
        *state = CompletionState::Retired(result);
        if !head.is_null() {
            let mut link = head;
            while !std::ptr::eq((*link).cast::<Registration>(), node) {
                link = (*(*link).cast::<Registration>()).next.as_ptr();
            }
            let removed = *link;
            *link = node.next.get();
            drop(Arc::from_raw(removed.cast::<Registration>()));
        }
        if let Some(p) = probe() {
            let mut p = p.lock().unwrap();
            p.live -= 1;
            if read != 0 {
                p.last = read;
            }
            if read == 1 && p.hold.is_some() && matches!(reason, "error" | "cancel") {
                p.exits += 1;
                let host = if result == OK {
                    "published"
                } else {
                    "suppressed"
                };
                p.line(format!(
                    "read={read} quiescent=1 host={host} before_return=1 hits={}",
                    p.exits
                ));
            }
        }
        result
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_drain(head: *mut Id, reason: i32) {
    let reason = match reason {
        1 => "error",
        2 => "cancel",
        _ => "drain",
    };
    unsafe {
        while !(*head).is_null() {
            let ptr = (*head).cast::<Registration>();
            Arc::increment_strong_count(ptr);
            let node = Arc::from_raw(ptr);
            retire(&node, reason);
        }
    }
}

