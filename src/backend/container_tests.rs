use super::*;

fn lower_fixture(root: &Path, source: &str, runtime: &Sysroot) -> (String, Option<usize>) {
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
    let hook = mono
        .checked
        .functions
        .iter()
        .position(|f| f.name == "record_drop");
    let ir = llvm::lower_native_to_llvm_ir(
        &mono,
        &sources,
        Entry::Executable(mono.checked.entry.unwrap()),
        runtime.triple(),
        runtime.data_layout(),
    )
    .unwrap();
    (ir, hook)
}

#[test]
fn refused_pushes_return_views_independent_of_the_receiver() {
    let source = r#"
import std.collections.Deque
fn main() {
    let backing = text("pending")?
    var xs = List.[Str].new()
    let Err((.Refused, item)) = xs.push_recover(backing.str()) else { trap() }
    assert(xs.is_empty())
    drop(take xs)
    var q = Deque.[Str].new()
    let Err((.Refused, first)) = q.push_front_recover(item) else { trap() }
    let Err((.Refused, last)) = q.push_back_recover(backing.str()) else { trap() }
    assert(q.is_empty())
    drop(take q)
    assert(first == "pending" and last == "pending")
    print("recovered")?
}
"#;
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let runtime = qualification();
    let (ir, _) = lower_fixture(dir.path(), source, &runtime);
    let exe = compile_llvm_ir(&runtime, &ir, dir.path(), Some("map")).unwrap();
    let output = Command::new(exe)
        .env("VERO_REFUSE_ALLOC", "1,2,3")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"recovered\n");
}

#[test]
fn native_arena_and_list_cleanup_ledger() {
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let runtime = qualification();
    let (ir, hook) = lower_fixture(root, SOURCE, &runtime);
    let hook = hook.unwrap();
    // Interpose only the test's observer and the runtime ABI. Vero's checked
    // code, flags, and payload/element drop glue run unchanged.
    let ir = ir
        .replacen(
            "\n\n",
            "\n  declare void @__vero_probe_container_record_drop(i64)\n",
            1,
        )
        .replace(
            &format!("call void @vero_fn_{hook}("),
            "call void @__vero_probe_container_record_drop(",
        )
        .replace("__vero_arena_reset", "__vero_probe_container_arena_reset")
        .replace("__vero_arena_free", "__vero_probe_container_arena_free");
    let exe = compile_llvm_ir(&runtime, &ir, root, Some("container")).unwrap();
    let output = Command::new(exe)
        .env("VERO_LEDGER", "retry")
        .env("VERO_LEDGER_FAULTS", "1,2,3")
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
