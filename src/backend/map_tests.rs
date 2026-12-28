use super::*;

fn allocation_ledger(source: &str, refuse: &[u64]) -> Vec<u64> {
    run_ledger(source, refuse, include_str!("runtime.rs"))
}

fn run_ledger(source: &str, refuse: &[u64], runtime: &str) -> Vec<u64> {
    package_ledger(source, refuse, runtime, &[])
}

fn package_ledger(
    source: &str,
    refuse: &[u64],
    runtime: &str,
    modules: &[(&str, &str)],
) -> Vec<u64> {
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'ledger'\nentry = 'src'\n",
    )
    .unwrap();
    let src = root.join("src");
    fs::create_dir(&src).unwrap();
    for (name, body) in modules {
        fs::create_dir(src.join(name)).unwrap();
        fs::write(src.join(name).join("lib.vro"), body).unwrap();
    }
    let input = src.join("main.vro");
    fs::write(&input, source).unwrap();
    let graph = crate::pkg::load(
        root,
        None,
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
    // deallocator, application, and drop glue otherwise run unchanged.
    let runtime = format!("{runtime}\nconst REFUSE: &[u64] = &{refuse:?};\n{ALLOCATION_PROBE}");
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
        "ledger workloads must specialize directly"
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
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect()
}

#[test]
fn refused_construction_drops_the_prefix_and_skips_later_arguments() {
    let source = r#"
struct Item { id: int }
impl Drop for Item { fn drop(mut self) { print(self.id) catch _ => trap() } }
fn item(id: int) -> Item { return Item { id } }
fn later() -> int { trap() }
fn main() {
    let Err(.Refused) = List.of(item(11), item(12), item(13), item(14), item(15), item(later())) else { trap() }
    print(20)?
    let Err(.Refused) = Map.of((1, item(21)), (2, item(later()))) else { trap() }
    let Err(.Refused) = Set.of(1, later()) else { trap() }
    let input = [31, 32]
    let Err(.Refused) = List.from(input) else { trap() }
    let copy = List.from(input)?
    let Err(.Storage(.Refused)) = copy.try_clone() else { trap() }
    assert(copy[0] == 31 and copy[1] == 32)
    let Err(.Refused) = List.filled(8, 42) else { trap() }
}
"#;
    // Refuse list growth after four items, then each initial allocation.
    assert_eq!(
        allocation_ledger(source, &[2, 3, 4, 5, 7, 8]),
        [15, 14, 13, 12, 11, 1, 20, 21, 6]
    );
}

#[test]
fn ledger_rolls_back_a_batch_on_label_or_list_refusal() {
    let source = r#"
import .model.{Entry, LedgerError}
import .store.{Ledger, Postings}
fn main() -> ! LedgerError {
    var book = Ledger.new()
    book.post(Entry.parse("opening:10")?)?
    let batch = "a:1 b:2 c:3 d:4"
    for _ in 0..2 {
        let Err(.Posting(.Storage(.Refused))) = book.post_batch(Postings { rest: batch }) else {
            assert(false)
            return
        }
        assert(book.balance() == 10 and book.entries().len() == 1)
        assert(book.entries()[0].label() == "opening")
    }
    book.post_batch(Postings { rest: batch }) catch _ => assert(false)
    assert(book.balance() == 20 and book.entries().len() == 5)
}
"#;
    let modules = [
        (
            "model",
            include_str!("../../examples/ledger/src/model/lib.vro"),
        ),
        (
            "store",
            include_str!("../../examples/ledger/src/store/lib.vro"),
        ),
    ];
    // First reject label b after posting a. Then refuse growth for d.
    let mut frees = package_ledger(source, &[2], &refuse_text_header(3), &modules);
    frees.sort_unstable();
    assert_eq!(frees, [1, 3]);
}

