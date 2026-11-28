use crate::support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn empty_constructors_use_applied_type_prefixes_and_ordinary_function_values() {
    let source = r#"
struct Token { id: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.id) }
}
type Bag = List[Token]
type Buffer = Bytes
fn empty[T]() -> List[T] { List[T].new() }
fn main() {
    let make: fnptr() -> Bag = empty[Token]
    let buffer: fnptr() -> Buffer = Buffer.new
    assert(buffer().len() == 0)
    assert(List[never].new().len() == 0)
    let vacant = Bag.new()
    assert(vacant.len() == 0)
    var active = make()
    assert(active.len() == 0)
    active.push(Token { id: 42 }).unwrap()
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "constructors");
    expect(&Command::new(binary).output().unwrap(), 0, b"42\n", b"");

    for name in ["list", "bytes", "_list_new", "_bytes_new"] {
        let source = format!("fn main(){{ let _ = {name}() }}");
        let error = vero::check_source(&source)
            .err()
            .expect("no free constructor");
        assert_eq!(error.code, "N002", "{error:?}");
        assert!(error.message.contains(name), "{error:?}");
    }
}

#[test]
fn bytes_reservation_uses_ordinary_receivers_counts_and_result_obligations() {
    for source in [
        "fn main()->i64{var b=Bytes.new();let _=b.reserve(8);0}",
        "import std.alloc\nfn grow[origin a](b:mut[a] Bytes)->Result[void,alloc.AllocationError]{b.reserve(8)}\nfn main()->Result[void,alloc.AllocationError]{var b=Bytes.new();grow(mut b)}",
        "import std.alloc\ntype Buffer=Bytes\nfn main()->Result[void,alloc.AllocationError]{var b=Bytes.new();Buffer.reserve(mut b,0)}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for constructor in ["Bytes.new()", "List[u8].new()"] {
        let source = format!("fn main(){{var storage={constructor};let _=storage.try_reserve(0)}}");
        let error = vero::check_source(&source).err().expect("retired method");
        assert_eq!(error.code, "N002", "{error:?}");
        assert!(error.message.contains("try_reserve"), "{error:?}");
    }
    // Reservation requires exclusive access even when it would do no work or
    // fail at runtime. A body/constant-specific exception must not bypass loans.
    for (source, code) in [
        (
            "fn main()->i64{let b=Bytes.new();let _=b.reserve(0);0}",
            "B",
        ),
        (
            "fn main()->i64{var b=Bytes.new();let v=b.view();let _=b.reserve(int.MAX);i64.from(v.len())}",
            "B",
        ),
        (
            "fn main()->i64{var b=Bytes.new();let r=ref b;let _=r.reserve(0);0}",
            "B",
        ),
        (
            "fn main()->i64{var b=Bytes.new();let n:i64=8;let _=b.reserve(n);0}",
            "T",
        ),
        ("fn main()->i64{var b=Bytes.new();b.reserve(0);0}", "T003"),
        (
            "fn main()->i64{var b=Bytes.new();let _=Bytes[origin static].reserve(b,0);0}",
            "T",
        ),
        (
            "fn main()->i64{var b=Bytes.new();let _=_bytes_try_reserve(b,8);0}",
            "N",
        ),
        (
            "import std.alloc\nfn main()->i64{var b=Bytes.new();let _=alloc._bytes_try_reserve(b,8);0}",
            "N",
        ),
        (
            "import std.alloc\nfn main()->i64{var b=Bytes.new();let _=alloc._bytes_try_extend(b,b\"x\");0}",
            "N002",
        ),
        (
            "import std.alloc\nfn main()->i64{var b=Bytes.new();let _=alloc._bytes_try_push(b,65);0}",
            "N002",
        ),
        (
            "impl Bytes{fn reserve(self:mut Bytes,n:int)->void{let _=n}}\nfn main()->i64{0}",
            "T",
        ),
        (
            "type Buffer=Bytes\nimpl Buffer{fn extra(self:Buffer)->void{}}\nfn main()->i64{0}",
            "N",
        ),
    ] {
        let error = vero::check_source(source).err().expect(source);
        assert!(error.code.starts_with(code), "{source}\n{error:?}");
    }
}

#[test]
fn native_bytes_reservation_preserves_contents_and_propagates_structured_errors() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/allocation/native_bytes_reservation_preserves_contents_and_propagates_structured_errors.vro"),
        "bytes-reservation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        1,
        b"0\nABC3\nABCD99\n",
        b"std::alloc.AllocationError.CapacityOverflow\n",
    );
}

