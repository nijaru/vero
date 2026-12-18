use super::*;
use crate::checked::{PoolKind, Type};

#[test]
fn token_layout_does_not_depend_on_its_parameter() {
    let program = CheckedProgram::default();
    let tag = Type::pool(PoolKind::Id, Type::Param(0));
    let layout = layout::of(&program, &tag);
    assert_eq!(
        (layout.ir.as_str(), layout.size, layout.align),
        ("i32", 4, 4)
    );
}

fn check_fixture(root: &Path, source: &str) -> (CheckedProgram, SourceMap) {
    let input = root.join("main.vro");
    fs::write(&input, source).unwrap();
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
    (checked, sources)
}

#[test]
fn empty_pool_mlir_does_not_declare_an_allocator() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let (checked, sources) = check_fixture(
        dir.path(),
        "fn main() { let p = Pool[int].new(); drop(take p) }",
    );
    let mlir = emit_mlir(&checked, &sources).unwrap();
    assert!(mlir.contains("llvm.call @__vero_pool_next_id"));
    assert!(!mlir.contains("__vero_alloc_zeroed"));
}

#[test]
fn pool_allocation_refusal_and_drop_preserve_exact_owners() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let (checked, sources) = check_fixture(root, OWNERS);
    let mono = crate::lower::specialize(&checked).unwrap();
    let runtime = prepare_runtime(&format!(
        "{}\n{ALLOCATION_PROBE}",
        include_str!("runtime.rs")
    ))
    .unwrap();
    let mlir = mlir::lower(
        &mono,
        &sources,
        mlir::Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    // Swap only the allocator boundary; slot growth and payload drop still
    // execute the real generated code, and the wrappers use the real allocator.
    let mlir = mlir
        .replace("__vero_alloc_zeroed", "__test_alloc_zeroed")
        .replace("__vero_dealloc", "__test_dealloc");
    let exe = compile_mlir(&runtime, &mlir, &[], root, false).unwrap();
    let out = Command::new(exe).output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let frees: Vec<usize> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect();
    // Old pool storage on successful retry, then the removed owner from the
    // explicit drop, then all still occupied owners and the new storage.
    assert_eq!(&frees[..2], &[2, 1]);
    assert_eq!(frees.last(), Some(&12));
    let mut payload_frees = frees[2..frees.len() - 1].to_vec();
    payload_frees.sort_unstable();
    assert_eq!(payload_frees, (3..=10).collect::<Vec<_>>());
}

const OWNERS: &str = r#"
struct Owner { n: int, stamp: Map[int, int] }
impl Drop for Owner {
    fn drop(mut self) {
        assert(self.stamp.get_copy(0) == Some(self.n))
        self.stamp = Map.new()
    }
}
fn owner(n: int) -> Owner {
    var marker = Map[int, int].new()
    marker.insert(0, n)
    Owner { n: n, stamp: take marker }
}
fn offer(mut pool: Pool[Owner], n: int) -> Id[Owner] ! PoolError {
    pool.try_insert(owner(n)) catch (err, _) => fail err
}
fn main() -> ! PoolError {
    var pool = Pool[Owner].new()
    let keep = offer(mut pool, 0)?
    for i in 1..8 { let _ = offer(mut pool, i)? }
    let pending = owner(8)
    var caught = false
    let added = pool.try_insert(take pending) catch (err, returned) => {
        assert(err == PoolError.Allocation)
        assert(returned.n == 8 and returned.stamp.get_copy(0) == Some(8))
        if let v = pool.inspect(keep) { assert(v.stamp.get_copy(0) == Some(0)) }
        else { assert(false) }
        caught = true
        pool.try_insert(take returned) catch (err, _) => fail err
    }
    assert(caught)
    if let v = pool.inspect(added) { assert(v.n == 8) } else { assert(false) }
    let Some(retained) = pool.remove(keep) else { assert(false); return }
    assert(retained.stamp.get_copy(0) == Some(0))
    drop(take retained)
}
"#;

const ALLOCATION_PROBE: &str = r#"
static ATTEMPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, usize, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __test_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    let n = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n == 11 { return __vero_alloc_zeroed(usize::MAX, align); }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr as usize, n, size, align));
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __test_dealloc(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let i = live.iter().position(|entry| entry.0 == ptr as usize).expect("duplicate or foreign free");
        let (_, n, original_size, original_align) = live.swap_remove(i);
        assert_eq!((size, align), (original_size, original_align));
        println!("{n}");
    }
    unsafe { __vero_dealloc(ptr, size, align); }
}
"#;
