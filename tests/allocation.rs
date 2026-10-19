mod support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn bytes_reservation_uses_ordinary_receivers_counts_and_result_obligations() {
    for source in [
        "fn main()->I64{var b=bytes();let _=b.try_reserve(8);0}",
        "import std.alloc\nfn grow['a](b:&'a mut Bytes)->Result[Unit,alloc.AllocationError]{b.try_reserve(8)}\nfn main()->Result[Unit,alloc.AllocationError]{var b=bytes();grow(&mut b)}",
        "import std.alloc\ntype Buffer=Bytes\nfn main()->Result[Unit,alloc.AllocationError]{var b=bytes();Buffer.try_reserve(&mut b,0)}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    // Reservation requires exclusive access even when it would do no work or
    // fail at runtime. A body/constant-specific exception must not bypass loans.
    for (source, code) in [
        (
            "fn main()->I64{let b=bytes();let _=b.try_reserve(0);0}",
            "B",
        ),
        (
            "fn main()->I64{var b=bytes();let v=b.view();let _=b.try_reserve(18446744073709551615);I64.from(v.len())}",
            "B",
        ),
        (
            "fn main()->I64{var b=bytes();let r=&b;let _=r.try_reserve(0);0}",
            "B",
        ),
        (
            "fn main()->I64{var b=bytes();let n:I64=8;let _=b.try_reserve(n);0}",
            "T",
        ),
        ("fn main()->I64{var b=bytes();b.try_reserve(0);0}", "T003"),
        (
            "fn main()->I64{var b=bytes();let _=Bytes['static].try_reserve(b,0);0}",
            "T",
        ),
        (
            "fn main()->I64{var b=bytes();let _=_bytes_try_reserve(b,8);0}",
            "N",
        ),
        (
            "import std.alloc\nfn main()->I64{var b=bytes();let _=alloc._bytes_try_reserve(b,8);0}",
            "N",
        ),
        (
            "impl Bytes{fn try_reserve(self:&mut Bytes,n:U64)->Unit{let _=n}}\nfn main()->I64{0}",
            "T",
        ),
        (
            "type Buffer=Bytes\nimpl Buffer{fn extra(self:Buffer)->Unit{}}\nfn main()->I64{0}",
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
        r#"
import std.alloc
struct Guard{number:I64}
impl Drop for Guard{fn drop(self:&mut Guard)->Unit{let _=print_i64(self.number)}}
fn fail()->Result[Unit,alloc.AllocationError]{
    let _guard=Guard{number:99}
    var b=bytes()
    b.push(90)
    b.try_reserve(18446744073709551615)?
    Ok(())
}
fn main()->Result[Unit,alloc.AllocationError]{
    var b=bytes()
    Bytes.try_reserve(&mut b,0)?
    b.try_reserve(3)?
    let _=print_u64(b.len())
    b.push(65);b.push(66);b.push(67)
    match b.try_reserve(9223372036854775807){
        Ok(_)=>{return Err(alloc.AllocationError.OutOfMemory)},
        Err(error)=>{match error{
            alloc.AllocationError.OutOfMemory=>{return Err(error)},
            alloc.AllocationError.CapacityOverflow=>{}
        }}
    }
    let _=print_view(b.view())
    let _=print_u64(b.len())
    b.try_reserve(32)?
    b.push(68)
    let _=print_view(b.view())
    fail()
}
"#,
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
        "import std.alloc as memory\npub fn grow(b:&mut Bytes)->Result[Unit,memory.AllocationError]{b.try_reserve(1)}",
    );
    let binary = directory.build(
        "import std.alloc\nimport \"grow.vro\" as grow\nfn main()->Result[Unit,alloc.AllocationError]{var b=bytes();grow.grow(&mut b)}",
        "allocation-identity",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    directory.write(
        "std/alloc.vro",
        "pub fn reserve(b:&mut Bytes,n:U64)->I64{_bytes_try_reserve(b,n)}",
    );
    let main = directory.write(
        "forged.vro",
        "import \"std/alloc.vro\" as alloc\nfn main()->I64{0}",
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
        r#"
import std.alloc
struct Guard{number:I64}
impl Drop for Guard{fn drop(self:&mut Guard)->Unit{let _=print_i64(self.number)}}
fn main()->I64{
    let _guard=Guard{number:7}
    var target=bytes()
    target.push(65)
    match target.try_extend_from_slice(b"BC"){
        Ok(unit)=>{},
        Err(error)=>{return 1}
    }
    match print_view(target.view()){Ok(unit)=>{},Err(error)=>{return 2}}
    match print_u64(target.len()){Ok(unit)=>{},Err(error)=>{return 3}}
    var empty=bytes()
    match empty.try_extend_from_slice(b""){
        Ok(unit)=>{},
        Err(error)=>{return 4}
    }
    match print_u64(empty.len()){Ok(unit)=>{},Err(error)=>{return 5}}
    let source=b"XY"
    var other=bytes()
    match other.try_extend_from_slice(source){Ok(unit)=>{},Err(error)=>{return 6}}
    match print_view(source){Ok(unit)=>{},Err(error)=>{return 7}}
    match print_u64(other.len()){Ok(unit)=>{},Err(error)=>{return 8}}
    0
}
"#,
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
            "fn main()->I64{let b=bytes();let _=match b.try_extend_from_slice(b\"x\"){Ok(unit)=>{0},Err(error)=>{0}};0}",
            "B",
        ),
        (
            "fn main()->I64{var b=bytes();b.push(65);let view=b.view();let _=match b.try_extend_from_slice(view){Ok(unit)=>{0},Err(error)=>{1}};0}",
            "B002",
        ),
        (
            "fn main()->I64{var b=bytes();b.push(65);let view=b.view();let _=match b.try_extend_from_slice(b\"B\"){Ok(unit)=>{0},Err(error)=>{1}};let _=print_view(view);0}",
            "B002",
        ),
    ] {
        let error = vero::check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert!(error.code.starts_with(code), "{source}\n{error:?}");
    }
}

#[test]
fn bytes_try_push_inserts_after_reservation_and_uses_a_record_error() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
import std.alloc
fn main()->I64{
    var buffer=bytes()
    match buffer.try_push(65){
        Ok(unit)=>{},
        Err(error)=>{return 1}
    }
    match buffer.try_push(66){
        Ok(unit)=>{},
        Err(error)=>{return 2}
    }
    match print_view(buffer.view()){Ok(unit)=>{},Err(error)=>{return 3}}
    match print_u64(buffer.len()){Ok(unit)=>{},Err(error)=>{return 4}}
    let failure=alloc.PushError{item:7,error:alloc.AllocationError.OutOfMemory}
    let _=print_i64(I64.from(failure.item))
    0
}
"#,
        "bytes-try-push",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"AB2\n7\n", b"");
    let error = vero::check_source("fn main()->I64{let b=bytes();let _=b.try_push(65);0}")
        .err()
        .expect("fallible insertion still needs a writable receiver");
    assert!(error.code.starts_with('B'), "{error:?}");
}
