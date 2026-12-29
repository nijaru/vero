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
    let runtime = qualification();
    let ir = llvm::lower_native_to_llvm_ir(
        &mono,
        &sources,
        Entry::Executable(mono.checked.entry.unwrap()),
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
    let ir = ir
        .replacen(
            "\n\n",
            "\n  declare void @__vero_probe_sync_observe(i64)\n  declare void @__vero_probe_sync_race()\n  declare i1 @__vero_probe_sync_cancel_sleep(i64)\n",
            1,
        )
        .replace(
            &format!("call void @vero_fn_{observer}("),
            "call void @__vero_probe_sync_observe(",
        )
        .replace(
            &format!("call void @vero_fn_{race}("),
            "call void @__vero_probe_sync_race(",
        )
        .replace("call i1 @__vero_sleep_ns(", "call i1 @__vero_probe_sync_cancel_sleep(")
        .replace("call i1 @__vero_sleep_until_ns(", "call i1 @__vero_probe_sync_cancel_sleep(");
    let bin = compile_llvm_ir(&runtime, &ir, root, None).unwrap();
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
