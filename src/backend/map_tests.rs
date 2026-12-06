use super::*;

#[test]
fn native_refusal_preserves_owners_and_drops_entries_once() {
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let input = root.join("main.vro");
    let owners = include_str!("../../tests/fixtures/map_owners.vro");
    fs::write(
        &input,
        format!("{owners}\nfn main() {{ ownership(true) }}\n"),
    )
    .unwrap();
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

    // Route this fixture's allocation calls through a recorder. The real allocator,
    // deallocator, application, and drop glue otherwise run unchanged. Refuse
    // growth once with an overflowing layout, then accept the returned owners on retry.
    let runtime = format!("{}\n{ALLOCATION_PROBE}", include_str!("runtime.rs"));
    let runtime = prepare_runtime(&runtime).unwrap();
    let mlir = mlir::lower(
        &mono,
        &sources,
        mlir::Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    assert!(
        !mlir.contains("llvm.call %"),
        "Map Hash and Equal calls must specialize directly"
    );
    let mlir = mlir
        .replace("__vero_alloc_zeroed", "__test_alloc_zeroed")
        .replace("__vero_dealloc", "__test_dealloc");
    let exe = compile_mlir(&runtime, &mlir, &[], root, false).unwrap();
    let output = Command::new(exe).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let mut frees: Vec<u64> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect();
    frees[..2].sort_unstable();
    assert_eq!(&frees[..2], &[1, 2]);
    // The removed key, returned value, lookup key, old table, and temporary
    // lookup keys are freed at distinct steps. The remaining slot order is unspecified.
    assert_eq!(&frees[2..11], &[4, 5, 6, 3, 19, 20, 21, 22, 23]);
    // `?` destroys the body owner, then resumes and drops the lookup key,
    // then destroys the outer owner. The caller's next lookup is last here.
    assert_eq!(&frees[11..15], &[26, 25, 24, 27]);
    frees.sort_unstable();
    assert_eq!(frees, (1..=27).filter(|&i| i != 17).collect::<Vec<_>>());
}

const ALLOCATION_PROBE: &str = r#"
static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __test_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    let count = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if count == 17 { return __vero_alloc_zeroed(usize::MAX, align); }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    LIVE.lock().unwrap().push((ptr as usize, count, size, align));
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __test_dealloc(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        let mut live = LIVE.lock().unwrap();
        let index = live.iter().position(|entry| entry.0 == ptr as usize).expect("duplicate or foreign deallocation");
        let (_, id, allocated_size, allocated_align) = live.swap_remove(index);
        assert_eq!((size, align), (allocated_size, allocated_align));
        println!("{id}");
    }
    unsafe { __vero_dealloc(ptr, size, align); }
}
"#;