#[test]
fn allocation_library_identity_is_shared_and_its_intrinsic_cannot_be_forged() {
    let directory = Directory::new();
    directory.write(
        "grow.vro",
        "import std.alloc as memory\npub fn grow(b:mut Bytes)->Result[void,memory.AllocationError]{b.reserve(1)}",
    );
    let binary = directory.build(
        "import std.alloc\nimport \"grow.vro\" as grow\nfn main()->Result[void,alloc.AllocationError]{var b=Bytes.new();grow.grow(mut b)}",
        "allocation-identity",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    directory.write(
        "std/alloc.vro",
        "pub fn reserve(b:mut Bytes,n:int)->i64{_bytes_try_reserve(b,n)}",
    );
    let main = directory.write(
        "forged.vro",
        "import \"std/alloc.vro\" as alloc\nfn main()->i64{0}",
    );
    let error = vero::compile(&main)
        .err()
        .expect("file names cannot grant trust");
    assert!(error.contains("N002"), "{error}");
    assert!(error.contains("_bytes_try_reserve"), "{error}");
}

#[test]
fn bytes_bulk_append_reserves_first_copies_in_order_and_rejects_overlap() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/allocation/bytes_bulk_append_reserves_first_copies_in_order_and_rejects_overlap.vro"),
        "bytes-bulk-append",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ABC3\n0\nXY2\n7\n",
        b"",
    );
    for (source, code) in [
        (
            "fn main()->i64{let b=Bytes.new();let _=match b.extend_from_slice(b\"x\"){Ok(unit)=>{0},Err(error)=>{0}};0}",
            "B",
        ),
        (
            "fn main()->i64{var b=Bytes.new();b.push(65).unwrap();let view=b.view();let _=match b.extend_from_slice(view){Ok(unit)=>{0},Err(error)=>{1}};0}",
            "B002",
        ),
        (
            "fn main()->i64{var b=Bytes.new();b.push(65).unwrap();let view=b.view();let _=match b.extend_from_slice(b\"B\"){Ok(unit)=>{0},Err(error)=>{1}};let _=print_view(view);0}",
            "B002",
        ),
        (
            "import std.alloc\nfn main(){var b=Bytes.new();let append:fnptr(mut Bytes,ByteView)->Result[void,alloc.AllocationError]=Bytes.extend_from_slice;let source=b.view();let _=append(mut b,source)}",
            "B002",
        ),
        (
            "fn main(){var b=Bytes.new();let _=b.try_extend_from_slice(b\"B\")}",
            "N002",
        ),
    ] {
        let error = vero::check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert!(error.code.starts_with(code), "{source}\n{error:?}");
    }
}

#[test]
fn bytes_push_requires_handling_refusal_uses_a_record_error_and_has_no_try_push_alias() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/allocation/bytes_try_push_inserts_after_reservation_and_uses_a_record_error.vro"),
        "bytes-push",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"AB2\n7\n", b"");
    crate::rejected_at(
        "fn main() { var b = Bytes.new(); b.push(65); () }",
        "T003",
        "unused must-use value",
        "b.push(65)",
    );
    crate::rejected_at(
        "fn main() { var b = Bytes.new(); let _ = b.try_push(65) }",
        "N002",
        "unknown method try_push",
        "b.try_push(65)",
    );
    let error = vero::check_source("fn main()->i64{let b=Bytes.new();let _=b.push(65);0}")
        .err()
        .expect("fallible insertion still needs a writable receiver");
    assert!(error.code.starts_with('B'), "{error:?}");
}

#[test]
fn list_bulk_copy_preserves_order_and_retains_the_copied_elements_backing() {
    let source = include_str!("../fixtures/allocation/list_bulk_copy.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "list-bulk-copy");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source.replace("let backing:", "var backing:").replace(
        "assert(deref retained[0]",
        "backing = 8\n    assert(deref retained[0]",
    );
    crate::rejected_at(&invalid, "B002", "live loan", "backing = 8");
}

#[test]
fn list_bulk_copy_requires_copy_and_disjoint_arguments() {
    let program = |body| {
        format!(
            "import std.alloc.{{AllocationError}}\nfn main() -> Result[i64, AllocationError] {{ {body}; Ok(0) }}"
        )
    };
    crate::rejected_at(
        &program(
            "var dst:List[int]=List[_].new();let input=dst.view();dst.extend_from_slice(input)?",
        ),
        "B002",
        "overlapping call arguments",
        "dst.extend_from_slice(input)",
    );
    crate::rejected_at(
        &program(
            "var dst:List[Bytes]=List[_].new();let input:List[Bytes]=List[_].new();dst.extend_from_slice(input.view())?",
        ),
        "T001",
        "Copy requirement",
        "dst.extend_from_slice(input.view())",
    );
}

#[test]
fn list_reservation_preserves_borrowing_members_and_argument_preparation() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/allocation/borrowed_list_reservation.vro"),
        "borrowed-list-reservation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n31\n31\n1\n31\n31\n",
        b"",
    );
}

#[test]
fn list_push_requires_handling_refusal_and_has_no_try_push_alias() {
    crate::rejected_at(
        "fn main() { var rows = List[int].new(); rows.push(1); () }",
        "T003",
        "unused must-use value",
        "rows.push(1)",
    );
    crate::rejected_at(
        "fn main() { var rows = List[int].new(); let _ = rows.try_push(1) }",
        "N002",
        "unknown method try_push",
        "rows.try_push(1)",
    );
}

#[test]
fn fallible_list_append_transfers_the_affine_input_once() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/allocation/fallible_list_append.vro"),
        "fallible-list-append",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n10\n11\n12\n13\n99\n",
        b"",
    );
}

