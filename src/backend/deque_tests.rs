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
    let runtime = qualification();
    let ir = llvm::lower_native_to_llvm_ir(
        &mono,
        &sources,
        Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    let observe = mono
        .checked
        .functions
        .iter()
        .position(|f| f.name == "observe")
        .unwrap();
    let ir = ir
        .replacen(
            "\n\n",
            "\n  declare void @__vero_probe_sync_observe(i64)\n",
            1,
        )
        .replace(
            &format!("call void @vero_fn_{observe}("),
            "call void @__vero_probe_sync_observe(",
        );
    let exe = compile_llvm_ir(&runtime, &ir, root, Some("deque")).unwrap();
    let output = Command::new(exe).output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "refused 1\ndrop 99\ndrop 1\nrefused 3\ndrop 6\nrefused 4\nrefused 5\ndrop 8\nrefused 6\ndrop 9\nfree 2\ndrop 2\ndrop 7\ndrop 5\ndrop 4\ndrop 3\nfree 7\n",
    );
}

const SOURCE: &str = r#"
import std.collections.Deque

struct Item { id: int, text: Text }
fn observe(id: int) { assert(id > 0) }
impl Drop for Item {
    fn drop(mut self) {
        assert(self.text.str() == "kept")
        observe(self.id)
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
