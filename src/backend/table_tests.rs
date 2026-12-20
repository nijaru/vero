use super::*;

fn emit(root: &Path, source: &str, runtime: &Runtime) -> String {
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
    let mono = crate::lower::specialize(&checked).unwrap();
    mlir::lower(
        &mono,
        &sources,
        mlir::Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap()
}

#[test]
fn second_column_refusal_rolls_back_and_retries_with_original_owners() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let runtime =
        prepare_runtime(&format!("{}\n{ALLOCATIONS}", include_str!("runtime.rs"))).unwrap();
    let mlir = emit(root, OWNERS, &runtime)
        .replace("__vero_alloc_zeroed", "__probe_alloc")
        .replace("__vero_dealloc", "__probe_free");
    let exe = compile_mlir(&runtime, &mlir, &[], root, false).unwrap();
    let output = Command::new(exe).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let output = std::str::from_utf8(&output.stdout).unwrap();
    let events = output.lines().collect::<Vec<_>>();
    // IDs 1, 2, 5 and 6 are marker owners. IDs 3 and 4 are the initial
    // columns; 7 is rolled back immediately. Only the retry releases the old
    // columns, with the original capacity/layout, before the final drop ledger.
    assert_eq!(
        &events[..19],
        &[
            "alloc 1", "alloc 2", "alloc 3", "alloc 4", "alloc 5", "alloc 6", "alloc 7",
            "refuse 8", "free 7", "alloc 9", "alloc 10", "free 3", "free 4", "free 6", "free 5",
            "free 2", "free 1", "free 9", "free 10",
        ]
    );
    // Removing the second row transfers its owners (15, 16). The last row
    // takes its index, so row (19, 20) must be destroyed before (23, 24).
    assert_eq!(
        &events[19..],
        &[
            "alloc 11",
            "alloc 12",
            "alloc 13",
            "alloc 14",
            "alloc 15",
            "alloc 16",
            "alloc 17",
            "alloc 18",
            "free 13",
            "free 14",
            "alloc 19",
            "alloc 20",
            "alloc 21",
            "alloc 22",
            "free 17",
            "free 18",
            "alloc 23",
            "alloc 24",
            "free 16",
            "free 15",
            "free 20",
            "free 19",
            "free 24",
            "free 23",
            "free 12",
            "free 11",
            "free 21",
            "free 22",
            // Ordinary refusal releases the staged column and both rejected fields.
            "alloc 25",
            "alloc 26",
            "alloc 27",
            "refuse 28",
            "free 27",
            "free 26",
            "free 25",
        ]
    );
}

#[test]
fn zero_width_columns_do_not_request_heap_storage() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let runtime = prepare_runtime(include_str!("runtime.rs")).unwrap();
    let mlir = emit(
        dir.path(),
        r#"
        struct Unit {}
        impl Drop for Unit { fn drop(mut self) {} }
        struct Row { one: Unit }
        fn main() {
            var table = Table[Row].new()
            table.push(Row { one: Unit {} })?
            table.push(Row { one: Unit {} })?
            let (one, two) = table.span().split_at(1)
            assert(one.one.len() == 1 and two.one.len() == 1)
            let out = table.swap_remove(0)
            assert(table.len() == 1)
            drop(take out)
        }
        "#,
        &runtime,
    );
    assert!(!mlir.contains("__vero_alloc_zeroed"));
    assert!(!mlir.contains("llvm.call @__vero_dealloc"));
    let exe = compile_mlir(&runtime, &mlir, &[], dir.path(), false).unwrap();
    let output = Command::new(exe).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
}

const OWNERS: &str = r#"
struct Marker { id: int, owner: Map[int, int] }
impl Drop for Marker {
    fn drop(mut self) {
        assert(self.owner.get(0) == Some(self.id))
    }
}
fn marker(id: int) -> Marker {
    var owner = Map[int, int].new()
    owner.insert(0, id)
    Marker { id, owner: take owner }
}
struct Row { first: Marker, last: Marker }
fn row(id: int) -> Row { Row { first: marker(id), last: marker(id + 1) } }
fn verify(marker: Marker, id: int) {
    assert(marker.id == id and marker.owner.get(0) == Some(id))
}
fn refusal() -> ! AllocationError {
    var t = Table[Row].new()
    t.push(row(11))?
    var refused = false
    t.push_recover(row(21)) catch (error, pending) => {
        assert(error == AllocationError.Refused)
        assert(t.len() == 1)
        verify(t.first[0], 11)
        verify(t.last[0], 12)
        verify(pending.first, 21)
        verify(pending.last, 22)
        t.push_recover(take pending) catch _ => { assert(false) }
        refused = true
    }
    assert(refused and t.len() == 2)
    verify(t.first[0], 11)
    verify(t.last[0], 12)
    verify(t.first[1], 21)
    verify(t.last[1], 22)
}
fn swap_order() -> ! AllocationError {
    var t = Table[Row].new()
    t.push(row(31))?
    t.push(row(41))?
    t.push(row(51))?
    t.push(row(61))?
    let removed = t.swap_remove(1)
    verify(removed.first, 41)
    verify(removed.last, 42)
    drop(take removed)
    assert(t.len() == 3)
    verify(t.first[1], 61)
}
fn main() {
    refusal()?
    swap_order()?
    var table = Table[Row].new()
    let Err(.Refused) = table.push(row(71)) else { assert(false); return }
    assert(table.is_empty() and table.capacity() == 0)
}
"#;

const ALLOCATIONS: &str = r#"
static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __probe_alloc(size: usize, align: usize) -> *mut u8 {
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
pub unsafe extern "C" fn __probe_free(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let index = live.iter().position(|e| e.0 == ptr as usize).expect("duplicate or foreign free");
        let (_, id, original_size, original_align) = live.swap_remove(index);
        assert_eq!((size, align), (original_size, original_align));
        println!("free {id}");
    }
    unsafe { __vero_dealloc(ptr, size, align); }
}
"#;