#[test]
fn fallible_append_keeps_the_inserted_members_backing_live() {
    let source = r#"
struct Ticket[origin a] { backing: mut[a] i64 }
fn main() {
    var backing: i64 = 0
    var items = List[_].new()
    items.push(Ticket {backing: mut backing}) catch _ => { return () }
    backing = 3
    assert(deref items[0].backing == 3)
}
"#;
    crate::rejected_at(source, "B002", "live loan", "backing = 3");
}

#[test]
fn insertion_discriminants_follow_moves_and_do_not_replay_storage() {
    let source = r#"
import std.alloc.{PushError, AllocationError}
struct Ticket[origin a] { backing: mut[a] i64 }
fn main() {
    var prior: i64 = 1
    var incoming: i64 = 2
    var unrelated: i64 = 3
    var replacement: i64 = 4
    var entries = List[_].new()
    entries.push(Ticket {backing: mut prior}).unwrap()
    var result = entries.push(Ticket {backing: mut incoming})
    var later = List[_].new()
    later.push(Ticket {backing: mut unrelated}).unwrap()
    let saved = move result
    match saved {
        Ok(()) => {},
        Err(refusal) => {
            let _ = refusal
            incoming = 22
            assert(deref entries[0].backing == 1)
            assert(deref later[0].backing == 3)
        },
    }
}
"#;
    vero::check_source(source).unwrap();
    crate::rejected_at(
        &source.replace("incoming = 22", "unrelated = 33"),
        "B002",
        "live loan",
        "unrelated = 33",
    );
    crate::rejected_at(
        &source.replace(
            "Ok(()) => {},",
            "Ok(()) => { incoming = 23; assert(deref entries[0].backing == 1) },",
        ),
        "B002",
        "live loan",
        "incoming = 23",
    );
    crate::rejected_at(
        &source.replace(
            "let saved = move result",
            "result = Err(PushError {item: Ticket {backing: mut replacement}, error: AllocationError.OutOfMemory})\n    let saved = move result",
        ),
        "B002", "live loan", "incoming = 22",
    );
}

#[test]
fn later_append_keeps_its_member_when_a_saved_refusal_is_selected() {
    let source = r#"
struct Ticket[origin a] { backing: mut[a] i64 }
fn main() {
    var first: i64 = 1
    var second: i64 = 2
    var third: i64 = 3
    var entries = List[_].new()
    entries.push(Ticket {backing: mut first}) catch _ => { return () }
    let pending = entries.push(Ticket {backing: mut second})
    entries.push(Ticket {backing: mut third}) catch _ => { return () }
    let saved = move pending
    match saved {
        Ok(()) => { assert(deref entries[1].backing == 2) },
        Err(refusal) => {
            let _ = refusal
            second = 22
            assert(deref entries[0].backing == 1 and deref entries[1].backing == 3)
        },
    }
}
"#;
    vero::check_source(source).unwrap();
    crate::rejected_at(
        &source.replace("second = 22", "third = 33"),
        "B002",
        "live loan",
        "third = 33",
    );
    crate::rejected_at(
        &source.replace("Ok(()) => { assert", "Ok(()) => { second = 23; assert"),
        "B002",
        "live loan",
        "second = 23",
    );
}

#[test]
fn reserve_requires_exclusive_storage_and_keeps_member_loans() {
    for setup in ["let element = ref rows[0]", "let element = mut rows[0]"] {
        let source = format!(
            "fn main() -> i64 {{ var rows = List[i64].new(); rows.push(7).unwrap(); {setup}; let _ = rows.reserve(0); deref element }}"
        );
        crate::rejected_at(&source, "B002", "live loan", "rows.reserve(0)");
    }
    let source = r#"
struct Ticket[origin a] { backing: mut[a] i64 }
fn main() {
    var backing: i64 = 0
    var items = List[_].new()
    items.push(Ticket {backing: mut backing}).unwrap()
    items.reserve(8) catch _ => { return () }
    backing = 3
    assert(deref items[0].backing == 3)
}
"#;
    crate::rejected_at(source, "B002", "live loan", "backing = 3");
}

#[test]
fn negative_capacity_requests_trap_after_operands_without_unwinding() {
    let directory = Directory::new();
    let library = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("std/alloc.vro");
    let stderr = crate::support::trap::message(
        &library,
        "_bytes_try_reserve(self, additional)",
        "negative capacity request",
    )
    .replace(
        &library.canonicalize().unwrap().display().to_string(),
        "<std/alloc.vro>",
    );
    for additional in ["-1", "int.MIN"] {
        let source = format!(
            "struct Guard{{n:i64}}\nimpl Drop for Guard{{fn drop(self:mut Guard)->void{{let _=print_i64(self.n)}}}}\nfn additional()->int{{let _=print_i64(1);{additional}}}\nfn main()->i64{{let _guard=Guard{{n:9}};var b=Bytes.new();b.push(65).unwrap();let _=b.reserve(additional());0}}"
        );
        let binary = directory.build(&source, "negative-capacity");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"1\n",
            stderr.as_bytes(),
        );
    }
}
