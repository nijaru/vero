use super::support::{Directory, expect};
use std::process::Command;

const SOURCE: &str = r#"
import std.io

pub fn trace(line: ByteView) {
    var out = io.stdout()
    out.write_all(line).unwrap()
}

pub trait Source {
    type Item
    fn take(self: Self, left: int, right: int) -> Self.Item
}

pub struct Token { pub value: int }
impl Drop for Token {
    fn drop(self: mut Token) { trace(b"drop token\n") }
}

pub struct Packet { token: Token }
pub fn packet() -> Packet {
    trace(b"receiver\n")
    Packet {token: Token {value: 42}}
}

impl Source for Packet {
    type Item = Token
    fn take(input: Self, a: int, b: int) -> Self.Item {
        assert(a * 10 + b == 12)
        trace(b"body\n")
        let item: Self.Item = input.token
        item
    }
}
"#;

#[test]
fn imported_trait_uses_requirement_labels_and_written_evaluation_order() {
    let directory = Directory::new();
    directory.write("source.vro", SOURCE);
    let binary = directory.build(
        r#"
import "source.vro" as source
import source.Source as Extract

fn left() -> int { source.trace(b"left\n"); 1 }
fn right() -> int { source.trace(b"right\n"); 2 }

fn main() {
    let item = source.packet().take(right: right(), left: left())
    assert(item.value == 42)
    source.trace(b"result\n")
    let _ = item
    let another = source.Source.take(right: right(), self: source.packet(), left: left())
    assert(another.value == 42)
    source.trace(b"result\n")
}
"#,
        "order",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"receiver\nright\nleft\nbody\nresult\ndrop token\nright\nreceiver\nleft\nbody\nresult\ndrop token\n",
        b"",
    );
}

#[test]
fn nominal_wide_trait_lookup_requires_scope_and_does_not_retry() {
    let directory = Directory::new();
    directory.write("source.vro", SOURCE);
    let path = directory.write(
        "not-in-scope.vro",
        r#"
import "source.vro" as source
fn main() { let _ = source.packet().take(1, 2) }
"#,
    );
    reject_file(
        &path,
        "N002: method take requires importing Source or qualifying the call",
    );

    let conflict = format!(
        "{SOURCE}\n{}",
        r#"
trait Other { fn take(self: Self, n: bool) }
impl Other for Packet { fn take(self: Self, n: bool) {} }
fn main() { let _ = packet().take(1, 2) }
"#,
    );
    reject(&conflict, "T001: ambiguous trait method take");

    let inherent = format!(
        "{SOURCE}\n{}",
        r#"
impl Packet { fn take(self: Packet) -> int { 7 } }
fn main() { assert(packet().take() == 7) }
"#,
    );
    let path = directory.write("inherent.vro", inherent);
    vero::compile(&path).unwrap_or_else(|error| panic!("{error}"));

    let field = r#"
trait Run { fn run(self: Self) -> bool }
struct Task { run: fnptr() -> int }
impl Run for Task { fn run(self: Self) -> bool { true } }
fn code() -> int { 7 }
fn main() {
    let task = Task {run: code}
    assert(task.run() == 7)
}
"#;
    let path = directory.write("field.vro", field);
    vero::compile(&path).unwrap_or_else(|error| panic!("{error}"));
}

const BOUND_HELPER: &str = include_str!("../fixtures/traits/requirements/forward.vro");
const BOUND_CALLER: &str = include_str!("../fixtures/traits/requirements/main.vro");

fn stage_requirements() -> Directory {
    let directory = Directory::new();
    directory.write("once/cursor.vro", ONCE_CURSOR);
    directory.write("requirements/forward.vro", BOUND_HELPER);
    directory
}

#[test]
fn function_trait_bounds_forward_a_nominal_owner_and_preserve_its_cleanup() {
    let directory = stage_requirements();
    let caller = directory.write("requirements/main.vro", BOUND_CALLER);
    let binary = directory.build_file(&caller, "run-requirements");
    expect(&Command::new(binary).output().unwrap(), 0, b"owning\n", b"");

    let early_write = BOUND_CALLER.replace(
        "    let _ = cursor\n    source.set(0, b'O')",
        "    source.set(0, b'O')\n    let _ = cursor",
    );
    assert_ne!(early_write, BOUND_CALLER);
    reject_file(
        &directory.write("requirements/live.vro", early_write),
        "B002: live loan prevents conflicting storage access",
    );
}

#[test]
fn named_calls_and_function_values_require_the_declared_trait() {
    let directory = stage_requirements();
    for (name, body, diagnostic) in [
        (
            "nominal",
            "struct Other {}\nfn main() { let _ = forward.relay(Other {}) }",
            "T001: Other does not satisfy the declaration's Iterator requirement",
        ),
        (
            "same-spelling",
            "trait Iterator {}\nfn missing[T: Iterator](value: T) -> T { forward.relay(value) }",
            "T001: T does not satisfy the declaration's Iterator requirement",
        ),
        (
            "pointer",
            "struct Other {}\nfn main() { let f: fnptr(Other) -> Other = forward.keep; let _ = f }",
            "T001: Other does not satisfy the declaration's Iterator requirement",
        ),
        (
            "unproved-method",
            "fn missing[I](cursor: mut I) { let _ = cursor.next() }",
            "N002: unknown method next",
        ),
        (
            "unsupported-bound-effect",
            "fn discard[I: once.Iterator](cursor: mut I) { let _ = cursor.next() }",
            "T010: bound method requires a single whole-result relay",
        ),
    ] {
        let source = format!(
            "import \"forward.vro\" as forward\nimport \"../once/cursor.vro\" as once\n{body}"
        );
        reject_file(
            &directory.write(&format!("requirements/{name}.vro"), source),
            diagnostic,
        );
    }
}

#[test]
fn trait_requirements_are_public_only_when_the_trait_is_public() {
    reject(
        "trait Local {}\npub fn keep[T: Local](value: T) -> T { value }",
        "N003: public contract names private trait Local",
    );
}

const PROJECTION_HELPER: &str = include_str!("../fixtures/traits/projection/forward.vro");
const PROJECTION_CALLER: &str = include_str!("../fixtures/traits/projection/main.vro");

#[test]
fn projected_item_is_an_independent_owner_through_imported_relays() {
    let directory = Directory::new();
    directory.write("once/cursor.vro", ONCE_CURSOR);
    directory.write("projection/forward.vro", PROJECTION_HELPER);
    let caller = directory.write("projection/main.vro", PROJECTION_CALLER);
    let binary = directory.build_file(&caller, "run-projection");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"projected owner\n",
        b"",
    );

    let early_write = PROJECTION_CALLER.replace(
        "    let _ = returned\n    source.set(0, b'P')",
        "    source.set(0, b'P')\n    let _ = returned",
    );
    assert_ne!(early_write, PROJECTION_CALLER);
    let error = vero::compile(&directory.write("projection/live.vro", early_write))
        .err()
        .expect("premature write must be rejected");
    assert!(
        error.contains("B002: live loan prevents conflicting storage access"),
        "{error}"
    );
    assert!(error.contains("source.set(0, b'P')"), "{error}");
}

#[test]
fn projected_equations_invert_both_type_and_origin_permutations() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Source { type Item }
struct Slot[origin label, L, origin item, R] {
    tag: (ByteView[origin label], L),
    entry: (ByteView[origin item], R),
}
impl[origin item, R, origin label, L] Source for Slot[origin label, L, origin item, R] {
    type Item = (ByteView[origin item], R)
}
fn relay[I: Source](item: I.Item) -> I.Item { item }
fn main() {
    var source = Bytes.new()
    source.extend_from_slice(b"x").unwrap()
    let (view, value) = relay[Slot[origin static, bool, origin _, int]]((source.view(), 42))
    assert(view.at(0) == b'x')
    assert(value == 42)
    source.set(0, b'y')
}
"#,
        "reordered-projection",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn associated_members_are_selected_by_declared_bound_and_equation() {
    let directory = Directory::new();
    let setup = r#"
trait Source { type Item }
trait Other { type Item }
struct Carrier[T] { value: T }
impl[T] Source for Carrier[T] { type Item = T }
fn preserve[I: Source](item: I.Item) -> I.Item { item }
fn preserve_at[I: Source](carrier: ref I, item: I.Item) -> I.Item { item }
"#;
    for (name, body, diagnostic) in [
        (
            "distinct-subject",
            "fn wrong[I: Source,J: Source](item: J.Item) -> I.Item { item }",
            "T001: expected I.Item, found J.Item",
        ),
        (
            "distinct-subject-and-item",
            "fn wrong[I: Source](item: I.Item) -> I { item }",
            "T001: expected I, found I.Item",
        ),
        (
            "missing-member",
            "fn wrong[I: Source](item: I.Missing) { let _ = item }",
            "T001: no declared trait bound supplies associated type Missing",
        ),
        (
            "ambiguous",
            "fn wrong[I: Source](item: I.Item) where I: Other { let _ = item }",
            "T001: ambiguous associated type Item in declared trait bounds",
        ),
        (
            "wrong-equation",
            "fn wrong() { let _ = preserve[Carrier[int]](true) }",
            "T001: expected int, found bool",
        ),
        (
            "wrong-pointer-equation",
            "fn wrong() { let f: fnptr(bool) -> bool = preserve[Carrier[int]]; let _ = f }",
            "T001: expected int, found bool",
        ),
        (
            "missing-witness",
            "struct Empty {}\nimpl Other for Empty { type Item = bool }\nfn wrong() { let _ = preserve[Empty](false) }",
            "T001: Empty does not satisfy the declaration's Source requirement",
        ),
        (
            "missing-selection",
            "fn wrong() -> bool { preserve(true) }",
            "T001: cannot infer function type argument type",
        ),
        (
            "partial-selection",
            "fn wrong() { let _ = preserve[Carrier[_]](true) }",
            "T001: cannot infer this type argument",
        ),
        (
            "missing-pointer-selection",
            "fn wrong() { let f: fnptr(bool) -> bool = preserve; let _ = f }",
            "T010: associated projection requires an explicit type for I",
        ),
        (
            "inferred-wrong-equation",
            "fn wrong(carrier: ref Carrier[int]) { let _ = preserve_at(carrier, false) }",
            "T001: expected int, found bool",
        ),
        (
            "inferred-wrong-origin",
            "fn wrong[origin a, origin b](carrier: ref Carrier[ByteView[origin a]], item: ByteView[origin b]) -> ByteView[origin a] { preserve_at(carrier, item) }",
            "B003: borrow does not outlive the required origin",
        ),
        (
            "extra-slot",
            "fn wrong() { let _ = preserve[Carrier[int],bool](true) }",
            "T001: wrong number of declaration arguments",
        ),
        // Until nominal prefixes participate in projection selection, diagnose
        // this at the declaration rather than accepting an unusable function.
        (
            "inherited-subject",
            "struct Host[I] {}\nimpl[I] Host[I] { fn wrong(item: I.Item) -> I.Item where I: Source { item } }",
            "T010: associated projection requires a type parameter declared on the function itself",
        ),
    ] {
        reject_file(
            &directory.write(&format!("{name}.vro"), format!("{setup}\n{body}")),
            diagnostic,
        );
    }
}

