// The lexical list and affine observer hold independent references. Only
// wait or the owning drain may retire work. A defer observing a drained
// command sees the saved status, never a second publication. List links
// belong to the activation, not the thread on which its fiber is running.
use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};

struct Registration {
    head: *mut Id,
    next: std::cell::Cell<Id>,
    backend: Backend,
    read: usize,
    state: Mutex<CompletionState>,
}

enum CompletionState {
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
    work: Work,
    read: usize,
    publication: Option<Publication>,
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
        state: Mutex::new(CompletionState::Pending(work, publication)),
    });
    if !head.is_null() {
        unsafe {
            *head = Arc::into_raw(node.clone()).cast_mut().cast();
        }
    }
    if let Some(p) = probe() {
        p.lock().unwrap().live += 1;
    }
    Arc::into_raw(node).cast_mut().cast()
}

unsafe fn retire(node: &Registration, reason: &'static str) -> i32 {
    unsafe {
        let mut state = node.state.lock().unwrap();
        let (work, publication) = match &mut *state {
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

struct Probe {
    file: std::fs::File,
    identity: Option<String>,
    hold: Option<(&'static str, &'static str)>,
    fault: String,
    attempts: usize,
    reads: usize,
    kernels: usize,
    copies: usize,
    live: usize,
    last: usize,
    gates: usize,
    faults: usize,
    exits: usize,
}
static PROBE: OnceLock<Mutex<Probe>> = OnceLock::new();
fn probe() -> Option<&'static Mutex<Probe>> {
    PROBE.get()
}
impl Probe {
    fn line(&self, text: String) {
        writeln!(&self.file, "{text}").unwrap();
    }
    fn device(&mut self, name: String) {
        if let Some(old) = &self.identity {
            assert_eq!(old, &name);
        } else {
            self.line(name.clone());
            self.identity = Some(name);
        }
    }
    fn hit(&mut self, fault: String) {
        self.faults += 1;
        self.line(format!("fault={fault} hits={}", self.faults));
    }
}

pub(super) fn enable_probe() {
    let Some(path) = std::env::var_os("VERO_GATE4_RECEIPT") else {
        return;
    };
    assert!(std::path::Path::new(&path).is_absolute());
    let hold = std::env::var("VERO_GATE4_HOLD").ok().map(|s| {
        let mut parts = s.split(':');
        assert_eq!(parts.next(), Some("1"));
        let requested = parts.next().unwrap();
        let phase = ["hardware", "publish"]
            .into_iter()
            .find(|v| *v == requested)
            .unwrap();
        let why = parts.next().unwrap();
        let release = ["drain", "wait", "error", "cancel"]
            .into_iter()
            .find(|v| *v == why)
            .unwrap();
        assert!(parts.next().is_none());
        (phase, release)
    });
    let fault = std::env::var("VERO_GATE4_FAULT").unwrap_or_default();
    assert!(matches!(
        fault.as_str(),
        "" | "strict:1" | "late:1" | "late:2" | "refuse:2"
    ));
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(path)
        .unwrap();
    assert!(
        PROBE
            .set(Mutex::new(Probe {
                file,
                identity: None,
                hold,
                fault,
                attempts: 0,
                reads: 0,
                kernels: 0,
                copies: 0,
                live: 0,
                last: 0,
                gates: 0,
                faults: 0,
                exits: 0
            }))
            .is_ok()
    );
}
pub(super) fn finish_probe() {
    if let Some(p) = probe() {
        let p = p.lock().unwrap();
        assert_eq!(p.live, 0);
        assert_eq!(p.gates, usize::from(p.hold.is_some()));
        assert_eq!(p.faults, usize::from(!p.fault.is_empty()));
        p.line(format!(
            "kernels={} copies={} live={}",
            p.kernels, p.copies, p.live
        ));
    }
}