#[test]
fn refused_label_growth_leaves_the_original_patch_target_ready_for_retry() {
    let (decoder, _) = include_str!("../../tests/fixtures/json_patch.vro")
        .split_once("fn main()")
        .unwrap();
    let source = decoder.to_owned()
        + r#"
fn main() -> ! PatchError {
    var config = BoardConfig {
        title: Some(text("Sprint board") catch e => fail .Storage(e)),
        labels: Some(List.of(text("triage") catch e => fail .Storage(e), text("planned") catch e => fail .Storage(e)) catch e => fail .Storage(e)),
    }
    let input = "{\"labels\":[\"a\",\"b\",\"c\",\"d\",\"e\"]}"
    let Err(.Storage(.Refused)) = update(mut config, input) else { assert(false); return }
    expect_original(config)
    update(mut config, input)?
    expect_labels(config, ["a", "b", "c", "d", "e"])
}
"#;
    // Original labels, two tape buffers, four labels, refused fifth.
    // A successful retry allocates two tape and two label buffers.
    let mut frees = allocation_ledger(&source, &[5]);
    frees.sort_unstable();
    assert_eq!(frees, [1, 2, 3, 4, 6, 7, 8, 9]);
}

#[test]
fn inventory_wire_retries_buffer_row_and_sort_refusal() {
    let source = r#"
import .wire.{WireError, encode, decode}
import .entries.Entry
fn main() -> ! WireError {
    let rows = List.of(
        Entry { name: text("z") catch e => fail .Allocation(e), size: 2 },
        Entry { name: text("a") catch e => fail .Allocation(e), size: 1 },
    ) catch e => fail .Allocation(e)
    let Err(.Allocation(.Refused)) = encode(rows) else { assert(false); return }
    let bytes = encode(rows)?
    for _ in 0..3 {
        let Err(.Allocation(.Refused)) = decode(bytes[..]) else { assert(false); return }
    }
    let back = decode(bytes[..])?
    drop(take bytes)
    assert(back[0].name.str() == "a" and back[1].size == 2)
}
"#;
    let modules = [
        (
            "wire",
            include_str!("../../tests/fixtures/inventory/src/wire/lib.vro"),
        ),
        (
            "entries",
            include_str!("../../tests/fixtures/inventory/src/entries/lib.vro"),
        ),
        (
            "error",
            include_str!("../../tests/fixtures/inventory/src/error/lib.vro"),
        ),
    ];
    // 1 input rows; 2/3 output bytes; 4 refused rows; 5 partial rows
    // (fourth text header refuses the second decoded name); 6 full rows
    // with refused sort scratch (7); 8/9 successful rows and scratch.
    let mut frees = package_ledger(source, &[2, 4, 7], &refuse_text_header(4), &modules);
    frees.sort_unstable();
    assert_eq!(frees, [1, 3, 5, 6, 8, 9]);
}