#[test]
fn independently_inferred_subject_supplies_projected_context() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Source { type Item }
struct Carrier[T] { value: T }
impl[T] Source for Carrier[T] { type Item = T }
fn preserve_at[I: Source](carrier: ref I, item: I.Item) -> I.Item { item }
fn main() {
    let carrier: Carrier[Option[u8]] = Carrier {value: .None}
    let item = preserve_at[Carrier[_]](carrier, .Some(17))
    assert(item.unwrap() == 17u8)
    let narrow = Carrier {value: 19u8}
    assert(preserve_at(narrow, 42) == 42u8)

    let value = 33
    let shared = Carrier {value: ref value}
    assert(deref preserve_at(shared, value) == 33)

    var sample = 17
    var count = 41
    let exclusive = Carrier {value: mut sample}
    let saved = mut count
    let child = preserve_at(exclusive, saved)
    deref child += 1
    let _ = child
    deref saved += 1
    assert(count == 43)
}
"#,
        "inferred-projection",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn pending_projection_preserves_context_and_operand_control_flow() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Source { type Item }
struct Carrier[T] { value: T }
impl[T] Source for Carrier[T] { type Item = T }
fn pair[I: Source, T](carrier: ref I, item: I.Item, other: T) -> (I.Item, T) {
    (item, other)
}
fn consume[I: Source](carrier: ref I, item: I.Item, later: int) {}
fn preserve[I: Source](carrier: ref I, item: I.Item) -> I.Item { item }
fn stop() -> never { loop {} }
fn unreachable_exit(carrier: ref Carrier[int]) -> int {
    loop { consume(carrier, stop(), { break false }) }
}
fn reachable_exit(carrier: ref Carrier[int]) -> int {
    loop { consume(carrier, 0, { break 7 }) }
}
fn unreachable_propagation(carrier: ref Carrier[Result[int, never]]) -> int {
    preserve(carrier, stop())?
}
fn first[I: Source](item: I.Item, carrier: ref I) -> I.Item { item }
fn main() {
    let carrier = Carrier {value: 23}
    let n = 42
    let out: (int, ref int) = pair(carrier, 0, n)
    assert(out.0 == 0)
    assert(deref out.1 == n)
    assert(reachable_exit(carrier) == 7)

    var order = 0
    let item = first({ order = 1; n }, { order = order * 10 + 2; carrier })
    assert(item == n)
    assert(order == 12)
}
"#,
        "projection-context-and-exits",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

const ONCE_CURSOR: &str = include_str!("../fixtures/traits/once/cursor.vro");
const ONCE_CALLER: &str = include_str!("../fixtures/traits/once/main.vro");
const ONCE_CONVERSION: &str = include_str!("../fixtures/traits/once/conversion.vro");
const PROJECTED_STEP: &str = "relay.step[conversion.Seed[Ticket]](mut cursor)";

fn once_directory() -> Directory {
    let directory = Directory::new();
    directory.write("traits/once/cursor.vro", ONCE_CURSOR);
    directory.write("traits/once/conversion.vro", ONCE_CONVERSION);
    directory.write(
        "conversion_relay.vro",
        include_str!("../fixtures/conversion_relay.vro"),
    );
    directory
}

#[test]
fn imported_parameterized_trait_preserves_the_actual_item_and_its_cleanup() {
    let directory = once_directory();
    assert_eq!(ONCE_CALLER.matches(PROJECTED_STEP).count(), 3);
    let bound_caller = ONCE_CALLER.replace(PROJECTED_STEP, "once.pull_bound(mut cursor)");
    let nominal_caller = bound_caller
        .replace(
            "import \"../../conversion_relay.vro\" as relay",
            "import conversion.IntoIterator",
        )
        .replace("relay.adapt(seed)", "seed.into_iter()");
    let inherent_cursor = ONCE_CURSOR.replacen("    cursor.next()\n}", "    cursor.pop()\n}", 1);
    let concrete_caller = ONCE_CALLER.replace(PROJECTED_STEP, "once.pull(mut cursor)");
    let inherent_caller = concrete_caller
        .replace("import once.Iterator\n", "")
        .replace("cursor.next()", "cursor.pop()");
    for (name, cursor, caller) in [
        ("projected", ONCE_CURSOR, ONCE_CALLER),
        ("bound", ONCE_CURSOR, &bound_caller),
        ("nominal-conversion", ONCE_CURSOR, &nominal_caller),
        ("concrete", ONCE_CURSOR, &concrete_caller),
        ("inherent", &inherent_cursor, &inherent_caller),
    ] {
        directory.write("traits/once/cursor.vro", cursor);
        let binary = directory.build(caller, &format!("traits/once/{name}"));
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"release: Owner\nrelease: Owner\n",
            b"",
        );
    }
}

#[test]
fn exact_cursor_relays_can_forward_across_modules_without_forcing_a_step() {
    let directory = once_directory();
    directory.write(
        "base.vro",
        format!(
            "{}\npub fn idle[I: IntoIterator](cursor: mut I.Iter) -> Option[I.Item] {{ .None }}",
            include_str!("../fixtures/conversion_relay.vro"),
        ),
    );
    let relay = r#"import std.iter.IntoIterator
import "base.vro" as base

pub fn adapt[I: IntoIterator](source: I) -> I.Iter {
    base.adapt(source)
}

pub fn step[I: IntoIterator](cursor: mut I.Iter) -> Option[I.Item] {
    return base.step[I](cursor)
}

pub fn idle[I: IntoIterator](cursor: mut I.Iter) -> Option[I.Item] {
    base.idle[I](cursor)
}
"#;
    directory.write("conversion_relay.vro", relay);
    let caller = ONCE_CALLER.replace(
        "        let item = if extracted",
        "        empty(relay.idle[conversion.Seed[Ticket]](mut cursor))\n        let item = if extracted",
    );
    let binary = directory.build(&caller, "traits/once/forwarded");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"release: Owner\nrelease: Owner\n",
        b"",
    );

    let early = caller.replace(
        "    let _ = ticket\n    source.set(0, b'R')",
        "    source.set(0, b'R')\n    let _ = ticket",
    );
    let path = directory.write("traits/once/forwarded-early.vro", early);
    reject_file(&path, "B002: live loan");

    for (path, source) in [
        (
            "document.vro",
            include_str!("../../examples/text-records/document/lib.vro"),
        ),
        (
            "conversion.vro",
            include_str!("../fixtures/text/parsed_reload/conversion.vro"),
        ),
    ] {
        directory.write(&format!("text/parsed_reload/{path}"), source);
    }
    let source = include_str!("../fixtures/text/parsed_reload/row_cursor.vro").replace(
        "    let first = relay.step[conversion.Selection[origin doc]]",
        "    assert_empty(relay.idle[conversion.Selection[origin doc]](mut cursor))\n    let first = relay.step[conversion.Selection[origin doc]]",
    );
    let binary = directory.build(&source, "text/parsed_reload/forwarded");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let cleanup = "    let _ = observer\n    let old = replace(mut current, replacement(current))";
    assert_eq!(source.matches(cleanup).count(), 1);
    let early = source.replace(
        cleanup,
        "    let old = replace(mut current, replacement(current))\n    let _ = observer",
    );
    let path = directory.write("text/parsed_reload/forwarded-early.vro", early);
    reject_file(&path, "B002: live loan");

    for (body, diagnostic) in [
        (
            "return base.step[I]({ cursor })",
            "T010: bound method requires a single whole-result relay",
        ),
        (
            "return base.step[I]({ return .None })",
            "T010: bound method requires a single whole-result relay",
        ),
        (
            "let _ = base.step[I](cursor); return base.step[I](cursor)",
            "T010: unknown family destruction requires an owned whole value",
        ),
    ] {
        let redirected = relay.replace("return base.step[I](cursor)", body);
        assert_ne!(redirected, relay);
        let path = directory.write("conversion_relay.vro", redirected);
        reject_file(&path, diagnostic);
    }
}

#[test]
fn consuming_relay_dispatches_both_owning_and_borrowed_cursors_in_one_program() {
    let directory = once_directory();
    directory.write(
        "traits/once/entry.vro",
        ONCE_CALLER.replace("fn main()", "pub fn exercise()"),
    );
    for (path, source) in [
        (
            "document.vro",
            include_str!("../../examples/text-records/document/lib.vro"),
        ),
        (
            "conversion.vro",
            include_str!("../fixtures/text/parsed_reload/conversion.vro"),
        ),
    ] {
        directory.write(&format!("text/parsed_reload/{path}"), source);
    }
    directory.write(
        "text/parsed_reload/entry.vro",
        include_str!("../fixtures/text/parsed_reload/row_cursor.vro")
            .replace("fn main()", "pub fn exercise()"),
    );
    let binary = directory.build(
        r#"import "traits/once/entry.vro" as owning
import "text/parsed_reload/entry.vro" as document

fn main() {
    owning.exercise()
    document.exercise()
}
"#,
        "distinct-iterator-witnesses",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"release: Owner\nrelease: Owner\n",
        b"",
    );
}

