use super::*;

#[test]
fn native_refcount_cleanup_and_allocation_refusal() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let input = root.join("main.vro");
    fs::write(&input, SOURCE).unwrap();
    let graph = crate::pkg::load(
        root,
        Some(&input),
        None,
        crate::pkg::Target::host(),
        crate::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = SourceMap::default();
    let hir = crate::hir::build(&graph, &mut sources).unwrap();
    let checked = crate::checked::check_package(&hir, &graph).unwrap();
    let mono = crate::lower::specialize(&checked).unwrap();
    // Inject allocation refusal at the allocator boundary, not in Vero's
    // generated control flow. The ledger checks every allocation/free pair.
    let sync = include_str!("runtime_sync.rs").replace(
        "alloc(storage.layout).cast::<VeroMutex>()",
        "crate::__test_mutex_alloc(storage.layout).cast::<VeroMutex>()",
    );
    let source = include_str!("runtime.rs")
        .replace(
            "mod runtime_sync;",
            &format!("mod runtime_sync {{\n{sync}\n}}"),
        )
        .replace(
            "let header = __vero_alloc_zeroed(",
            "let header = __test_alloc(",
        )
        .replace(
            "__vero_dealloc(header.cast(),",
            "__test_free(header.cast(),",
        );
    let runtime = prepare_runtime(&format!("{source}\n{PROBE}")).unwrap();
    let mlir = mlir::lower(
        &mono,
        &sources,
        mlir::Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    let observer = mono
        .checked
        .functions
        .iter()
        .position(|f| f.name == "observe")
        .unwrap();
    let race = mono
        .checked
        .functions
        .iter()
        .position(|f| f.name == "race")
        .unwrap();
    let mlir = mlir
        .replacen(
            '\n',
            "\n  llvm.func @__test_observe(i64)\n  llvm.func @__test_race()\n  llvm.func @__test_cancel_sleep(i64) -> i1\n",
            1,
        )
        .replace(
            &format!("llvm.call @vero_fn_{observer}("),
            "llvm.call @__test_observe(",
        )
        .replace(
            &format!("llvm.call @vero_fn_{race}("),
            "llvm.call @__test_race(",
        )
        .replace("llvm.call @__vero_sleep_ns(", "llvm.call @__test_cancel_sleep(")
        .replace("llvm.call @__vero_sleep_until_ns(", "llvm.call @__test_cancel_sleep(");
    let bin = compile_mlir(&runtime, &mlir, &[], root, false).unwrap();
    let result = Command::new(bin).output().unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "drop 1\nfree 1\nrefused 2\ndrop 2\ndrop 3\nfree 3\nrefused 4\ndrop 4\nfree 5\nrefused 6\ndrop 6\nrefused 7\ndrop 7\nrefused mutex\ndrop 8\nrefused mutex\ndrop 9\n"
    );
}

const SOURCE: &str = r#"
import std.sync.{Shared, Arc, Mutex}
import std.time.{sleep, sleep_until, Duration, Instant}
struct Probe { id: int }
fn observe(id: int) { assert(id > 0) }
fn race() { assert(false) }
impl Drop for Probe { fn drop(mut self) { observe(self.id) } }
fn main() {
    let a = Shared.new(Probe { id: 1 })?
    let w = a.downgrade()
    drop(take a)
    if let Some(_) = w.upgrade() { assert(false) }
    drop(take w)
    match Shared.new_recover(Probe { id: 2 }) {
        Ok(_) => assert(false),
        Err((.Refused, owner)) => { assert(owner.id == 2); drop(take owner) },
    }
    let arc = Arc.new(Probe { id: 3 })?
    let weak = arc.downgrade()
    drop(take arc)
    if let Some(_) = weak.upgrade() { assert(false) }
    drop(take weak)
    match Arc.new_recover(Probe { id: 4 }) {
        Ok(_) => assert(false),
        Err((.Refused, owner)) => { assert(owner.id == 4); let retry = Arc.new(take owner)?; drop(take retry) },
    }
    let Err(.Refused) = Shared.new(Probe { id: 6 }) else { trap() }
    let Err(.Refused) = Arc.new(Probe { id: 7 }) else { trap() }
    let Err(.Refused) = Mutex.new(Probe { id: 8 }) else { trap() }
    let Err((.Refused, original)) = Mutex.new_recover(Probe { id: 9 }) else { trap() }
    assert(original.id == 9)
    let retry = Mutex.new(take original)?
    let guard = retry.lock()
    with value = guard.inspect() { assert(value.id == 9) }
    (take guard).unlock()
    drop(take retry)
    race()
    let Err(.Cancelled) = sleep(Duration.ns(0)) else { assert(false); return }
    let Err(.Cancelled) = sleep_until(Instant.now()) else { assert(false); return }
}
"#;

const PROBE: &str = r#"
static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, usize, usize, usize)>> = std::sync::Mutex::new(Vec::new());

unsafe fn __test_mutex_alloc(layout: Layout) -> *mut u8 {
    static MUTEX_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
    if MUTEX_ATTEMPTS.fetch_add(1, Relaxed) < 2 {
        println!("refused mutex");
        return std::ptr::null_mut();
    }
    unsafe { alloc(layout) }
}

fn __test_alloc(size: usize, align: usize) -> *mut u8 {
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

unsafe fn __test_free(ptr: *mut u8, size: usize, align: usize) {
    let mut live = LIVE.lock().unwrap();
    let index = live.iter().position(|entry| entry.0 == ptr.addr()).expect("duplicate or foreign deallocation");
    let (_, s, a, id) = live.swap_remove(index);
    assert_eq!((s, a), (size, align));
    println!("free {id}");
    unsafe { __vero_dealloc(ptr, size, align); }
}

#[unsafe(no_mangle)]
extern "C" fn __test_observe(id: i64) { println!("drop {id}"); }

#[unsafe(no_mangle)]
extern "C" fn __test_cancel_sleep(_: u64) -> bool { false }

#[unsafe(no_mangle)]
extern "C" fn __test_race() {
    assert!(LIVE.lock().unwrap().is_empty());
    for _ in 0..128 {
        // A stack header isolates the counter protocol: no allocator or
        // Vero scheduler is involved. Each side owns a distinct handle.
        let mut header = RcHeader { strong: AtomicUsize::new(1), weak: AtomicUsize::new(2) };
        let bits = &mut header as *mut RcHeader as usize;
        let start = std::sync::Barrier::new(2);
        let drops = AtomicUsize::new(0);
        let last = |header: *mut RcHeader| {
            if unsafe { __vero_rc_update(header, true, 3) } {
                drops.fetch_add(1, Relaxed);
                unsafe { __vero_rc_update(header, true, 4) }
            } else { false }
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
"#;
