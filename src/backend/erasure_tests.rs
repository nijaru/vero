use super::*;

#[test]
fn direct_scorer_and_zst_skip_allocation_and_box_refusal_preserves_its_owner() {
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
    let native = crate::lower::specialize(&checked).unwrap();
    let hook = native
        .checked
        .functions
        .iter()
        .position(|f| f.name == "record")
        .unwrap();
    let runtime = prepare_runtime(&format!("{}\n{PROBE}", include_str!("runtime.rs"))).unwrap();
    let ir = mlir::lower(
        &native,
        &sources,
        mlir::Entry::Executable(native.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    assert!(ir.contains("llvm.mlir.global internal constant @vero_vtable_"));
    assert!(ir.contains("!llvm.struct<(ptr, ptr)>"));
    assert!(ir.contains("llvm.call %"));
    assert!(!ir.contains("llvm.call @__vero_alloc("));
    // Replace allocator calls and the trace observer, not the compiled destructor
    // or its owner flags. The first allocation refuses; every free is checked.
    let ir = ir
        .replacen('\n', "\n  llvm.func @__probe_record(i64)\n", 1)
        .replace(
            &format!("llvm.call @vero_fn_{hook}("),
            "llvm.call @__probe_record(",
        )
        .replace("__vero_alloc_zeroed", "__probe_alloc")
        .replace("__vero_dealloc", "__probe_free");
    let exe = compile_mlir(&runtime, &ir, &[], root, false).unwrap();
    let out = Command::new(&exe).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "refused\nevent 10\nevent 1\nalloc\nevent 2\nfree\nalloc\nevent 3\nfree\nevent 4\nevent 4\n"
    );

    let trap = Command::new(exe)
        .env("BOX_TEST_REFUSE_ALL", "1")
        .output()
        .unwrap();
    assert!(!trap.status.success(), "{trap:?}");
    assert!(
        String::from_utf8_lossy(&trap.stderr).contains("Box allocation refused"),
        "{trap:?}"
    );
}

const SOURCE: &str = r#"
trait Tag { fn tag(self) -> int }
struct Tracked { id: int }
struct Empty {}
fn record(id: int) { assert(id > 0) }
impl Drop for Tracked { fn drop(mut self) { record(self.id) } }
impl Drop for Empty { fn drop(mut self) { record(4) } }
impl Tag for Tracked { fn tag(self) { self.id } }
impl Tag for Empty { fn tag(self) { 42 } }

fn capped(limit: int) -> (pure (int) -> int) + Send {
    own |x| if x > limit { limit } else { x }
}
pure fn sum(score: pure (int) -> int) -> int { score(3) + score(9) }

fn main() {
    let rule = capped(7)
    assert(sum(rule) == 10)
    drop(take rule)
    let Err((.Refused, owner)) = Box.try_new(Tracked { id: 1 }) else { assert(false); return }
    record(10)
    assert(owner.id == 1)
    drop(take owner)
    let Ok(thin) = Box.try_new(Tracked { id: 2 }) else {
        let _ = Box.new(Tracked { id: 9 })
        assert(false)
        return
    }
    drop(take thin)
    let fat: Box[dyn Tag] = Box.new(Tracked { id: 3 })
    assert(fat.tag() == 3)
    drop(take fat)
    let Ok(empty) = Box.try_new(Empty {}) else { assert(false); return }
    drop(take empty)
    let empty: Box[dyn Tag] = Box.new(Empty {})
    assert(empty.tag() == 42)
}
"#;

const PROBE: &str = r#"
static ATTEMPTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LIVE: std::sync::Mutex<Option<(usize, usize, usize)>> = std::sync::Mutex::new(None);

#[unsafe(no_mangle)]
extern "C" fn __probe_record(id: i64) { println!("event {id}"); }

#[unsafe(no_mangle)]
extern "C" fn __probe_alloc(size: usize, align: usize) -> *mut u8 {
    assert_ne!(size, 0);
    if ATTEMPTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0
        || std::env::var_os("BOX_TEST_REFUSE_ALL").is_some()
    {
        println!("refused");
        return std::ptr::null_mut();
    }
    let ptr = __vero_alloc_zeroed(size, align);
    assert!(!ptr.is_null());
    assert!(LIVE.lock().unwrap().replace((ptr.addr(), size, align)).is_none());
    println!("alloc");
    ptr
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __probe_free(ptr: *mut u8, size: usize, align: usize) {
    assert!(!ptr.is_null());
    assert_eq!(LIVE.lock().unwrap().take(), Some((ptr.addr(), size, align)));
    println!("free");
    unsafe { __vero_dealloc(ptr, size, align); }
}
"#;