const SHARED_ELEMENTS: &str = include_str!("../fixtures/traits/shared_elements.vro");

fn shared_slice_sources() -> [(&'static str, String); 2] {
    let direct = SHARED_ELEMENTS.replace("iter.elements(list.view())", "list.view()");
    assert_ne!(direct, SHARED_ELEMENTS);
    [("adapter", SHARED_ELEMENTS.into()), ("direct", direct)]
}

#[test]
fn shared_slice_iteration_does_not_acquire_affine_elements() {
    let directory = Directory::new();
    for (name, source) in shared_slice_sources() {
        let binary = directory.build(&source, name);
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"2\n4\n7\n",
            b"",
        );
    }
}

#[test]
fn a_shared_element_returned_from_a_loop_still_protects_the_list() {
    let directory = Directory::new();
    for (name, original) in shared_slice_sources() {
        let source = original.replace(
            "    assert(held.value == 2)\n    list.push(Cell {value: 7})",
            "    list.push(Cell {value: 7})\n    assert(held.value == 2)",
        );
        let site = source
            .lines()
            .position(|line| line.contains("value: 7"))
            .unwrap()
            + 1;
        assert_ne!(source, original);
        let path = directory.write(&format!("{name}.vro"), source);
        reject_file(&path, &format!(":{site}:5: B002: live loan"));
    }
}

#[test]
fn shared_slice_witnesses_keep_the_actual_item_type_and_origin() {
    let directory = Directory::new();
    let source = r#"
import std.iter
import iter.IntoIterator

type View[T, origin data] = ref[data] Slice[T]
trait BorrowFirst {
    type Item
    fn first_item(self: Self) -> Self.Item
}
impl [T, origin data] BorrowFirst for View[T, origin data] {
    type Item = ref[data] T
    fn first_item(self: Self) -> Self.Item { ref self[0] }
}

fn adapt[I: IntoIterator](source: I) -> I.Iter { source.into_iter() }
fn step[I: IntoIterator](cursor: mut I.Iter) -> Option[I.Item] { cursor.next() }

fn first[origin data](view: View[int, origin data]) -> ref[data] int {
    let from_dot = view.first_item()
    let from_qualified = BorrowFirst.first_item(self: view)
    var cursor = adapt(view)
    let from_step = step[View[int, origin data]](mut cursor).unwrap()
    assert(deref from_dot == deref from_qualified)
    from_step
}

fn main() {
    var values = List[int].new()
    values.push(65)
    let held = first(values.view())
    assert(deref held == 65)
    values.push(66)
    assert(values.len() == 2)
}
"#;
    let binary = directory.build(source, "shared-slice-witnesses");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let early = source.replace(
        "    assert(deref held == 65)\n    values.push(66)",
        "    values.push(66)\n    assert(deref held == 65)",
    );
    assert_ne!(early, source);
    let site = early
        .lines()
        .position(|line| line.contains("push(66)"))
        .unwrap()
        + 1;
    let path = directory.write("early-growth.vro", early);
    reject_file(&path, &format!(":{site}:5: B002: live loan"));
}

#[test]
fn shared_slice_heads_are_coherent_and_unspecialized() {
    reject(
        r#"
trait T {}
type View[Item, origin d] = ref[d] Slice[Item]
impl[origin d, Item] T for ref[d] Slice[Item] {}
impl[Item, origin d] T for View[Item, origin d] {}
"#,
        "T001: overlapping trait implementation",
    );
    reject(
        "trait T {}\nimpl[origin d] T for ref[d] Slice[int] {}",
        "T010: specialized trait implementation heads not supported yet",
    );
    reject(
        "trait T {}\nimpl[A,B,origin d] T for ref[d] Slice[A] {}",
        "T001: unconstrained trait implementation parameter",
    );
    let directory = Directory::new();
    directory.write("source.vro", "pub trait T {}");
    let path = directory.write(
        "orphan.vro",
        "import \"source.vro\" as source\nimpl[origin d,Item] source.T for ref[d] Slice[Item] {}",
    );
    reject_file(
        &path,
        "N003: implementation must be in the trait or type's defining module",
    );
}

#[test]
fn mutable_slice_iteration_keeps_disjoint_items_after_the_cursor_and_loop_end() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/traits/mutable_elements.vro");
    let binary = directory.build(source, "mutable-elements");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"22\n21\n34\n",
        b"",
    );
    for (before, edit) in [
        ("    left.value += 1", "    drop(rows.remove(1))"),
        ("    held.value += 6", "    rows.push(Row {value: 40})"),
    ] {
        let rejected = source.replace(before, &format!("{edit}\n{before}"));
        assert_ne!(rejected, source);
        crate::rejected_at(
            &rejected,
            "B002",
            "live loan prevents conflicting storage access",
            edit.trim(),
        );
    }
}

#[test]
fn known_list_cursor_returns_the_actual_head_with_the_continuing_tail() {
    let directory = Directory::new();
    directory.write(
        "owned.vro",
        include_str!("../fixtures/traits/joint_step/owned.vro"),
    );
    let caller = include_str!("../fixtures/traits/joint_step/owned_main.vro");
    let binary = directory.build(caller, "owned-joint-step");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n1\n2\n4\n500\n",
        b"",
    );

    // The last explicit counter read is over, but Drop still uses it.
    let early = caller.replace("    drop(first)", "    m = 90\n    drop(first)");
    let line = early.lines().position(|s| s == "    m = 90").unwrap() + 1;
    let path = directory.write("early-counter-reuse.vro", early);
    reject_file(&path, &format!(":{line}:5: B002: live loan"));
}

#[test]
fn known_split_cursor_returns_a_head_that_survives_two_more_steps() {
    let directory = Directory::new();
    directory.write(
        "split.vro",
        include_str!("../fixtures/traits/joint_step/split.vro"),
    );
    let caller = include_str!("../fixtures/traits/joint_step/split_main.vro");
    let binary = directory.build(caller, "split-joint-step");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n22\n33\n",
        b"",
    );

    let writes = "    deref first += 1\n    deref second += 2\n    deref third += 3";
    assert!(caller.contains(writes));
    for held in writes.lines() {
        let others = writes
            .lines()
            .filter(|&line| line != held)
            .collect::<Vec<_>>()
            .join("\n");
        let early = caller.replace(writes, &format!("{others}\n    rows.push(40)\n{held}"));
        let line = early
            .lines()
            .position(|s| s == "    rows.push(40)")
            .unwrap()
            + 1;
        let path = directory.write("early-split-growth.vro", early);
        reject_file(&path, &format!(":{line}:5: B002: live loan"));
    }
}

#[test]
fn bound_step_none_can_dispose_an_owner_and_leave_a_resumable_cursor() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/traits/joint_step/pause.vro");
    let binary = directory.build(source, "bound-pause");
    for args in [vec![], vec!["idle"]] {
        expect(
            &Command::new(&binary).args(args).output().unwrap(),
            0,
            b"2\n0\n1\n3\n2\n1\n3\n",
            b"",
        );
    }

    crate::rejected_at(
        r#"
import std.iter.Iterator
struct Cursor[origin data] { remaining: Option[mut[data] int] }
impl[origin data] Iterator for Cursor[origin data] {
    type Item = mut[data] int
    fn next(self) {
        let parent = replace(mut self.remaining, None)?
        let child = mut deref parent
        self.remaining = Some(parent)
        Some(child)
    }
}
"#,
        "B002",
        "live loan",
        "self.remaining = Some(parent)",
    );
}

#[test]
fn bound_step_flow_checks_residual_cleanup_and_excludes_other_receiver_uses() {
    let setup = r#"
import std.iter.Iterator
fn enabled() -> bool { false }
fn gate() -> Option[int] { .None }
"#;
    let relay = |body: &str| {
        format!("{setup}fn step[I: Iterator](cursor: mut I) -> Option[I.Item] {{\n{body}\n}}")
    };
    vero::check_source(&relay(
        "if enabled() { return cursor.next() }\nlet result = cursor.next()\nresult",
    ))
    .unwrap();
    for (body, operation) in [
        ("let out = cursor.next()\nlet _ = gate()?\nout", "gate()?"),
        (
            "var out = None\nif enabled() { out = cursor.next() }\nif enabled() { out = None }\nout",
            "out = None }",
        ),
    ] {
        crate::rejected_at(
            &relay(body),
            "T010",
            "unknown family destruction",
            operation,
        );
    }
    crate::rejected_at(
        &relay("let _ = ref deref cursor\ncursor.next()"),
        "T010",
        "bound step flow",
        "ref deref cursor",
    );
}

const ONCE_FOR: &str = include_str!("../fixtures/traits/once/for_loop.vro");

#[test]
fn for_uses_canonical_traits_and_unwinds_items_and_cursors() {
    let directory = once_directory();
    // Same names, different behavior. Only the standard trait calls yield.
    directory.write(
        "traits/once/conversion.vro",
        format!(
            "{ONCE_CONVERSION}\n{}",
            r#"impl [T] Seed[T] {
    pub fn into_iter(self: Seed[T]) -> int { 0 }
}"#
        ),
    );
    directory.write(
        "traits/once/cursor.vro",
        format!(
            "import std.io\n{ONCE_CURSOR}\n{}",
            r#"impl [T] Once[T] {
    pub fn next(self: mut Once[T]) -> Option[T] { None }
}

impl [T] Drop for Once[T] {
    fn drop(self: mut Once[T]) {
        var out = io.stdout()
        out.write_all(b"cursor\n").unwrap()
    }
}"#
        ),
    );
    let formatted = vero::format_source(ONCE_FOR).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    assert!(formatted.contains("'scan: for (var ticket, expected) in"));
    assert!(formatted.contains("for _ in (conversion.Seed.new(1))"));
    assert!(!formatted.contains("$cursor") && !formatted.contains("$iteration"));
    for (name, source) in [("written", ONCE_FOR), ("formatted", &formatted)] {
        let binary = directory.build(source, &format!("traits/once/{name}"));
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"release: Owner\ncursor\ncursor\nrelease: Owner\ncursor\n",
            b"",
        );
    }
}

