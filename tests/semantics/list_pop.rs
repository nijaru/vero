use crate::support::{Directory, expect};
use std::process::Command;

#[test]
fn native_list_pop_moves_the_last_owner_and_keeps_the_shorter_list_live() {
    let directory = Directory::new();
    let binary = directory.build(include_str!("../fixtures/list_pop.vro"), "list-pop");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"100\n1\n2\n200\n3\n300\n7\n400\n7\n500\n",
        b"",
    );
}

#[test]
fn list_pop_does_not_bypass_live_receiver_loans() {
    let source = "fn main() {
        var items = List[int].new()
        items.push(1)
        let borrowed = items.view()
        let _ = items.pop()
        assert(borrowed[0] == 1)
    }";
    crate::rejected_at(source, "B002", "live loan", "items.pop()");
}

#[test]
fn list_pop_intrinsic_is_not_available_in_user_source() {
    let directory = Directory::new();
    directory.write(
        "std/slice.vro",
        "pub fn forge(items: mut List[int]) -> Option[int] { _pop_list(move items) }",
    );
    let main = directory.write(
        "main.vro",
        "import \"std/slice.vro\" as slice\nfn main() {}",
    );
    let error = vero::compile(&main)
        .err()
        .expect("file names cannot grant trust");
    assert!(
        error.contains("N002") && error.contains("_pop_list"),
        "{error}"
    );
}

const POOLS: &str = include_str!("../../examples/resources/explicit_pool.vro");
const EXPLICIT_LIST: &str = include_str!("../../examples/resources/explicit_list.vro");

#[test]
fn known_tail_release_unblocks_only_the_extracted_lease() {
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOLS);
    let main = directory.write("main.vro", EXPLICIT_LIST);
    let binary = directory.build_file(&main, "explicit-list");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    for changed in [
        EXPLICIT_LIST.replacen(
            "    second.checkout().unwrap().release()",
            "    first.checkout().unwrap().release()",
            1,
        ),
        EXPLICIT_LIST.replace(
            "    tail.release()",
            "    second.checkout().unwrap().release()\n    tail.release()",
        ),
    ] {
        assert_ne!(changed, EXPLICIT_LIST);
        let invalid = directory.write("invalid.vro", &changed);
        let error = vero::compile(&invalid)
            .err()
            .expect("the list or its extracted owner still holds a lease");
        assert!(
            error.contains("B002: live loan") && error.contains("checkout()"),
            "{error}"
        );
    }
}

#[test]
fn unordered_pop_keeps_distinct_members_disjoint_and_retains_their_backing() {
    let source = r#"
fn main() {
    var head: int = 0
    var first: int = 1
    var second: int = 2
    var items = List[_].new()
    items.push(mut head)
    items.push(mut first)
    items.push(mut second)
    var moved = move items
    let last = moved.pop().unwrap()
    let start = moved.pop().unwrap()
    deref last = 20
    deref start = 10
    # Both writes above occur while the residual population is still used.
    let left = moved.pop().unwrap()
    deref left = 30
    assert(moved.len() == 0)
    assert(head == 30)
    assert(first == 10)
    assert(second == 20)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "unordered-pop");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let invalid = source.replace("    let start", "    first = 3\n    let start");
    crate::rejected_at(&invalid, "B002", "live loan", "first = 3");
}

#[test]
fn pop_inside_imported_family_wrapper_returns_the_actual_owner() {
    let directory = Directory::new();
    let helper = r#"
pub fn take[T](items: mut List[T]) -> Option[T] { items.pop() }
pub fn skip[T](items: mut List[T]) -> Option[T] { None }
"#;
    directory.write("pop.vro", helper);
    directory.write("explicit_pool.vro", POOLS);
    let source = r#"
import "explicit_pool.vro" as pools
import "pop.vro"
fn main() {
    var first = pools.Pool.new(17)
    var second = pools.Pool.new(29)
    var items = List[_].new()
    items.push(first.checkout().unwrap())
    items.push(second.checkout().unwrap())
    let last = pop.take(mut items).unwrap()
    assert(deref last.get() == 29)
    last.release()
    let again = pop.take(mut items).unwrap()
    assert(deref again.get() == 17)
    again.release()
    assert(items.len() == 0)
}
"#;
    let main = directory.write("main.vro", source);
    let binary = directory.build_file(&main, "generic-pop");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    // A type signature does not promise to remove any particular member or
    // to empty the list when it returns None. A same-signature body can skip.
    let invalid = source.replace(
        "    let last =",
        "    let .None = pop.skip(mut items) else { return }\n    first.checkout().unwrap().release()\n    let last =",
    );
    let file = directory.write("invalid.vro", &invalid);
    let error = vero::compile(&file)
        .err()
        .expect("ordinary wrapper must not inherit the primitive's postcondition");
    assert!(
        error.contains("B002: live loan") && error.contains("first.checkout()"),
        "{error}"
    );
}

