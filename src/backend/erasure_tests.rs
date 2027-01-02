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
    let runtime = qualification();
    let ir = llvm::lower_native_to_llvm_ir(
        &native,
        &sources,
        Entry::Executable(native.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    assert!(ir.contains(" = internal constant ["));
    assert!(ir.contains("{ ptr, ptr }"));
    assert!(
        ir.lines()
            .any(|line| line.contains("call ") && line.contains(" %") && !line.contains('@'))
    );
    assert!(!ir.contains("call ptr @__vero_alloc("));
    // Replace allocator calls and the trace observer, not the compiled destructor
    // or its owner flags. The first two allocations refuse; every free is checked.
    let ir = ir
        .replacen(
            "\n\n",
            "\n  declare void @__vero_probe_erasure_record(i64)\n",
            1,
        )
        .replace(
            &format!("call void @vero_fn_{hook}("),
            "call void @__vero_probe_erasure_record(",
        );
    let exe = compile_llvm_ir(&runtime, &ir, root, Some("erasure")).unwrap();
    let out = Command::new(&exe).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "event 21\nevent 22\nevent 23\nrefused\nevent 10\nrefused\nevent 2\nevent 11\nalloc\nrefused\nevent 5\nevent 12\nevent 1\nfree\nalloc\nevent 3\nfree\nevent 4\nevent 4\n"
    );
}

const SOURCE: &str = r#"
trait Tag { fn tag(self) -> int }
struct Tracked { id: int }
struct Empty {}
fn record(id: int) { assert(id > 0) }
impl TryClone for Tracked {
    type Error = AllocationError
    fn try_clone(self) -> Self ! AllocationError { return Tracked { id: self.id + 4 } }
}
impl Drop for Tracked { fn drop(mut self) { record(self.id) } }
impl Drop for Empty { fn drop(mut self) { record(4) } }
impl Tag for Tracked { fn tag(self) { return self.id } }
impl Tag for Empty { fn tag(self) { return 42 } }

fn capped(limit: int) -> (pure (int) -> int) + Send {
    return own |x| if x > limit { limit } else { x }
}
pure fn sum(score: pure (int) -> int) -> int { return score(3) + score(9) }

trait Gate { fn ask(self, permit: once () -> int ! int) -> int ! int }
impl Gate for bool {
    fn ask(self, permit) {
        if not self { fail 0 }
        return forward(take permit)?
    }
}
fn forward(permit: once () -> int ! int) -> int ! int { return permit()? }
fn spend(take token: Tracked) -> int ! int {
    if token.id == 22 { fail 22 }
    return token.id
}
fn submit(gate: dyn Gate, id: int) -> int ! int {
    let token = Tracked { id: id }
    return gate.ask(once || spend(take token))?
}
fn main() {
    let Err(0) = submit(false, 21) else { trap() }
    let Err(22) = submit(true, 22) else { trap() }
    let Ok(23) = submit(true, 23) else { trap() }
    let rule = capped(7)
    assert(sum(rule) == 10)
    drop(take rule)
    let Err((.Refused, owner)) = Box.new_recover(Tracked { id: 1 }) else { assert(false); return }
    record(10)
    assert(owner.id == 1)
    let Err(.Refused) = Box.new(Tracked { id: 2 }) else { trap() }
    record(11)
    let thin = Box.new(take owner)?
    let Err(.Storage(.Refused)) = thin.try_clone() else { trap() }
    record(12)
    assert(thin.id == 1)
    drop(take thin)
    let fat: Box[dyn Tag] = Box.new(Tracked { id: 3 })?
    assert(fat.tag() == 3)
    drop(take fat)
    let Ok(empty) = Box.new_recover(Empty {}) else { assert(false); return }
    drop(take empty)
    let erased: Box[dyn Tag] = Box.new(Empty {})?
    assert(erased.tag() == 42)
}
"#;