#[test]
fn blanket_conversion_consumes_the_original_cursor_and_preserves_affine_items() {
    let directory = once_directory();
    let source = include_str!("../fixtures/traits/once/blanket.vro");
    let binary = directory.build(source, "traits/once/blanket");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n111\n22\n122\n133\n",
        b"",
    );
}

#[test]
fn body_projections_use_checked_witnesses_without_adding_call_arguments() {
    let directory = Directory::new();
    let helpers = include_str!("../fixtures/traits/local_projection/helpers.vro");
    let source = include_str!("../fixtures/traits/local_projection/main.vro");
    let path = directory.write("helpers.vro", helpers);
    let binary = directory.build(source, "body-projections");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"85\n85\n14\n6\n0\n",
        b"",
    );
    let declaration = vero::compile(&path)
        .unwrap()
        .inspect(Some("choose"), true)
        .unwrap();
    assert!(!declaration.contains("I.Target"), "{declaration}");

    let invalid = helpers.replace(
        "let token: Phantom[I.Target] = Phantom {}",
        "let _: List[I.Target] = List.new()\n    let token: Phantom[I.Target] = Phantom {}",
    );
    crate::rejected_at(
        &invalid,
        "T001",
        "I.Target does not satisfy the declaration's Sized requirement",
        "List[I.Target]",
    );
}

#[test]
fn body_projection_arguments_close_in_semantic_only_type_terms() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Source { type Target }
type First[A, B] = A
type Callback[T] = for[where T: Copy] fnptr() -> bool
fn yes() -> bool { true }
fn f[I: Source]() {
    let _: fnptr() -> void = f[First[I, I.Target]]
    let pointer: Callback[I.Target] = yes
    let _ = pointer
}
struct Tag {}
impl Source for Tag { type Target = int }
fn main() { f[Tag]() }
"#,
        "body-projection-domains",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn associated_layout_is_proved_when_the_witness_is_formed() {
    let source = r#"
import std.iter.Iterator
struct Cursor[T] { slots: List[T] }
impl[T] Iterator for Cursor[T] {
    type Item = T
    fn next(self) { .None }
}
fn keep[I: Iterator](cursor: I) -> I { cursor }
fn main() { let _ = keep(Cursor[int] {slots: List.new()}) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "traits/associated-layout");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    // Erasing the storage removes the proof of T's layout from the head.
    // Reject at the equation even without a call, or any concrete instance.
    crate::rejected_at(
        source
            .replace("{ slots: List[T] }", "{}")
            .split("fn main")
            .next()
            .unwrap(),
        "T001",
        "T does not satisfy the declaration's Sized requirement",
        "type Item = T",
    );
}

#[test]
fn borrowed_and_callback_associated_types_do_not_require_layout_at_witness_formation() {
    vero::check_source(
        r#"
trait Read {
    type Data
    fn view(self: ref Self, data: ref Self.Data) -> bool
    fn store(self: ref Self, handle: fnptr(Self.Data) -> bool) -> bool
    fn guarded(self: ref Self) -> bool where Self.Data: Sized
}
struct Mark[T] {}
impl[T] Read for Mark[T] {
    type Data = T
    fn view(self, data) { true }
    fn store(self, handle) { true }
    fn guarded(self) { true }
}
fn keep[I: Read](tag: I) -> I { tag }
fn main() { let _ = keep(Mark[Slice[int]] {}) }
"#,
    )
    .unwrap();
}

#[test]
fn a_sized_blanket_requires_evidence_at_a_generic_use() {
    let source = r#"
trait Source {}
trait Target {
    type Value
    fn get(self: ref Self) -> Option[Self.Value]
}
impl[S: Source] Target for S where S: Sized {
    type Value = S
    fn get(self) { .None }
}
fn accepts[T: Target](value: ref T) -> bool { true }
fn checked[T: Source](value: T) -> bool { accepts(ref value) }
struct Tag {}
impl Source for Tag {}
fn main() { let _ = checked(Tag {}) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "traits/sized-blanket");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    reject(
        &source.replace(
            "impl[S: Source] Target for S where S: Sized",
            "type Narrow[T: Sized] = T\nimpl[S: Source] Target for Narrow[S] where int: Copy",
        ),
        "T010: blanket implementations other than one type parameter with one co-owned trait bound and optional Sized",
    );
    crate::rejected_at(
        &source.replace(
            "(value: T) -> bool { accepts(ref value)",
            "(value: ref T) -> bool { accepts(value)",
        ),
        "T001",
        "T does not satisfy the declaration's Target requirement",
        "accepts(value)",
    );
}

#[test]
fn a_method_and_override_share_layout_facts_from_method_bounds() {
    vero::check_source(
        r#"
trait Store {
    fn reserve[J: Iterator](self: ref Self, data: ref J.Item) -> int
}
import std.iter.Iterator
struct Storage {}
impl Store for Storage {
    fn reserve(self, data) {
        let slots: List[J.Item] = List.new()
        slots.len()
    }
}
"#,
    )
    .unwrap();
}

#[test]
fn blanket_coherence_checks_unused_declarations_in_either_order() {
    let definitions = r#"
trait Source {}
trait Target {}
trait Enabled {}
struct Packet[T] { value: T }
impl[T: Enabled] Source for Packet[T] {}
"#;
    let blanket = "impl[S: Source] Target for S {}";
    let specific = "impl[T] Target for Packet[T] {}";
    for (first, second) in [(blanket, specific), (specific, blanket)] {
        // A guarded premise may hold even though no caller in this file
        // instantiates Packet, and the checker must not prefer the specific impl.
        reject(
            &format!("{definitions}\n{first}\n{second}\nfn main() {{}}"),
            "T001: overlapping trait implementation",
        );
    }

    reject(
        r#"
import std.iter.{Iterator, IntoIterator}
impl[T: Iterator] IntoIterator for T {
    type Item = type[T as Iterator].Item
    type Iter = T
    fn into_iter(self) { self }
}
fn main() {}
"#,
        "N003: implementation must be in the trait or type's defining module",
    );
}

#[test]
fn a_projected_error_record_retains_the_writers_actual_backing() {
    let source = r#"
import std.io.Write

struct Sink[origin data] { cause: ByteView[origin data] }
impl[origin data] Write for Sink[origin data] {
    type Error = ByteView[origin data]
    fn write_all(self, input) { Err(self.cause) }
}

struct Metadata { stage: int }
struct Failure[E] { stage: int, cause: E }
fn wrapped[W: Write](metadata: ref Metadata, sink: mut W) -> Result[void, Failure[W.Error]] {
    sink.write_all(b"request") catch cause => {
        return Err(Failure {stage: metadata.stage, cause})
    }
    Ok(())
}

fn main() {
    let meta = Metadata {stage: 1}
    var backing = Bytes.new()
    backing.extend_from_slice(b"refused").unwrap()
    let error = {
        var sink = Sink {cause: backing.view()}
        let Err(error) = wrapped(meta, mut sink) else { return }
        error
    }
    assert(error.stage == 1 and error.cause.at(0) == b'r')
    backing.push(b'!').unwrap()
}
"#;
    vero::check_source(source).unwrap();
    let early = source.replace(
        "    assert(error.stage == 1 and error.cause.at(0) == b'r')\n    backing.push(b'!').unwrap()",
        "    backing.push(b'!').unwrap()\n    assert(error.stage == 1 and error.cause.at(0) == b'r')",
    );
    reject(
        &early,
        "B002: live loan prevents conflicting storage access",
    );

    // Keep the body well-typed for all candidate interfaces. It still
    // invokes the requirement even when the error isn't returned.
    let (headers, _) = source.split_once("    sink.write_all").unwrap();
    let interface = format!(
        "{headers}    let _ = sink.write_all(b\"request\")\n    Ok(())\n}}\nfn main() {{}}\n"
    );
    vero::check_source(&interface).unwrap();
    for (from, to) in [
        ("metadata: ref Metadata", "metadata: mut Metadata"),
        (
            "struct Metadata { stage: int }",
            "struct Metadata { stage: int, view: ByteView[origin static] }",
        ),
        ("stage: int, cause: E", "stage: E, cause: E"),
        ("stage: int, cause: E", "stage: Bytes, cause: E"),
    ] {
        reject(
            &interface.replace(from, to),
            "T010: a writable bound call needs the original opaque receiver slot",
        );
    }
}

#[test]
fn a_projected_progress_error_keeps_the_writer_backing_not_the_request() {
    let source = r#"
import std.io.{ProgressWrite, WriteFailure, WriteStop, write_all_progress}

struct Port[origin data] { reason: ByteView[origin data] }
impl[origin data] ProgressWrite for Port[origin data] {
    type Error = ByteView[origin data]
    fn write_some(self, input) { (0, Err(self.reason)) }
}

fn relay[W: ProgressWrite](input: ByteView, port: mut W) -> Result[void, WriteFailure[W.Error]] {
    write_all_progress(port, input)
}

fn main() {
    var backing = Bytes.new()
    backing.extend_from_slice(b"busy").unwrap()
    var request = Bytes.new()
    request.extend_from_slice(b"request").unwrap()
    let error = {
        var port = Port {reason: backing.view()}
        let Err(failure) = relay(request.view(), mut port) else { return }
        let WriteStop.Sink(error) = failure.cause else { return }
        error
    }
    request.push(b'!').unwrap()
    assert(error.at(0) == b'b')
    backing.push(b'!').unwrap()
}
"#;
    vero::check_source(source).unwrap();
    let early = source.replace(
        "    assert(error.at(0) == b'b')\n    backing.push(b'!').unwrap()",
        "    backing.push(b'!').unwrap()\n    assert(error.at(0) == b'b')",
    );
    reject(
        &early,
        "B002: live loan prevents conflicting storage access",
    );

    let retains_request = source.replace("(0, Err(self.reason))", "(0, Err(input))");
    reject(&retains_request, "B003:");

    let another_requirement = source
        .replace(
            "fn relay[",
            "trait Reset { fn reset(self: mut Self) -> void }\nfn relay[",
        )
        .replace(
            "-> Result[void, WriteFailure[W.Error]] {",
            "-> Result[void, WriteFailure[W.Error]] where W: Reset {",
        )
        .replace(
            "    write_all_progress(port, input)",
            "    port.reset()\n    write_all_progress(port, input)",
        );
    reject(
        &another_requirement,
        "T010: a projected progress receiver only admits its selected writable requirement",
    );
}

