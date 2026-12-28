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
    // Refuse the headers for the environment value, temporary path and owned rendering.
    // The real builder and checked propagation must leave the source usable.
    let text = include_str!("runtime_text.rs").replace(
        "unsafe { alloc(layout) }",
        "if crate::TEXT_ATTEMPTS.fetch_add(1, Ordering::Relaxed) < 3 { ptr::null_mut() } else { unsafe { alloc(layout) } }",
    );
    let source = include_str!("runtime.rs").replace(
        "mod runtime_text;",
        &format!("mod runtime_text {{ {text} }}"),
    );
    let source = source.replace(
        "__vero_alloc(layout.size(), layout.align()).cast::<ArenaHeader>()",
        "if REFUSE_REGION.swap(false, Relaxed) { std::ptr::null_mut() } else { __vero_alloc(layout.size(), layout.align()).cast::<ArenaHeader>() }",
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
    let output = Command::new(exe)
        .env("VERO_LEDGER", "retry")
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let trace = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        trace.lines().collect::<Vec<_>>(),
        [
            "reading: retry 猫",
            "drop 4",
            "handled",
            "drop 3",
            "drop 2",
            "drop 1",
            "arena free",
            "drop 4",
            "handled",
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
            "refused",
            "buffer 7 freed",
            "refused",
            "buffer 12 freed",
            "refused",
            "buffer 13 freed",
            "buffer 15 freed",
            "refused",
            "drop 17",
            "refused",
            "drop 19",
            "refused",
            "drop 20",
            "refused",
            "drop 21",
            "drop 18",
            "buffer 17 freed",
            "buffer 8 freed",
            "drop 16",
            "drop 15",
            "drop 14",
            "drop 13",
            "drop 12",
            "buffer 10 freed",
        ]
    );
}

const SOURCE: &str = r#"
import std.env
import std.buffer.Writer
import std.io.Write
struct Tracked { id: int }
fn record_drop(id: int) { assert(id > 0) }
impl Drop for Tracked { fn drop(mut self) { record_drop(self.id) } }
impl Write for Tracked {
    type Error = int
    fn write_all(mut self, input: [u8]) -> ! int { assert(false) }
}

fn exercise_arena(explicit: bool) -> ! AllocationError {
    var arena = Arena.new(16)?
    let a = arena.alloc(Tracked { id: 1 })?
    let a_moved = take a
    let b = arena.alloc(Tracked { id: 2 })?
    let Err(.Refused) = arena.alloc(Tracked { id: 4 }) else { trap() }
    print("handled") catch _ => trap()
    match arena.alloc_recover(Tracked { id: 3 }) {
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

fn append[T](mut xs: List[T], take item: T) -> void ! (AllocationError, T) {
    xs.push_recover(take item)?
}

fn buffer() {
    var xs = List.[Tracked].new()
    for id in 1..5 { xs.push(Tracked { id: id }) catch _ => assert(false) }
    append(mut xs, Tracked { id: 5 }) catch (.Refused, owner) => {
        assert(owner.id == 5 and xs.len() == 4 and xs[3].id == 4)
        xs.push(take owner) catch _ => assert(false)
    }
    assert(xs.len() == 5)
    xs.push(Tracked { id: 6 }) catch _ => assert(false)
    let Some(popped) = xs.pop() else { assert(false); return }
    assert(popped.id == 6)
    drop(take popped)
    xs.push(Tracked { id: 7 }) catch _ => assert(false)
    for item in take xs { if item.id == 2 { break } }
}

fn singleton(id: int) -> List[Tracked] {
    var xs = List.[Tracked].new()
    xs.push(Tracked { id: id }) catch _ => assert(false)
    return xs
}

fn main() {
    let Err(.Allocation) = env.get_var("VERO_LEDGER") else { trap() }
    let Err(.Allocation) = env.temp_dir() else { trap() }
    let input = "retry 猫"
    # Streaming interpolation must leave the next text refusal pending.
    let line = f"reading: {input}"
    print(line)?
    let Err(.Refused) = text(f"reading: {input}") else { assert(false); return }
    let Ok(saved) = text(input) else { assert(false); return }
    assert(saved.str() == input)
    let Some(value) = env.get_var("VERO_LEDGER")? else { trap() }
    assert(value.str() == "retry")
    let temporary = env.temp_dir()?
    assert(temporary.str().len() > 0)
    let Err(.Refused) = Arena.new(16) else { trap() }
    exercise_arena(false)?
    exercise_arena(true)?
    buffer()
    {
        var xs = List.[Tracked].new()
        xs.push(Tracked { id: 8 }) catch _ => assert(false)
        xs.push(Tracked { id: 9 }) catch _ => assert(false)
    }
    assert(singleton(10).len() == 1)
    for item in singleton(11) { assert(item.id == 11) }

    var a = List.[Tracked].new()
    for i in 0..4 { a.push(Tracked { id: 16 - i }) catch _ => assert(false) }
    var b = singleton(12)
    let cap_a = a.capacity()
    let cap_b = b.capacity()
    let Err(.Refused) = a.append(mut b) else { assert(false); return }
    assert(a.capacity() == cap_a and b.capacity() == cap_b)
    assert(a.len() == 4 and b.len() == 1 and b[0].id == 12)
    for i in 0..4 { assert(a[i].id == 16 - i) }
    let Ok(()) = a.append(mut b) else { assert(false); return }
    assert(a.len() == 5 and b.len() == 0)
    let Err(.Refused) = a.sort(by: |x, y| { assert(false); return Order.cmp(x.id, y.id) }) else {
        assert(false)
        return
    }
    for i in 0..5 { assert(a[i].id == 16 - i) }
    let Ok(()) = a.sort(by: |x, y| Order.cmp(x.id, y.id)) else { assert(false); return }
    for i in 0..5 { assert(a[i].id == 12 + i) }
    a.reverse()
    a.sort_unstable(by: |x, y| Order.cmp(x.id, y.id))
    for i in 0..5 { assert(a[i].id == 12 + i) }

    {
        var bytes = Bytes.with_capacity(2)?
        bytes.extend_reserved(b"AB")
        let suffix = b"CDE"
        let Err(.Refused) = bytes.extend(suffix) else { assert(false); return }
        assert(bytes[..] == b"AB" and suffix == b"CDE")
        let Ok(()) = bytes.extend(suffix) else { assert(false); return }
        assert(bytes[..] == b"ABCDE")
    }
    let Err((.Refused, writer)) = Writer.new_recover(Tracked { id: 17 }, 8) else {
        assert(false)
        return
    }
    assert(writer.id == 17)
    drop(take writer)

    var prefix = List.[Tracked].with_capacity(1)?
    prefix.push(Tracked { id: 18 })?
    let Err(.Refused) = prefix.push(Tracked { id: 19 }) else { assert(false); return }
    let Err(.Refused) = prefix.insert(0, Tracked { id: 20 }) else { assert(false); return }
    assert(prefix.len() == 1 and prefix[0].id == 18 and prefix.capacity() == 1)
    let Err(.Refused) = Writer.new(Tracked { id: 21 }, 8) else { assert(false); return }
}
"#;

const PROBE: &str = r#"
static REFUSE_REGION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static TEXT_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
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