#[test]
fn whole_list_replacement_relocates_observations_and_retires_old_owners() {
    let source = r#"
fn main() {
    var displaced: int = 5
    var first: int = 7
    var last: int = 9
    var installed = List[_].new()
    installed.push(mut displaced)
    var batch = List[_].new()
    batch.push(mut first)
    batch.push(mut last)
    installed = batch
    displaced = 50

    drop(installed.pop().unwrap())
    last = 90
    let peer = installed.pop().unwrap()
    deref peer = 70
    assert(displaced == 50 and first == 70 and last == 90)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "installed-members");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source.replace("    last = 90", "    first = 0");
    crate::rejected_at(&invalid, "B002", "live loan", "first = 0");
}

#[test]
fn saved_pop_outcomes_and_indexed_updates_do_not_erase_later_loans() {
    let indexed_store = r#"
fn main() {
    var first: int = 1
    var second: int = 2
    var replacement: int = 3
    var original = List[_].new()
    original.push(ref first)
    original.push(ref second)
    var items = original
    items[0] = ref replacement
    let _ = items.pop()
    replacement = 4
    assert(deref items[0] == 3)
}
"#;
    crate::rejected_at(indexed_store, "B002", "live loan", "replacement = 4");
    let saved_none = r#"
fn exercise(append: bool) {
    var first: int = 1
    var second: int = 2
    var items = List[_].new()
    if append { items.push(ref first) }
    let stored = items.pop()
    items.push(ref second)
    match stored {
        .None => {
            second = 9
            assert(deref items[0] == 2)
        },
        Some(_) => {}
    }
}
fn main() { exercise(false) }
"#;
    crate::rejected_at(saved_none, "B002", "live loan", "second = 9");
}

#[test]
fn saved_append_selects_the_tail_without_replaying_a_later_element_write() {
    let source = r#"
fn main() {
    var first: int = 1
    var second: int = 2
    var replacement: int = 3
    var items = List[_].new()
    items.push(ref first)
    let result = items.try_push(ref second)
    let saved = move result
    match saved {
        Ok(()) => {
            let tail = items.pop().unwrap()
            assert(deref tail == 2)
            second = 20
            assert(deref items[0] == 1 and second == 20)
        },
        Err(refused) => {
            assert(deref refused.item == 2)
            let tail = items.pop().unwrap()
            assert(deref tail == 1 and items.len() == 0)
        },
    }
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "append-tail");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source
        .replace(
            "    match saved {",
            "    items[0] = ref replacement\n    match saved {",
        )
        .replace("            second = 20", "            replacement = 4")
        .replace(
            "deref items[0] == 1 and second == 20",
            "deref items[0] == 3",
        );
    crate::rejected_at(&invalid, "B002", "live loan", "replacement = 4");
}

#[test]
fn pop_preserves_the_selected_address_and_nested_population() {
    let source = r#"
fn selected(right: bool) {
    var first: int = 1
    var second: int = 2
    var a = List[_].new()
    var b = List[_].new()
    a.push(mut first)
    b.push(mut second)
    let chosen = if right { mut b } else { mut a }
    let last = chosen.pop().unwrap()
    assert(deref last == (if right { 2 } else { 1 }))
    deref last += 1
    assert(a.len() + b.len() == 1)
}

fn nested() {
    var x: int = 1
    var y: int = 2
    var low = List[_].new()
    low.push(mut x)
    var high = List[_].new()
    high.push(mut y)
    var outer = List[_].new()
    outer.push(low)
    outer.push(high)
    var moved = move outer
    var a = moved.pop().unwrap()
    var b = moved.pop().unwrap()
    let last = a.pop().unwrap()
    let first = b.pop().unwrap()
    deref first = 11
    deref last = 22
    assert(x == 11 and y == 22)
}

fn main() { selected(true); selected(false); nested() }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "selected-pop");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn writing_a_popped_descriptor_does_not_rewrite_other_pointees() {
    let source = r#"
fn update_and_read[origin a, origin b](items: mut List[mut[a] Option[ref[b] int]]) -> Option[ref[b] int] {
    let Some(tail) = items.pop() else { return None }
    deref tail = None
    let Some(peer) = items.pop() else { return None }
    deref peer
}
fn main() {
    var n: int = 7
    var head = Some(ref n)
    var tail: Option[ref int] = None
    var items = List[_].new()
    items.push(mut head)
    items.push(mut tail)
    let out = update_and_read(mut items)
    let Some(p) = out else { assert(false); return }
    assert(deref p == 7)
    n = 9
    assert(n == 9)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "peer-slot");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source
        .replace("    n = 9\n    assert(n == 9)\n", "")
        .replace("    let Some(p)", "    n = 9\n    let Some(p)");
    crate::rejected_at(&invalid, "B002", "live loan", "n = 9");
}

#[test]
fn pop_emptiness_is_about_owners_not_borrow_payloads() {
    let source = r#"
fn main() {
    var items = List[Option[ref int]].new()
    items.push(None)
    match items.pop().unwrap() {
        .None => {},
        Some(_) => { assert(false) },
    }
    var impossible = List[never].new()
    match impossible.pop() { .None => {} }
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "empty-pop");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}