#[test]
fn a_blanket_projection_requires_the_declared_trait_and_exact_item_equation() {
    let source = r#"
trait Source { type Item }
trait Decoy { type Item }
trait Target { type Item; type Iter: Source[Item = Self.Item] }
impl[S: Source] Target for S {
    type Item = type[S as Source].Item
    type Iter = S
}
fn main() {}
"#;
    vero::check_source(source).unwrap();
    for (replace, diagnostic) in [
        (
            "type[S as Decoy].Item",
            "T001: no declared trait bound supplies associated type Item",
        ),
        (
            "int",
            "T001: cannot establish equality between associated type Iter.Item and Self.Item",
        ),
    ] {
        let invalid = source.replace("type[S as Source].Item", replace);
        reject(&invalid, diagnostic);
    }
}

#[test]
fn blanket_methods_keep_inherited_projections_separate_from_method_binders() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Source { type Item }
trait Adapt {
    type Entry
    fn echo[J: Source](self: ref Self, witness: ref J, value: J.Item) -> J.Item
}
impl[S: Source] Adapt for S {
    type Entry = type[S as Source].Item
    fn echo(self, witness, value) { value }
}
struct Apple {}
impl Source for Apple { type Item = bool }
struct Pear {}
impl Source for Pear { type Item = int }
fn main() {
    let a = Apple {}
    let p = Pear {}
    assert(a.echo(p, 33) == 33)
    assert(p.echo(a, true))
}
"#,
        "blanket-binders",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn a_new_blanket_premise_does_not_change_an_existing_rigid_projection() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Source {}
trait Target { type Item }
impl[S: Source] Target for S { type Item = int }

fn keep[T: Target](x: T.Item) -> T.Item { x }
fn relay[T: Target](x: T.Item) -> T.Item where T: Source { keep[T](x) }

struct Packet {}
impl Source for Packet {}
fn main() { assert(relay[Packet](14) == 14) }
"#,
        "rigid-blanket-projection",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn rigid_method_lookup_checks_blankets_for_ambiguity_and_type_applications() {
    let source = r#"
trait Source { fn tag(self: ref Self) -> int }
trait Target {
    fn tag(self: ref Self) -> int
    fn echo[J](self: ref Self, value: J) -> J
}
impl[S: Source] Target for S {
    fn tag(self) { 19 }
    fn echo(self, value) { value }
}
struct Packet {}
impl Source for Packet { fn tag(self) { 7 } }

fn read[S: Source](x: ref S) -> int {
    assert(x.echo[int](11) == x.echo(11))
    Target.tag(x)
}
fn main() { assert(read(Packet {}) == 19) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "rigid-blanket-method");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    reject(
        &source.replace("Target.tag(x)", "x.tag()"),
        "T001: ambiguous bound method tag",
    );
}

#[test]
fn exclusive_reference_heads_dispatch_the_exact_qualified_receiver() {
    let forward = r#"
impl[P: Read, origin data] Read for mut[data] P {
    type Item = type[P as Read].Item
    fn read(self) { (deref self).read() }
}
"#;
    let source = r#"
trait Read { type Item; fn read(self: mut Self) -> Option[Self.Item] }
struct Counter { count: int }
impl Counter {
    fn read(self: mut Counter) -> int { 99 }
}
impl Read for Counter {
    type Item = int
    fn read(self) { self.count += 1; Some(self.count) }
}
fn main() {
    var counter = Counter {count: 0}
    {
        let link = mut counter
        assert(link.read() == 99)
    }
    assert(Read.read(mut counter).unwrap() == 1)
    {
        var link = mut counter
        assert(Read.read(mut link).unwrap() == 2)
    }
    assert(counter.count == 2)
}
"#;
    let all = format!("{source}{forward}");
    let directory = Directory::new();
    let binary = directory.build(&all, "exclusive-reference-method");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let duplicate = forward.replace("P", "Q");
    for (first, second) in [(forward, duplicate.as_str()), (duplicate.as_str(), forward)] {
        reject(
            &format!("{source}{first}{second}"),
            "T001: overlapping trait implementation",
        );
    }
    let narrowed = forward.replace(
        "Read for mut[data] P {",
        "Read for mut[data] P where P: Copy {",
    );
    reject(
        &format!("{source}{narrowed}"),
        "exclusive-reference implementations without exactly the same trait bound",
    );
    let idle = forward.replace("(deref self).read()", "let _ = (deref self).read(); None");
    reject(
        &format!("{source}{idle}"),
        "T010: unknown family destruction requires an owned whole value",
    );
    let no_impl = all.replace(
        "    assert(counter.count == 2)",
        "    var value: int = 0; var link = mut value; let _ = Read.read(mut link)",
    );
    reject(
        &no_impl,
        "does not satisfy the declaration's Read requirement",
    );
}

#[test]
fn exclusive_reference_lookup_preserves_shared_adjustment_and_the_selected_self() {
    let source = r#"
trait Shared { fn tag(self: ref Self) -> int }
trait Owned { fn tag(self: Self) -> int }
impl [origin d, T: Owned] Owned for mut[d] T {
    fn tag(self) { 99 }
}
struct Cell { value: int }
impl Shared for Cell {
    fn tag(self) { self.value }
}
trait Echo { type Out; fn echo(self: Self) -> Self.Out }
impl Echo for int {
    type Out = Self
    fn echo(self) { self }
}
impl [origin d, P: Echo] Echo for mut[d] P {
    type Out = Self
    fn echo(self) { self }
}
fn main() {
    var cell = Cell {value: 17}
    {
        let p = ref cell
        let q = ref p
        assert(Shared.tag(q) == 17)
    }
    {
        let link = mut cell
        assert(link.tag() == 17)
    }
    var n = 4
    {
        var p = mut n
        let pp = mut p
        let result: mut mut int = pp.echo()
        deref (deref result) = 8
    }
    assert(n == 8)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "nested-receiver-lookup");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn standard_blanket_conversion_does_not_use_a_traits_spelling_as_its_identity() {
    reject(
        r#"
trait Iterator { type Item; fn next(self: mut Self) -> Option[Self.Item] }
struct Imposter {}
impl Iterator for Imposter {
    type Item = int
    fn next(self) { None }
}
fn main() { for item in (Imposter {}) {} }
"#,
        "T001: no applicable implementation of IntoIterator.into_iter",
    );
}

#[test]
fn for_checks_item_coverage_and_statement_breaks() {
    let directory = once_directory();
    let value_break = ONCE_FOR.replace("break 'scan", "break 'scan 1");
    for (name, source, site, reason) in [
        (
            "partial-pattern",
            r#"import "conversion.vro" as conversion
fn main() { for true in conversion.Seed.new(false) {} }
"#,
            ":2:17: T004:",
            "for pattern must cover every item",
        ),
        (
            "value-break",
            value_break.as_str(),
            ": T001:",
            "break in a for cannot carry a value",
        ),
    ] {
        let path = directory.write(&format!("traits/once/{name}.vro"), source);
        let error = vero::compile(&path)
            .err()
            .unwrap_or_else(|| panic!("{name}: expected an error"));
        assert!(error.contains(site) && error.contains(reason), "{error}");
    }
}

#[test]
fn for_never_substitutes_a_lookalike_or_exposes_its_internal_import() {
    let directory = Directory::new();
    let lookalike = directory.write(
        "lookalike.vro",
        r#"struct Source {}
trait IntoIterator { type Item; type Iter; fn into_iter(self: Self) -> Self.Iter }
impl IntoIterator for Source { type Item = int; type Iter = Source; fn into_iter(self: Source) -> Source { self } }
impl Source { fn next(self: mut Source) -> Option[int] { None } }
fn main() { for item in (Source {}) {} }
"#,
    );
    let error = vero::compile(&lookalike)
        .err()
        .expect("canonical trait required");
    assert!(
        error.contains("T001: no applicable implementation of IntoIterator.into_iter"),
        "{error}"
    );

    directory.write("$iteration.vro", "pub fn helper() {}");
    let import = directory.write("main.vro", "import \"$iteration.vro\"\nfn main() {}");
    let error = vero::compile(&import)
        .err()
        .expect("invalid implicit alias");
    assert!(
        error.contains("N004: import needs an ASCII module identifier"),
        "{error}"
    );
}

#[test]
fn consuming_relay_requires_the_standard_contract_and_original_move() {
    let directory = once_directory();
    let standard = "import std.iter\nimport iter.IntoIterator";
    for (name, imports, body, reason) in [
        (
            "extra-move",
            standard,
            "fn adapt[I: IntoIterator](source: I) -> I.Iter { let other = source; other.into_iter() }",
            "T010: bound method requires a single whole-result relay",
        ),
        (
            "copy",
            standard,
            "fn adapt[I: IntoIterator](source: I) -> I.Iter where I: Copy { source.into_iter() }",
            "T010: bound method requires a single whole-result relay",
        ),
        (
            "lookalike",
            "import std.iter\nimport iter.Iterator\ntrait IntoIterator { type Item; type Iter: Iterator[Item = Self.Item]; fn into_iter(self: Self) -> Self.Iter }",
            "fn adapt[I: IntoIterator](source: I) -> I.Iter { source.into_iter() }",
            "T010: bound method requires a single whole-result relay",
        ),
        (
            "pointer",
            "import \"../../conversion_relay.vro\" as relay\nimport \"conversion.vro\" as conversion",
            "fn main() { let _ = relay.adapt[conversion.Seed[i64]] }",
            "T010: function values of bound method relays are not supported yet",
        ),
    ] {
        let path = directory.write(
            &format!("traits/once/{name}.vro"),
            format!("{imports}\n{body}"),
        );
        reject_file(&path, reason);
    }
}

#[test]
fn projected_receiver_has_the_declared_trait_but_requires_the_exact_item_equation() {
    let source = r#"
import std.iter
import iter.Iterator

trait Convert {
    type Item
    type Other
    type Cursor: Iterator[Item = Self.Item]
}

fn keep[J: Iterator](cursor: J) -> J { cursor }
fn preserve[I: Convert](cursor: I.Cursor) -> I.Cursor { keep(cursor) }
fn step[I: Convert](cursor: mut I.Cursor) -> Option[I.Item] { cursor.next() }
"#;
    vero::check_source(source).unwrap();

    for wrong in [
        source.replace("Option[I.Item]", "Option[I.Other]"),
        source.replace("Iterator[Item = Self.Item]", "Iterator"),
    ] {
        crate::rejected_at(
            &wrong,
            "T010",
            "bound method requires a single whole-result relay on its original receiver",
            "cursor.next()",
        );
    }
}

#[test]
fn an_immediate_none_preserves_the_untouched_receivers_loans() {
    let directory = once_directory();
    let main = r#"fn main() {
    var source = bytes(b"idle: ")
    var cursor = once.Once.new(Ticket {message: source.view(), payload: bytes(b"owner")})
    empty(once.idle(mut cursor))
    let _ = cursor
    source.set(0, b'I')
}
"#;
    let (shared, _) = ONCE_CALLER.split_once("fn main()").unwrap();
    let binary = directory.build(&format!("{shared}{main}"), "traits/once/idle-cursor");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"idle: owner\n",
        b"",
    );
    let early = main.replace(
        "    let _ = cursor\n    source.set(0, b'I')",
        "    source.set(0, b'I')\n    let _ = cursor",
    );
    let path = directory.write("traits/once/idle-early.vro", format!("{shared}{early}"));
    let error = vero::compile(&path)
        .err()
        .expect("untouched cursor retains its ticket");
    assert!(error.contains("B002: live loan"), "{error}");
    assert!(error.contains("source.set(0, b'I')"), "{error}");
}

