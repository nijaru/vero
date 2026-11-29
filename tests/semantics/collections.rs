use crate::support;
use crate::support::trap;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn collection_counts_offsets_and_byte_elements_use_native_types() {
    for source in [
        "fn length(b:ref Bytes)->int{b.len()}\nfn main()->i64{i64.from(length(ref Bytes.new()))}",
        "fn main()->i64{var xs:List[u8]=List[_].new();xs.try_push(7).unwrap();var i=0;let value=xs[i];i=i+1;let length:int=xs.len();i64.from(length+i)+i64.from(value)}",
        "fn slice[origin a](v:ByteView[origin a],start:int,end:int)->ByteView[origin a]{v.slice(start,end)}\nfn main()->i64{let length:int=slice(b\"AB\",0,2).len();i64.from(length)}",
        "fn first(v:ByteView)->u8{v.at(0)}\nfn append(b:mut Bytes,byte:u8)->void{b.push(byte).unwrap();b.set(0,byte)}\nfn main()->i64{var b=Bytes.new();var byte=0;append(mut b,byte);byte=255;append(mut b,byte);i64.from(first(b.view()))}",
        "fn main()->i64{var b=Bytes.new();b.push(u8.wrapping_from(256)).unwrap();b.set(0,u8.saturating_from(-1));i64.from(b.at(0))}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    // Native counts do not implicitly convert to/from fixed-width integers;
    // byte elements still require U8 rather than a count or a wide integer.
    for body in [
        "let length:i64=b\"A\".len();0",
        "let offset:i64=0;let _=b\"A\".at(offset);0",
        "let byte:i64=b\"A\".at(0);byte",
        "var b=Bytes.new();let byte:i64=65;b.push(byte).unwrap();0",
        "var b=Bytes.new();b.push(65).unwrap();let byte:i64=66;b.set(0,byte);0",
        "var b=Bytes.new();b.push(256).unwrap();0",
        "var b=Bytes.new();b.push(-1).unwrap();0",
        "var b=Bytes.new();b.push(65).unwrap();b.set(0,256);0",
    ] {
        let source = format!("fn main()->i64{{{body}}}");
        let error = match check_source(&source) {
            Ok(_) => panic!("invalid collection scalar accepted: {source}"),
            Err(error) => error,
        };
        assert_eq!(error.code, "T001", "{source}: {}", error.message);
    }
}

#[test]
fn native_empty_owners_initialize_caller_slots_after_transfer_and_replacement() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/collections/native_empty_owners_initialize_caller_slots_after_transfer_and_replacement.vro"),
        "empty-owner-slots",
    );
    expect(
        &Command::new(binary).arg("").output().unwrap(),
        0,
        b"0\n0\n0\n65\n65\n2\n",
        b"",
    );
}

#[test]
fn native_size_offsets_evaluate_once_and_preserve_lending_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/collections/native_size_offsets_evaluate_once_and_preserve_lending_and_cleanup.vro"),
        "native-collections",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n1\n66\nZBC2\n2\n81\n161\n80\n81\n",
        b"",
    );
}

#[test]
fn native_byte_elements_keep_unsigned_width_across_storage_calls_and_arithmetic() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/collections/native_byte_elements_keep_unsigned_width_across_storage_calls_and_arithmetic.vro"),
        "byte-elements",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n128\n255\n383\n255\n0\n",
        b"",
    );
}

#[test]
fn native_size_offsets_trap_after_operands_without_unwinding() {
    let directory = Directory::new();
    for (body, stdout, message) in [
        (
            "let _=data.at(offset(1,int.MAX))",
            "1\n",
            "index out of bounds",
        ),
        ("let _=data.at(offset(1,-1))", "1\n", "index out of bounds"),
        ("let _=items[offset(1,-1)]", "1\n", "index out of bounds"),
        (
            "let _=items[offset(1,int.MAX)]",
            "1\n",
            "index out of bounds",
        ),
        (
            "data.set(offset(1,int.MAX),byte())",
            "1\n2\n",
            "index out of bounds",
        ),
        (
            "data.set(offset(1,-1),byte())",
            "1\n2\n",
            "index out of bounds",
        ),
        (
            "let _=data.slice(offset(1,-1),offset(2,0))",
            "1\n2\n",
            "slice bounds invalid",
        ),
    ] {
        let source = format!(
            "struct Log{{n:i64}}\nimpl Drop for Log{{fn drop(self:mut Log)->void{{let _=print_i64(self.n)}}}}\nfn offset(mark:i64,value:int)->int{{let _=print_i64(mark);value}}\nfn byte()->u8{{let _=print_i64(2);66}}\nfn main()->i64{{let guard=Log{{n:9}};var data=Bytes.new();data.push(65).unwrap();var items:List[i64]=List[_].new();items.try_push(7).unwrap();{body};0}}"
        );
        let binary = directory.build(&source, "native-bounds");
        expect(
            &Command::new(&binary).output().unwrap(),
            70,
            stdout.as_bytes(),
            trap::message(
                &binary.with_extension("vro"),
                body.strip_prefix("let _=").unwrap_or(body),
                message,
            )
            .as_bytes(),
        );
    }
}
