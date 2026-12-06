use super::*;

#[test]
fn native_arena_and_list_cleanup_ledger() {
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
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
    let hook = mono
        .checked
        .functions
        .iter()
        .position(|f| f.name == "record_drop")
        .unwrap();
    let runtime = prepare_runtime(&format!("{}\n{PROBE}", include_str!("runtime.rs"))).unwrap();
    let mlir = mlir::lower(
        &mono,
        &sources,
        mlir::Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    // Interpose only the test's observer and the runtime ABI. Vero's checked
    // code, flags, and payload/element drop glue run unchanged.
    let mlir = mlir
        .replacen('\n', "\n  llvm.func @__test_record_drop(i64)\n", 1)
        .replace(
            &format!("llvm.call @vero_fn_{hook}("),
            "llvm.call @__test_record_drop(",
        )
        .replace("__vero_arena_reset", "__test_arena_reset")
        .replace("__vero_arena_free", "__test_arena_free")
        .replace("__vero_alloc_zeroed", "__test_alloc_zeroed")
        .replace("__vero_dealloc", "__test_dealloc");
    let exe = compile_mlir(&runtime, &mlir, &[], root, false).unwrap();
    let output = Command::new(exe).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let trace = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        trace.lines().collect::<Vec<_>>(),
        [
            "drop 3",
            "drop 2",
            "drop 1",
            "arena free",
            "drop 3",
            "drop 2",
            "drop 1",
            "arena reset",
            "arena free",
            "refused",
            "buffer 1 freed",
            "drop 6",
            "drop 1",
            "drop 2",
            "drop 7",
            "drop 5",
            "drop 4",
            "drop 3",
            "buffer 3 freed",
            "drop 9",
            "drop 8",
            "buffer 4 freed",
            "drop 10",
            "buffer 5 freed",
            "drop 11",
            "buffer 6 freed",
        ]
    );
}

const SOURCE: &str = r#"
struct Tracked { id: int }
fn record_drop(id: int) { assert(id > 0) }
impl Drop for Tracked { fn drop(mut self) { record_drop(self.id) } }

fn exercise_arena(explicit: bool) {
    var arena = Arena.new(16)
    let a = arena.alloc(Tracked { id: 1 })
    let a_moved = take a
    let b = arena.alloc(Tracked { id: 2 })
    match arena.try_alloc(Tracked { id: 3 }) {
        Ok(_) => assert(false),
        Err((.Refused, c)) => { assert(c.id == 3); drop(take c) },
    }
    assert(a_moved.id == 1 and b.id == 2)
    if explicit {
        drop(take b)
        drop(take a_moved)
        arena.reset()
    }
}

fn buffer() {
    var xs = List[Tracked].new()
    for id in 1..5 { xs.push(Tracked { id: id }) }
    xs.try_push(Tracked { id: 5 }) catch (.Refused, owner) => {
        assert(owner.id == 5 and xs.len() == 4 and xs[3].id == 4)
        xs.push(take owner)
    }
    assert(xs.len() == 5)
    xs.push(Tracked { id: 6 })
    let Some(popped) = xs.pop() else { assert(false); return }
    assert(popped.id == 6)
    drop(take popped)
    xs.push(Tracked { id: 7 })
    for item in take xs { if item.id == 2 { break } }
}

fn singleton(id: int) -> List[Tracked] {
    var xs = List[Tracked].new()
    xs.push(Tracked { id: id })
    xs
}

fn main() {
    exercise_arena(false)
    exercise_arena(true)
    buffer()
    {
        var xs = List[Tracked].new()
        xs.push(Tracked { id: 8 })
        xs.push(Tracked { id: 9 })
    }
    assert(singleton(10).len() == 1)
    for item in singleton(11) { assert(item.id == 11) }
}
"#;

const PROBE: &str = r#"
static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
extern "C" fn __test_record_drop(id: i64) { println!("drop {id}"); }

#[unsafe(no_mangle)]
unsafe extern "C" fn __test_arena_reset(ptr: *mut ArenaHeader) {
    println!("arena reset");
    unsafe { __vero_arena_reset(ptr); }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __test_arena_free(ptr: *mut ArenaHeader) {
    println!("arena free");
    unsafe { __vero_arena_free(ptr); }
}

#[unsafe(no_mangle)]
extern "C" fn __test_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    let id = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if id == 2 {
        println!("refused");
        return std::ptr::null_mut();
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr.addr(), id, size, align));
    ptr
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __test_dealloc(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let index = live.iter().position(|entry| entry.0 == ptr.addr()).expect("duplicate or foreign deallocation");
        let (_, id, allocated_size, allocated_align) = live.swap_remove(index);
        assert_eq!((size, align), (allocated_size, allocated_align));
        println!("buffer {id} freed");
    }
    unsafe { __vero_dealloc(ptr, size, align); }
}
"#;