const SHARED_BOUND_HELPER: &str = include_str!("../fixtures/traits/bound_shared/measure.vro");

#[test]
fn shared_bound_calls_compose_with_names_defaults_and_argument_exit() {
    let directory = Directory::new();
    directory.write("measure.vro", SHARED_BOUND_HELPER);
    let binary = directory.build(
        include_str!("../fixtures/traits/bound_shared/main.vro"),
        "shared-bound-calls",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n31\n32\n7\n20\n31\n32\n20\n20\n64\nABC",
        b"",
    );
}

#[test]
fn shared_bound_calls_preserve_prepared_loans_and_requirement_origins() {
    let competing = format!(
        "{SHARED_BOUND_HELPER}\n{}",
        r#"fn invalid[T: Weight](rule: ref T, bonus: ref int) -> int {
    var input = Bytes.new()
    rule.weight(input.view(), {
        input.push(90).unwrap()
        bonus
    })
}"#
    );
    crate::rejected_at(
        &competing,
        "B002",
        "overlapping call arguments violate exclusive access",
        "input.push(90)",
    );
    let static_input = r#"
trait Pinned {
    fn stable[origin data](self: ref Self, input: ByteView[origin data]) -> int where origin data:static
}
fn valid[T: Pinned](rule: ref T) -> int { rule.stable(b"static") }
"#;
    vero::check_source(static_input).unwrap();
    let short = format!(
        "{static_input}\nfn invalid[T: Pinned](rule: ref T, input: ByteView) -> int {{ rule.stable(input) }}"
    );
    crate::rejected_at(
        &short,
        "B003",
        "borrow does not outlive the required origin",
        "rule.stable(input)",
    );
}

#[test]
fn shared_bound_call_results_keep_the_declared_view_input() {
    for (label, source, stdout, last_use, grow) in [
        (
            "borrowed-text",
            include_str!("../fixtures/traits/bound_shared/borrowed_text.vro"),
            "é\néBC".as_bytes(),
            "    print_view(saved.as_bytes())?",
            "    source.append(\"C\")",
        ),
        (
            "borrowed-error",
            include_str!("../fixtures/traits/bound_shared/borrowed_error.vro"),
            &b"one\ntwo\nok\nE\nA\none\nW\nA\nABC"[..],
            "    match refused {",
            "    source.push(67).unwrap()",
        ),
    ] {
        let directory = Directory::new();
        let binary = directory.build(source, label);
        expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");

        assert_eq!(source.matches(grow).count(), 1);
        assert_eq!(source.matches(last_use).count(), 1);
        let early = source
            .replace(&format!("{grow}\n"), "")
            .replace(last_use, &format!("{grow}\n{last_use}"));
        crate::rejected_at(
            &early,
            "B002",
            "live loan prevents conflicting storage access",
            grow.trim(),
        );
    }
}

#[test]
fn shared_bound_calls_apply_only_written_method_origin_slots() {
    let text = include_str!("../fixtures/traits/bound_shared/borrowed_text.vro");
    let call = "rule.trim(input, hint)";
    assert_eq!(text.matches(call).count(), 1);
    assert_eq!(text.matches("fn trim[origin data]").count(), 2);
    let phantom = text.replace("fn trim[origin data]", "fn trim[origin mark, origin data]");
    let fixed = phantom.replace(call, "rule.trim[origin static, origin data](input, hint)");
    let directory = Directory::new();
    let binary = directory.build(&fixed, "bound-explicit-origins");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        "é\néBC".as_bytes(),
        b"",
    );

    for written in ["[]", "[origin _]"] {
        let inferred = text.replace(call, &format!("rule.trim{written}(input, hint)"));
        vero::check_source(&inferred).unwrap();
    }
    crate::rejected_at(
        &phantom.replace(call, "rule.trim[origin _, origin data](input, hint)"),
        "T001",
        "ambiguous application origin argument",
        "rule.trim[origin _, origin data](input, hint)",
    );
    crate::rejected_at(
        &text.replace(call, "rule.trim[origin data, origin data](input, hint)"),
        "T001",
        "wrong number of declaration arguments",
        "rule.trim[origin data, origin data](input, hint)",
    );
    crate::rejected_at(
        &text.replace(call, "rule.trim[origin static](input, hint)"),
        "B003",
        "borrow does not outlive the required origin",
        "rule.trim[origin static](input, hint)",
    );
}

#[test]
fn shared_bound_view_results_do_not_open_opaque_receiver_suppliers() {
    let concrete = r#"
trait Rule {
    fn pick[origin data](self: ref Self, input: ByteView[origin data]) -> ByteView[origin data] where Self: origin data
}
struct Holds[origin config] { hidden: ByteView[origin config] }
impl [origin config] Rule for Holds[origin config] {
    fn pick[origin data](self: ref Holds[origin config], input: ByteView[origin data]) -> ByteView[origin data] where Holds[origin config]: origin data {
        self.hidden
    }
}
"#;
    vero::check_source(concrete).unwrap();
    let opaque = format!(
        "{concrete}\n{}",
        r#"fn pick[W: Rule, origin data](rule: ref W, input: ByteView[origin data]) -> ByteView[origin data] where W: origin data {
    rule.pick(input)
}"#,
    );
    crate::rejected_at(
        &opaque,
        "T010",
        "bound method requires a single whole-result relay on its original receiver",
        "rule.pick(input)",
    );

    let source = include_str!("../fixtures/traits/bound_shared/borrowed_text.vro");
    let wrong = source.replace("input.slice(0, self.width)", "hint.slice(0, self.width)");
    assert_ne!(wrong, source);
    crate::rejected_at(
        &wrong,
        "B003",
        "borrow does not outlive the required origin",
        "hint.slice(0, self.width)",
    );
}