#[test]
fn native_refusal_preserves_owners_and_drops_entries_once() {
    let owners = include_str!("../../tests/fixtures/map_owners.vro");
    let mut frees = allocation_ledger(
        &format!("{owners}\nfn main() {{ ownership(true)? }}\n"),
        &[17],
    );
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

#[test]
fn entry_refusal_drops_inputs_without_calling_the_factory_or_lending_a_slot() {
    let owners = include_str!("../../tests/fixtures/map_owners.vro");
    let mut frees = allocation_ledger(
        &format!(
            "{owners}\n{}",
            r#"
fn main() {
    var rows = Map.[OwnedKey, OwnedValue].new()
    with mut v = rows.entry_or_insert(key(1), value(10)) { trap() } catch .Refused => {}
    assert(rows.is_empty())
    var calls = 0
    with mut v = rows.entry_or_insert_with(key(2), || { calls += 1; return value(20) }) { trap() } catch .Refused => {}
    assert(rows.is_empty() and calls == 0)
    with mut v = rows.entry_or_insert_with(key(2), || { calls += 1; return value(20) }) {
        v.current += 1
    }?
    with mut v = rows.entry_or_insert_with(key(2), || { calls += 1; return value(30) }) {
        assert(v.current == 21)
    }?
    assert(rows.len() == 1 and calls == 1)

    var full = Map.[int, int].with_capacity(1)?  # 10
    let cap = full.capacity()
    for i in 0..cap { full.insert(i, i)? }
    with mut v = full.entry_or_insert(0, -1) { v = 42 }?
    with mut v = full.entry_or_insert_with(cap, || { calls += 1; return -1 }) { trap() } catch .Refused => {}  # 11
    assert(full.get(0) == Some(42) and full.len() == cap and full.capacity() == cap)
    assert(calls == 1)
}
"#
        ),
        &[3, 5, 11],
    );
    frees.sort_unstable();
    assert_eq!(frees, [1, 2, 4, 6, 7, 8, 9, 10]);
}

#[test]
fn discarded_insert_drops_both_rejected_owners_once() {
    let owners = include_str!("../../tests/fixtures/map_owners.vro");
    let mut frees = allocation_ledger(
        &format!(
            "{owners}\n{}",
            r#"
fn main() {
    var rows = Map.[OwnedKey, OwnedValue].new()
    let Err(.Refused) = rows.insert(key(1), value(10)) else { assert(false); return }
    assert(rows.is_empty())
    rows.insert(key(2), value(20))?
    assert(rows.len() == 1)
}
"#
        ),
        &[3],
    );
    frees.sort_unstable();
    assert_eq!(frees, [1, 2, 4, 5, 6]);
}

#[test]
fn set_refusal_drops_or_returns_the_item_and_discards_partial_union() {
    let owners = include_str!("../../tests/fixtures/map_owners.vro");
    let source = r#"
fn main() {
    var items = Set.[OwnedKey].new()
    let Err(.Refused) = items.insert(key(1)) else { assert(false); return }
    let Err((.Refused, pending)) = items.insert_recover(key(2)) else { assert(false); return }
    assert(items.is_empty() and pending.marker.get(0) == Some(2))
    assert(items.insert(take pending)?)
    assert(not items.insert(key(2))?)
    let a = Set.of(1, 2, 3, 4)?
    let b = Set.of(5)?
    let Err(.Refused) = a.union(b) else { assert(false); return }
    assert(a.len() == 4 and b.contains(5))
    assert(a.union(b)?.len() == 5)
}
"#;
    let mut frees = allocation_ledger(&format!("{owners}\n{source}"), &[2, 4, 10]);
    frees.sort_unstable();
    assert_eq!(frees, [1, 3, 5, 6, 7, 8, 9, 11, 12]);
}

fn refuse_text_header(n: usize) -> String {
    refuse_text_headers(&[n])
}

fn refuse_text_headers(attempts: &[usize]) -> String {
    let text = include_str!("runtime_text.rs").replace(
        "unsafe { alloc(layout) }",
        &format!("if {attempts:?}.contains(&(crate::HEADERS.fetch_add(1, Ordering::Relaxed) + 1)) {{ ptr::null_mut() }} else {{ unsafe {{ alloc(layout) }} }}"),
    );
    include_str!("runtime.rs").replace(
        "mod runtime_text;",
        &format!("static HEADERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); mod runtime_text {{ {text} }}"),
    )
}

#[test]
fn hosted_refusal_preserves_command_configuration_and_precedes_spawn() {
    let hosted = include_str!("runtime_hosted.rs")
        .replace(
            "super::__vero_alloc(size_of::<T>(), align_of::<T>())",
            "if matches!(crate::HANDLES.fetch_add(1, crate::Relaxed), 0 | 1 | 2 | 4) { ptr::null_mut() } else { super::__vero_alloc(size_of::<T>(), align_of::<T>()) }",
        )
        .replace(
            "owned.try_reserve_exact(value.len())",
            r#"owned.try_reserve_exact(if value == b"refuse" { usize::MAX } else { value.len() })"#,
        );
    let runtime = include_str!("runtime.rs").replace(
        "mod runtime_hosted;",
        &format!(
            "static HANDLES: AtomicUsize = AtomicUsize::new(0); mod runtime_hosted {{ {hosted} }}"
        ),
    );
    let source = r#"
import std.fs
import std.process.Command
fn main() {
    let Err(.Allocation) = fs.entries(".") else { trap() }
    let Err(.Allocation) = fs.entries_bytes(".") else { trap() }
    let Err(.Allocation) = Command.new("/bin/sh", []) else { trap() }
    let Err(.Allocation) = Command.new("refuse", []) else { trap() }
    let Err(.Allocation) = Command.new("/bin/sh", ["-c", "refuse"]) else { trap() }
    var cmd = Command.new("/bin/sh", ["-c", "read line && test \"$line:$SETTING:$#\" = data:ok:0", "script"])?
    cmd.env("SETTING", "ok")?
    cmd.stdin_bytes(b"data\n")?
    let Err(.Allocation) = cmd.arg("refuse") else { trap() }
    let Err(.Allocation) = cmd.cwd("refuse") else { trap() }
    let Err(.Allocation) = cmd.env("SETTING", "refuse") else { trap() }
    let Err(.Allocation) = cmd.stdin_bytes(b"refuse") else { trap() }
    let Err(.Allocation) = cmd.stream(|channel, chunk| { trap() }) else { trap() }
    assert(cmd.status()? == 0)
    assert(cmd.stream(|channel, chunk| { trap() })? == Some(0))
}
"#;
    assert!(run_ledger(source, &[], &runtime).is_empty());
}

#[test]
fn text_operations_publish_only_complete_results() {
    let source = r#"
fn main() -> ! AllocationError {
    var b = TextBuilder.new()
    let Err(.Refused) = b.append("café") else { assert(false); return }
    assert(b.capacity() == 0 and b.is_empty())
    assert(b.reserve(64).is_ok())
    assert(b.append("café").is_ok())
    var saved = (take b).finish()
    let alias = saved.clone()
    let Err(.Refused) = saved.compact() else { assert(false); return }
    assert(saved.str() == "café" and alias.str() == "café")
    assert(saved.compact().is_ok())
    let Err(.Refused) = saved.to_ascii_uppercase() else { assert(false); return }
    let Err(.Refused) = saved.replace("é", "e") else { assert(false); return }
    assert(saved.str() == "café" and alias.str() == "café")
    let Ok(replaced) = saved.replace("é", "e") else { assert(false); return }
    assert(replaced.str() == "cafe")
}
"#;
    let runtime = refuse_text_headers(&[1, 3, 5, 6]);
    assert!(run_ledger(source, &[], &runtime).is_empty());

    // Refuse the first extension after the prefix, not the initial buffer.
    // The same captured fields must still render on retry.
    let snapshot = r#"
fn main() {
    let city = text("Lima")?
    let line = f"city: {city}"
    let Err(.Refused) = text(line) else { trap() }
    assert(city.str() == "Lima")
    assert(text(line)?.str() == "city: Lima")
}
"#;
    let runtime = refuse_text_headers(&[]).replace(
        "return b.contents.try_reserve(additional).is_ok();",
        r#"static REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if b.contents == b"city: " && !REFUSED.swap(true, Ordering::Relaxed) { return false; }
        return b.contents.try_reserve(additional).is_ok();"#,
    );
    assert!(run_ledger(snapshot, &[], &runtime).is_empty());

    // Numeric formatting can be linked from a separate runtime unit.
    let radix = r#"
fn main() {
    let Err(.Refused) = 42.to_text(radix: 16) else { assert(false); return }
    assert(42.to_text(radix: 16)?.str() == "2a")
}
"#;
    assert!(run_ledger(radix, &[], &refuse_text_header(1)).is_empty());
}

#[test]
fn refused_shared_text_copy_returns_only_the_requested_owner() {
    let source = r#"
fn main() -> ! AllocationError {
    let original = text("shared")?
    let Err(.Refused) = original.clone().into_bytes() else { assert(false); return }
    let Err((.Refused, pending)) = original.clone().into_bytes_recover() else { assert(false); return }
    assert(pending.str() == "shared" and original.str() == "shared")
}
"#;
    let runtime = refuse_text_headers(&[]).replace(
        "contents.try_reserve_exact(b.contents.len()).is_err()",
        "b.refs.load(Ordering::Acquire) > 1",
    );
    assert!(run_ledger(source, &[], &runtime).is_empty());
}

#[test]
fn path_join_returns_builder_refusal_and_accepts_the_same_inputs_on_retry() {
    let source = r#"
import std.path
fn main() -> ! AllocationError {
    let base = text("logs")?
    let file = text("today")?
    let Err(.Refused) = path.join(base, file) else { assert(false); return }
    assert(path.join(base, file)?.str() == "logs/today")
}
"#;
    assert!(run_ledger(source, &[], &refuse_text_header(3)).is_empty());
}

#[test]
fn set_only_allocates_keys_on_misses_and_preserves_rows_on_refusal() {
    // A hit must leave the second header refusal pending for the next key.
    let runtime = refuse_text_header(2);
    let source = r#"
import std.mem.AllocationError
fn main() -> ! AllocationError {
    var counts = Map.[Text, int].new()
    counts.set("red", 1)?
    for n in 2..101 { counts.set("red", n)? }
    let Err(.Refused) = counts.set("blue", 1) else { assert(false); return }
    assert(counts.len() == 1 and counts.get("red") == Some(100))
    var other = Map.[Text, int].new()
    let Err(.Refused) = other.set("green", 1) else { assert(false); return }
    assert(other.is_empty())
    other.set("green", 2)?
    assert(other.get("green") == Some(2))
}
"#;
    let in_place = source.replace(
        "counts.set(\"red\", n)?",
        "if let mut count = counts.entry(\"red\") { count = n } else { assert(false) }",
    );
    for program in [source, &in_place] {
        let mut frees = run_ledger(program, &[2], &runtime);
        frees.sort_unstable();
        assert_eq!(frees, [1, 3]);
    }
}

#[test]
fn frequency_preserves_counts_on_key_and_table_refusal() {
    let source = concat!(
        include_str!("../../examples/frequency/src/lib.vro"),
        r#"
fn main() {
    var counts = Map.[Text, int].new()
    let Err(.Storage(.Refused)) = add_words(mut counts, "red red blue") else { assert(false); return }
    assert(counts.len() == 1 and counts.get("red") == Some(2))
    var other = Map.[Text, int].new()
    let Err(.Storage(.Refused)) = add_words(mut other, "green") else { assert(false); return }
    assert(other.is_empty())
    add_words(mut other, "green")?
    assert(other.get("green") == Some(1))
}
"#,
    );
    let mut frees = run_ledger(source, &[2], &refuse_text_header(2));
    frees.sort_unstable();
    assert_eq!(frees, [1, 3]);
}

#[test]
fn refused_borrowed_insert_returns_the_view_for_retry() {
    let source = r#"
fn main() {
    let config = text("orders")?
    var routes = Map.[int, Str].new()
    let Err((.Refused, key, pending)) = routes.insert_recover(7, config.str()) else { assert(false); return }
    assert(routes.is_empty() and key == 7 and pending == "orders")
    routes.insert(key, pending)?
    assert(not routes.is_empty())
    let Some(service) = routes.remove(key) else { assert(false); return }
    drop(take routes)
    assert(service == "orders")
    # Only the configuration should have needed a text header.
    let Err(.Refused) = text(service) else { assert(false); return }
}
"#;
    assert_eq!(run_ledger(source, &[1], &refuse_text_header(2)), [2]);
}

#[test]
fn nested_refusal_returns_the_batch_then_the_row() {
    let source = r#"
import std.mem.AllocationError

fn add(mut rows: List[List[int]], take row: List[int]) -> ! (AllocationError, List[int]) {
    rows.push_recover(take row)?
}

fn main() {
    var groups = Map.[Text, List[List[int]]].new()
    var rows = List.[List[int]].with_capacity(1)?  # 1
    rows.push(List.of(10)?) catch _ => assert(false)  # 2
    let Err((.Refused, key, pending)) = groups.insert_recover(text("north")?, take rows) else { assert(false); return }  # 3
    assert(groups.is_empty() and key.str() == "north" and pending[0][0] == 10)
    groups.insert(take key, take pending)?  # 4

    if let mut batch = groups.entry("north") {
        let Err((.Refused, row)) = add(mut batch, List.of(20)?) else { assert(false); return }  # 5, 6
        assert(batch.len() == 1 and batch[0][0] == 10 and row[0] == 20)
        add(mut batch, take row) catch _ => { assert(false) }  # 7
    } else { assert(false) }
    let Some(done) = groups.remove("north") else { assert(false); return }
    assert(done.len() == 2 and done[0][0] == 10 and done[1][0] == 20)
}
"#;
    let mut frees = allocation_ledger(source, &[3, 6]);
    frees.sort_unstable();
    assert_eq!(frees, [1, 2, 4, 5, 7]);
}

#[test]
fn failed_compaction_and_reservation_preserve_live_storage() {
    let source = r#"
import std.collections.Deque
struct Row { a: Text, b: int }
fn main() {
    var m = Map.[int, Text].with_capacity(4)?  # 1
    m.insert(0, text("kept")?)?
    for i in 1..500 {
        if m.capacity() == 1 { break }
        m.insert(i, text("churn")?)?
        m.retain(|k, _| k == 0)
    }
    assert(m.capacity() == 1)
    let Err(.Refused) = m.reserve(1) else { assert(false); return }  # 2
    let Err((.Refused, k, v)) = m.insert_recover(501, text("retry")?) else { assert(false); return }  # 3
    assert(m.capacity() == 1 and m.len() == 1 and k == 501 and v.str() == "retry")
    m.reserve(1)?  # 4: same size, no tombstones
    assert(m.capacity() == 4)
    m.insert(k, take v)?
    if let item = m.inspect(0) { assert(item.str() == "kept") } else { assert(false) }
    var s = Set.[Text].with_capacity(4)?  # 5
    s.insert(text("set")?)?
    let Err(.Refused) = s.reserve(100) else { assert(false); return }  # 6
    assert(s.capacity() == 4 and s.contains(text("set")?))
    var q = Deque.[Text].with_capacity(4)?  # 7
    q.push_back(text("deque")?)?
    let Err(.Refused) = q.reserve(100) else { assert(false); return }  # 8
    let Some(item) = q.pop_front() else { assert(false); return }
    assert(q.capacity() == 4 and item.str() == "deque")
    var p = Pool.[Text].with_capacity(4)?  # 9
    let Ok(id) = p.insert(text("pool")?) else { assert(false); return }
    let Err(.Refused) = p.reserve(100) else { assert(false); return }  # 10
    let Some(pooled) = p.remove(id) else { assert(false); return }
    assert(p.capacity() == 4 and pooled.str() == "pool")
    var t = Table.[Row].with_capacity(4)?  # 11, 12
    t.push(Row { a: text("table")?, b: 42 })?
    let Err(.Refused) = t.reserve(100) else { assert(false); return }  # 13, 14
    assert(t.capacity() == 4 and t.a[0].str() == "table" and t.b[0] == 42)
    let Err(.Refused) = Table.[Row].with_capacity(4) else { assert(false); return }  # 15, 16
}
"#;
    let mut frees = allocation_ledger(source, &[2, 3, 6, 8, 10, 14, 16]);
    // Old hash storage on commit, then each staged first column on refusal.
    assert_eq!(&frees[..3], &[1, 13, 15]);
    frees.sort_unstable();
    assert_eq!(frees, [1, 4, 5, 7, 9, 11, 12, 13, 15]);
}

const ALLOCATION_PROBE: &str = r#"
static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::Mutex<Vec<(usize, u64, usize, usize)>> = std::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "C" fn __test_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    let count = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if REFUSE.contains(&count) { return __vero_alloc_zeroed(usize::MAX, align); }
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
