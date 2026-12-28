use super::*;

#[test]
fn native_deque_refusal_preserves_wrapped_storage_and_item() {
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
    let runtime = prepare_runtime(&format!("{}\n{PROBE}", include_str!("runtime.rs"))).unwrap();
    let mlir = mlir::lower(
        &mono,
        &sources,
        mlir::Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap()
    .replace("__vero_alloc_zeroed", "__test_alloc_zeroed")
    .replace("__vero_dealloc", "__test_dealloc");
    let exe = compile_mlir(&runtime, &mlir, &[], root, false).unwrap();
    let output = Command::new(exe).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "refused 1\n99,1,refused 3\n6,refused 4\nrefused 5\n8,refused 6\n9,free 2\n2,7,5,4,3,free 7\n",
    );
}

const SOURCE: &str = r#"
import std.collections.Deque

struct Item { id: int, text: Text }
impl Drop for Item {
    fn drop(mut self) {
        assert(self.text.str() == "kept")
        print(self.id, end: ",") catch _ => assert(false)
    }
}
fn make(id: int) -> Item { return Item { id: id, text: text("kept") catch _ => trap() } }
fn check(q: Deque[Item]) {
    assert(q.len() == 4)
    var n = 2
    for item in q { assert(item.id == n and item.text.str() == "kept"); n += 1 }
    assert(n == 6)
}
fn main() {
    var q = Deque.[Item].new()
    let Err((.Refused, first)) = q.push_front_recover(make(99)) else { assert(false); return }
    assert(q.is_empty() and first.id == 99)
    drop(take first)
    for n in 1..5 { q.push_back(make(n))? }
    let Some(popped) = q.pop_front() else { assert(false); return }
    assert(popped.id == 1)
    drop(take popped)
    q.push_back(make(5))?
    check(q)
    let Err((.Refused, front)) = q.push_front_recover(make(6)) else { assert(false); return }
    check(q)
    assert(front.id == 6)
    drop(take front)
    let Err((.Refused, back)) = q.push_back_recover(make(7)) else { assert(false); return }
    check(q)
    assert(back.id == 7)
    let Err(.Refused) = q.push_front(make(8)) else { assert(false); return }
    let Err(.Refused) = q.push_back(make(9)) else { assert(false); return }
    check(q)
    q.push_back(take back)?
    assert(q.len() == 5)
    for item in take q { assert(item.id == 2); break }
}
"#;

const PROBE: &str = r#"
static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
extern "C" fn __test_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    let id = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if matches!(id, 1 | 3 | 4 | 5 | 6) {
        println!("refused {id}");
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
        let pos = live.iter().position(|entry| entry.0 == ptr.addr()).expect("duplicate or foreign free");
        let (_, id, bytes, alignment) = live.swap_remove(pos);
        assert_eq!((size, align), (bytes, alignment));
        println!("free {id}");
    }
    unsafe { __vero_dealloc(ptr, size, align); }
}
"#;