#[test]
fn write_associated_error_retains_writer_backing_not_request() {
    let source = include_str!("../fixtures/traits/write/associated_error.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "write-associated-error");
    expect(&Command::new(binary).output().unwrap(), 0, b"A\nAB", b"");

    let early = source.replace(
        "    print_view(message)?\n    print_view(b\"\\n\")?\n    source.push(66).unwrap()",
        "    source.push(66).unwrap()\n    print_view(message)?\n    print_view(b\"\\n\")?",
    );
    assert_ne!(early, source);
    crate::rejected_at(
        &early,
        "B002",
        "live loan prevents conflicting storage access",
        "source.push(66)",
    );
}

#[test]
fn bound_relay_selects_the_exact_trait_and_inverts_implementation_binders() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/traits/bound/permutation.vro"),
        "bound-permutation",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn bound_relay_checks_its_whole_effect_and_the_overrides_public_origins() {
    let directory = Directory::new();
    directory.write("cursor.vro", ONCE_CURSOR);
    for (case, suffix, diagnostic) in [
        (
            "unused-two-calls",
            "fn pull[I: Iterator](cursor: mut I) -> Option[I.Item] { let _ = cursor.next(); cursor.next() }",
            "T010: unknown family destruction requires an owned whole value",
        ),
        (
            "pointer-loses-protocol",
            "fn main() { let _ = once.pull_bound[once.Once[i64]] }",
            "T010: function values of bound method relays are not supported yet",
        ),
    ] {
        let source = format!("import \"cursor.vro\" as once\nimport once.Iterator\n{suffix}");
        reject_file(&directory.write(&format!("{case}.vro"), source), diagnostic);
    }
    crate::rejected_at(
        include_str!("../fixtures/traits/bound/slot_borrow.vro"),
        "B003",
        "borrow does not outlive the required origin",
        "ref self.value",
    );
}

#[test]
fn associated_item_keeps_its_backing_live_through_drop() {
    let directory = once_directory();
    let after_drop = "    let _ = ticket\n    source.set(0, b'R')";
    let choice = format!(
        "if extracted {{\n            {PROJECTED_STEP}\n        }} else {{\n            cursor.next()\n        }}"
    );
    assert!(ONCE_CALLER.contains(after_drop) && ONCE_CALLER.contains(&choice));
    for (route, pull) in [
        ("direct", "cursor.next()"),
        ("concrete", "once.pull(mut cursor)"),
        ("bound", "once.pull_bound(mut cursor)"),
        ("projected", PROJECTED_STEP),
    ] {
        let early_write = ONCE_CALLER
            .replace(&choice, pull)
            .replace(after_drop, "    source.set(0, b'R')\n    let _ = ticket");
        let path = directory.write(&format!("traits/once/live-{route}.vro"), early_write);
        let error = vero::compile(&path)
            .err()
            .expect("expected checker rejection");
        assert!(error.contains("B002: live loan"), "{error}");
        assert!(error.contains("source.set(0, b'R')"), "{error}");
    }
}

#[test]
fn associated_bounds_require_the_right_trait_and_equation_even_when_unused() {
    let directory = once_directory();
    // Replacing the canonical required trait with an equally spelled
    // unrelated one must not recognize the cursor's standard Iterator impl.
    let local_protocol = ONCE_CONVERSION.replace(
        "pub import iter.IntoIterator",
        "trait IntoIterator { type Item; type Iter: Iterator[Item = Self.Item]; fn into_iter(self: Self) -> Self.Iter }",
    );
    let wrong_trait = local_protocol.replace(
        "import std.iter",
        "trait Iterator { type Item; fn next(self: mut Self) -> Option[Self.Item] }",
    );
    reject_file(
        &directory.write("traits/once/wrong-trait.vro", wrong_trait),
        "T001: associated type Iter does not implement Iterator",
    );
    let wrong_item = ONCE_CONVERSION.replace("type Item = T", "type Item = bool");
    // The cursor implements Iterator. The associated equality, not the
    // nominal trait bound alone, rules out a different Item.
    vero::compile(
        &directory.write(
            "traits/once/no-equality.vro",
            local_protocol
                .replace("import std.iter", "import std.iter\nimport iter.Iterator")
                .replace("type Item = T", "type Item = bool")
                .replace("Iterator[Item = Self.Item]", "Iterator"),
        ),
    )
    .unwrap();
    reject_file(
        &directory.write("traits/once/wrong-item.vro", wrong_item),
        "T001: associated type Iter.Item does not match Self.Item",
    );
}

#[test]
fn associated_bounds_resolve_forward_witnesses_and_substitute_aliases_and_binders() {
    let source = r#"
trait Convert { type Iter: Step[Item = Self.Item]; type Item }
struct Source[origin a, origin b, X, Y] {
    first: (ByteView[origin a], X),
    second: (ByteView[origin b], Y),
}
impl[origin a, origin b, X, Y] Convert for Source[origin a, origin b, X, Y] {
    type Iter = CursorAlias[origin a, origin b, X, Y]
    type Item = (Y, ByteView[origin a])
}
type CursorAlias[origin a, origin b, X, Y] = Cursor[origin b, origin a, Y, X]
trait Step { type Item }
struct Cursor[origin a, origin b, V, W] {
    first: (ByteView[origin a], V),
    second: (ByteView[origin b], W),
}
impl[origin p, origin q, G, H] Step for Cursor[origin q, origin p, H, G] {
    type Item = (H, ByteView[origin p])
}
"#;
    vero::check_source(source).unwrap();
    reject(
        &source.replace(
            "type Item = (Y, ByteView[origin a])",
            "type Item = (Y, ByteView[origin b])",
        ),
        "B003: associated type Iter.Item does not match Self.Item",
    );
    reject(
        &source.replace(
            "type Item = (Y, ByteView[origin a])",
            "type Item = (X, ByteView[origin a])",
        ),
        "T001: associated type Iter.Item does not match Self.Item",
    );
}

#[test]
fn associated_bound_names_are_checked_at_the_trait_declaration() {
    for (source, expected) in [
        (
            "trait Step { type Item }\ntrait Convert { type Iter: Step[Missing = Self.Item]; type Item }",
            "N002: unknown associated type Missing in bound",
        ),
        (
            "trait Step { type Item }\ntrait Convert { type Iter: Step[Item = Self.Missing] }",
            "N002: unknown associated type Missing",
        ),
        (
            "trait Step { type Item }\ntrait Convert { type Iter: Step[Item = Self.Item, Item = Self.Item]; type Item }",
            "N001: duplicate associated equality in bound",
        ),
        (
            "trait Step { type Item }\ntrait Convert { type Iter: Step[Item = int] }",
            "T010: only Self member projections are supported in associated equalities",
        ),
        (
            "trait Step {}\npub trait Convert { type Iter: Step }",
            "N003: public associated bound names a private trait",
        ),
        (
            "struct Step {}\ntrait Convert { type Iter: Step }",
            "T001: associated bound must name a trait",
        ),
    ] {
        reject(source, expected);
    }
}

#[test]
fn trait_declarations_and_even_unused_implementations_are_checked() {
    for (source, diagnostic) in [
        (
            "trait Broken { fn get(self: ref Self) -> Self.Missing }",
            "N002: unknown associated type",
        ),
        (
            "trait Broken { type Item; type Item }",
            "N001: duplicate or reserved trait member",
        ),
        (
            "trait T { type Item }\nstruct A { value: int }\nimpl T for A {}",
            "T001: missing associated type Item",
        ),
        (
            "trait T { fn get(self: Self) -> int }\nstruct A { value: int }\nimpl T for A {}",
            "T001: missing trait method get",
        ),
        (
            r#"
trait T { type Item; fn get(self: Self) -> Self.Item }
struct A { value: int }
impl T for A { type Item = bool; fn get(self: Self) -> int { self.value } }
"#,
            "T001: method get does not match the trait signature",
        ),
        (
            r#"
trait T { fn get[origin call](self: ref[call] Self) -> int }
struct A { value: int }
impl T for A {
    fn get[origin call](self: ref[call] Self) -> int where origin call: static { self.value }
}
"#,
            "T001: trait method implementation adds an input requirement",
        ),
        (
            r#"
trait T { type Item }
struct A[origin d] { s: TextView[origin d] }
type Forever[origin d] = TextView[origin d] where origin d: static
impl[origin d] T for A[origin d] { type Item = Forever[origin d] }
"#,
            "B003: output well-formedness requires an origin outlives bound",
        ),
        (
            r#"
trait T { type Item }
struct A[origin d] { s: TextView[origin d] }
type Alias[origin d] = A[origin d]
impl[origin d] T for A[origin d] { type Item = int }
impl[origin a] T for Alias[origin a] { type Item = bool }
"#,
            "T001: overlapping trait implementation",
        ),
        (
            "trait T {}\nstruct A { value: int }\nimpl[origin a] T for A {}",
            "T001: unconstrained trait implementation parameter",
        ),
        (
            "trait T {}\nstruct Holder[A: T] { value: A }",
            "T010: only unapplied trait requirements on function type parameters are supported yet",
        ),
        (
            r#"
trait Project { type Item }
type Repeatable[T: Copy] = T
struct Slot[T] { value: T }
impl[T] Project for Slot[T] { type Item = Repeatable[T] }
"#,
            "T001: T does not satisfy the declaration's Copy requirement",
        ),
        (
            r#"
trait Project { type Item }
struct Slot[L,R] { left: L, right: R }
type Alias[R,L] = Slot[L,R]
impl[A,B] Project for Slot[A,B] { type Item = B }
impl[R,L] Project for Alias[R,L] { type Item = R }
"#,
            "T001: overlapping trait implementation",
        ),
        (
            "trait T {}\nstruct A[L,R] { left: L, right: R }\nimpl[B] T for A[B,B] {}",
            "T010: specialized trait implementation heads not supported yet",
        ),
        (
            "trait T {}\nstruct A[L] { value: L }\nimpl[B,Extra] T for A[B] {}",
            "T001: unconstrained trait implementation parameter",
        ),
        (
            r#"
trait Step { type Item; fn next(self: mut Self) -> Option[Self.Item] }
struct Slot[T] { pending: Option[T] }
impl[T] Step for Slot[T] {
    type Item = T
    fn next(self: mut Self) -> Option[Self.Item] { self.pending }
}
fn main() {
    var slot = Slot {pending: Some(42)}
    let _ = slot.next()
}
"#,
            "B001: cannot extract ownership from borrowed storage",
        ),
    ] {
        reject(source, diagnostic);
    }
}

#[test]
fn associated_equations_can_use_bounds_from_reordered_nominal_arguments() {
    let directory = Directory::new();
    let path = directory.write(
        "reordered.vro",
        r#"
trait Project { type Item; fn item(self: ref Self) -> Self.Item }
type Repeatable[T: Copy] = T
struct Slot[Marker,Value: Copy] { marker: Marker, value: Value }
type Swapped[V: Copy,M] = Slot[M,V]
impl[V,M] Project for Swapped[V,M] {
    type Item = Repeatable[V]
    fn item(self: ref Self) -> Self.Item { self.value }
}
fn read[Tag,T: Copy](slot: ref Slot[Tag,T]) -> T { slot.item() }
fn main() {
    let slot = Slot {marker: true, value: 42}
    assert(read(slot) == 42)
}
"#,
    );
    vero::compile(&path).unwrap_or_else(|error| panic!("{error}"));
}

const INHERITED_RESULT: &str = r#"
type Phantom[origin unused] = int
trait Pick {
    fn pick[origin chosen](self: ref Self, ghost: Phantom[origin _], selected: ref[chosen] int, other: ref int, offset: int = 2) -> ref[chosen] int
}
struct Selector { value: int }
impl Pick for Selector {
    fn pick[origin held](self: ref Self, ghost: Phantom[origin _], chosen: ref[held] int, ignored: ref int, extra: int) {
        assert(self.value + deref ignored + extra + ghost == 10)
        chosen
    }
}
fn main() {
    let selector = Selector {value: 3}
    var chosen = 17
    var spare = 4
    let held = selector.pick(other: spare, ghost: 1, selected: chosen)
    spare = 7
    assert(deref held == 17 and spare == 7)
    chosen = 8
    assert(chosen == 8)
}
"#;

#[test]
fn inherited_trait_signatures_keep_named_and_fresh_origins_and_defaults() {
    let directory = Directory::new();
    let explicit = "fn pick[origin held](self: ref Self, ghost: Phantom[origin _], chosen: ref[held] int, ignored: ref int, extra: int)";
    assert!(INHERITED_RESULT.contains(explicit));
    for (name, header) in [
        ("typed", explicit),
        ("bare", "fn pick(self, ghost, chosen, ignored, extra)"),
        // The omitted alias argument introduces a fresh origin even though
        // its expanded type is just int. The written input after it still
        // gets its own origin. The result names the inherited method binder.
        (
            "mixed",
            "fn pick(self, ghost, chosen: ref[chosen] int, ignored: ref int, extra) -> ref[chosen] int",
        ),
    ] {
        let source = INHERITED_RESULT.replace(explicit, header);
        let binary = directory.build(&source, name);
        expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
        let early = source.replace(
            "    assert(deref held == 17 and spare == 7)\n    chosen = 8",
            "    chosen = 8\n    assert(deref held == 17 and spare == 7)",
        );
        assert_ne!(early, source);
        let line = early
            .lines()
            .position(|line| line == "    chosen = 8")
            .unwrap()
            + 1;
        let path = directory.write(&format!("{name}-early.vro"), early);
        reject_file(&path, &format!(":{line}:5: B002: live loan"));
    }
}

#[test]
fn a_bare_receiver_inherits_reference_access_but_plain_functions_still_require_types() {
    let source = include_str!("../fixtures/traits/inherited_signature.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "bare");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let wrong = source.replace("fn step(self) {", "fn step(self) -> void {");
    assert_ne!(wrong, source);
    reject(
        &wrong,
        "T001: method step does not match the trait signature",
    );
    reject("fn action(input) {}", "expected ':' after parameter name");
    reject(
        "trait Source { fn next(self) }",
        "expected ':' after parameter name",
    );
    reject(
        "struct A {}\nimpl A { fn next(self) {} }",
        "expected ':' after parameter name",
    );
}

#[test]
fn inherited_method_origin_does_not_capture_an_implementation_origin_of_the_same_name() {
    let directory = Directory::new();
    let source = r#"
trait Pick {
    fn pick[origin data](self: ref Self, selected: ref[data] int) -> ref[data] int
}
struct Selector[origin data] { limit: ref[data] int }
impl[origin data] Pick for Selector[origin data] {
    fn pick(self, chosen) {
        let limit: ref[data] int = self.limit
        assert(deref chosen > deref limit)
        chosen
    }
}
fn main() {
    let chosen = 17
    let held = {
        let limit = 3
        let selector = Selector {limit: ref limit}
        selector.pick(selected: chosen)
    }
    assert(deref held == 17)
}
"#;
    let binary = directory.build(source, "independent-origins");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn inherited_results_do_not_relax_override_contracts() {
    let written = "extra: int) {";
    for (replacement, expected) in [
        (
            "extra: int) -> void {",
            "T001: method pick does not match the trait signature",
        ),
        (
            "extra: int) where origin held: static {",
            "T001: trait method implementation adds an input requirement",
        ),
        (
            "extra: int, unexpected: int) {",
            "T001: method pick does not match the trait signature",
        ),
        (
            "extra = 2) {",
            "T010: trait implementations and Drop hooks cannot declare parameter defaults",
        ),
    ] {
        let source = INHERITED_RESULT.replace(written, replacement);
        assert_ne!(source, INHERITED_RESULT);
        reject(&source, expected);
    }
    let wrong_body = INHERITED_RESULT.replace("        chosen\n", "        ignored\n");
    assert_ne!(wrong_body, INHERITED_RESULT);
    reject(&wrong_body, "B003:");
}

#[test]
fn trait_method_origin_arguments_use_the_ordinary_receiver_contract() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Peek {
    fn peek[origin call](self: ref[call] Self) -> ref[call] int
}
struct Cell { value: int }
impl Peek for Cell {
    fn peek[origin a](self: ref[a] Self) -> ref[a] int { ref self.value }
}
fn read[origin a](cell: ref[a] Cell) -> ref[a] int {
    cell.peek[origin a]()
}
fn main() {
    let cell = Cell {value: 42}
    assert(deref read(cell) == 42)
}
"#,
        "origins",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn a_third_module_cannot_implement_a_foreign_trait_for_a_type_alias() {
    let directory = Directory::new();
    directory.write("source.vro", "pub trait T { type Item }");
    directory.write("nominal.vro", "pub struct A { value: int }");
    let path = directory.write(
        "orphan.vro",
        r#"
import "source.vro" as source
import "nominal.vro" as nominal
type Alias = nominal.A
impl source.T for Alias { type Item = int }
"#,
    );
    reject_file(
        &path,
        "N003: implementation must be in the trait or type's defining module",
    );
}

const CONDITIONAL_MEASURE: &str = include_str!("../../examples/basics/conditional_measure.vro");

#[test]
fn guarded_trait_membership_forwards_and_reaches_native_instances() {
    let directory = Directory::new();
    let binary = directory.build(CONDITIONAL_MEASURE, "conditional");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n9\n5\n5\n",
        b"",
    );
}

#[test]
fn a_matching_head_does_not_prove_guarded_trait_membership() {
    let definitions = CONDITIONAL_MEASURE.split_once("fn main() {").unwrap().0;
    for (suffix, expected) in [
        (
            "fn check(item: ref Tagged[Bytes, bool]) -> int { report(item) }",
            "Tagged[Bytes, bool] does not satisfy the declaration's Measure requirement",
        ),
        (
            "fn check(item: ref Tagged[Bytes, bool]) -> int { Measure.measure(item) }",
            "Bytes does not satisfy the declaration's Measure requirement",
        ),
        (
            "fn check(item: ref Tagged[Bytes, bool]) -> int { item.measure() }",
            "Bytes does not satisfy the declaration's Measure requirement",
        ),
        (
            "fn check() { let _: fnptr(ref Tagged[Bytes, bool]) -> int = report[Tagged[Bytes, bool]] }",
            "Tagged[Bytes, bool] does not satisfy the declaration's Measure requirement",
        ),
        (
            "trait View { type Item: Measure }\nstruct Holder {}\nimpl View for Holder { type Item = Tagged[Bytes, bool] }",
            "associated type Item does not implement Measure",
        ),
        (
            "struct Count[T] { value: T }\nimpl[T: Copy] Measure for Count[T] { fn measure(self) { 3 } }",
            "does not satisfy the declaration's Copy requirement",
        ),
        (
            "impl[T, Tag] Measure for Tagged[T, Tag] { fn measure(self) { 2 } }",
            "overlapping trait implementation",
        ),
        (
            "trait Private {}\npub struct Public[T] { value: T }\nimpl[T: Private] Measure for Public[T] { fn measure(self) { 0 } }",
            "N003: public contract names private trait Private",
        ),
        (
            "trait Related { type Item }\nimpl[T: Measure, Tag] Related for Tagged[T, Tag] { type Item = T }",
            "T010: trait guards outside nominal implementations of traits without associated types",
        ),
        (
            "trait Reliable {}\ntrait Mark {}\nstruct Note[T] { value: T }\nimpl[T: Measure] Mark for Note[T] where T: Reliable {}\nfn use_mark[T: Mark](item: ref T) {}\nfn check(item: ref Note[Reading]) { use_mark(item) }",
            "Note[Reading] does not satisfy the declaration's Mark requirement",
        ),
    ] {
        reject(&format!("{definitions}\n{suffix}"), expected);
    }

    let directory = Directory::new();
    let allowed = directory.write(
        "view.vro",
        format!("{definitions}\ntrait View {{ type Item: Measure }}\nstruct Holder {{}}\nimpl View for Holder {{ type Item = Tagged[Reading, bool] }}"),
    );
    vero::compile(&allowed).expect("the associated witness meets its guard");
}

#[test]
fn inactive_guarded_methods_do_not_compete_with_applicable_methods() {
    let definitions = CONDITIONAL_MEASURE.split_once("fn main() {").unwrap().0;
    let overlap = format!(
        "{definitions}\n{}",
        r#"
trait Other {
    fn measure(self: ref Self) -> int
}
impl[T, Tag] Other for Tagged[T, Tag] {
    fn measure(self) { 2 }
}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            "{overlap}\n{}",
            r#"
fn main() {
    let item = Tagged[Bytes, bool] {reading: Bytes.new()}
    print_int(item.measure()).unwrap()
}
"#
        ),
        "inactive",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"2\n", b"");
    reject(
        &format!(
            "{overlap}\nfn check(item: ref Tagged[Reading, bool]) -> int {{ item.measure() }}"
        ),
        "ambiguous trait method measure",
    );
}

fn reject(source: &str, expected: &str) {
    let directory = Directory::new();
    reject_file(&directory.write("invalid.vro", source), expected);
}

fn reject_file(path: &std::path::Path, expected: &str) {
    let error = vero::compile(path)
        .err()
        .expect("expected checker rejection");
    assert!(error.contains(expected), "expected {expected}, got {error}");
}
