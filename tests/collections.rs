mod support;
#[path = "support/trap.rs"]
mod trap;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn collection_counts_offsets_and_byte_elements_require_unsigned_types() {
    for source in [
        "fn length(b:&Bytes)->U64{b.len()}\nfn main()->I64{I64.from(length(&bytes()))}",
        "fn main()->I64{var xs:List[U8]=list();xs.push(7);var i=0;let value=xs.at(i);i=i+1;let length:U64=xs.len();I64.from(length+i)+I64.from(value)}",
        "fn slice['a](v:ByteView['a],start:U64,end:U64)->ByteView['a]{v.slice(start,end)}\nfn main()->I64{let length:U64=slice(b\"AB\",0,2).len();I64.from(length)}",
        "fn first(v:ByteView)->U8{v.at(0)}\nfn append(b:&mut Bytes,byte:U8)->Unit{b.push(byte);b.set(0,byte)}\nfn main()->I64{var b=bytes();var byte=0;append(&mut b,byte);byte=255;append(&mut b,byte);I64.from(first(b.view()))}",
        "fn main()->I64{var b=bytes();b.push(U8.wrapping_from(256));b.set(0,U8.saturating_from(-1));I64.from(b.at(0))}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    // No implicit signed conversion, magnitude-based fitting, or negative
    // literal reinterpretation can repair these mismatched source contracts.
    for body in [
        "let length:I64=b\"A\".len();0",
        "let offset:I64=0;let _=b\"A\".at(offset);0",
        "let _=b\"A\".at(-1);0",
        "let _=b\"A\".slice(0,-1);0",
        "var b=bytes();b.push(65);b.set(-1,66);0",
        "var xs:List[I64]=list();xs.push(7);let _=xs.at(-1);0",
        "let byte:I64=b\"A\".at(0);byte",
        "var b=bytes();let byte:I64=65;b.push(byte);0",
        "var b=bytes();b.push(65);let byte:I64=66;b.set(0,byte);0",
        "var b=bytes();b.push(256);0",
        "var b=bytes();b.push(-1);0",
        "var b=bytes();b.push(65);b.set(0,256);0",
    ] {
        let source = format!("fn main()->I64{{{body}}}");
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
        r#"
struct Buffers{data:Bytes,items:List[I64]}
fn grow(value:&mut Buffers)->Unit{value.data.push(65);value.items.push(7)}
fn through(target:&mut Buffers)->Unit{grow(&mut *target)}
fn main()->Result[I64,IoError]{
    let empty=argument(1)?
    print_i64(I64.from(empty.len()))?
    var value=Buffers{data:bytes(),items:list()}
    print_i64(I64.from(value.data.len()))?
    print_i64(I64.from(value.items.len()))?
    grow(&mut value)
    let old=replace(&mut value.data,bytes())
    print_i64(I64.from(old.at(0)))?
    through(&mut value)
    var outer:List[Buffers]=list()
    outer.push(move value)
    print_i64(I64.from(outer.at(0).data.at(0)))?
    print_i64(I64.from(outer.at(0).items.len()))?
    Ok(0)
}
"#,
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
fn native_unsigned_offsets_evaluate_once_and_preserve_lending_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token{n:I64}
impl Drop for Token{fn drop(self:&mut Token)->Unit{let _=print_i64(self.n)}}
fn offset(mark:I64)->U64{let _=print_i64(mark);1}
fn main()->Result[I64,IoError]{
    var data=bytes()
    data.push(65);data.push(66);data.push(67)
    let length:U64=data.len()
    print_i64(I64.from(length))?
    print_i64(I64.from(data.at(offset(1))))?
    let view=data.view()
    let end:U64=view.len()
    data.set(0,90)
    print_view(data.slice(0,end))?
    print_view(data.slice(end,end))?
    var tokens:List[Token]=list()
    tokens.push(Token{n:80});tokens.push(Token{n:81})
    let count:U64=tokens.len()
    print_i64(I64.from(count))?
    print_i64(tokens.at(offset(2)).n)?
    var i=0
    var sum=0
    while i<tokens.len(){sum=sum+tokens.at(i).n;i=i+1}
    print_i64(sum)?
    Ok(0)
}
"#,
        "unsigned-collections",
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
        r#"
type Octet=U8
struct Sample{low:Octet,high:U8}
fn marked(value:U8,tag:I64)->U8{let _=print_i64(tag);value}
fn index()->U64{let _=print_i64(2);0}
fn returned(view:ByteView)->Result[Octet,IoError]{Ok(view.at(0))}
fn main()->Result[I64,IoError]{
    var b=bytes()
    b.push(marked(255,1))
    b.set(index(),marked(128,3))
    print_i64(I64.from(returned(b.view())?))?
    print_i64(I64.from(b.at(0).wrapping_add(127)))?
    let sample=Sample{low:b.at(0),high:255}
    print_i64(I64.from(sample.low)+I64.from(sample.high))?
    var all=bytes()
    var items:List[U8]=list()
    var i=0
    while i<256{
        let value=U8.from(i)
        all.push(value);items.push(value)
        i=i+1
    }
    i=0
    while i<256{
        if all.at(i)!=U8.from(i){return Ok(1)}
        if all.at(i)!=items.at(i){return Ok(2)}
        all.set(i,U8.from(255-i))
        if F32.round_from(all.at(i))!=F32.round_from(255-i){return Ok(3)}
        i=i+1
    }
    print_i64(I64.from(all.at(0)))?
    print_i64(I64.from(all.at(255)))?
    Ok(0)
}
"#,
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
fn high_unsigned_offsets_trap_after_operands_without_unwinding() {
    let directory = Directory::new();
    for (body, stdout, message) in [
        (
            "let _=data.at(offset(1,18446744073709551615))",
            "1\n",
            "index out of bounds",
        ),
        (
            "let _=items.at(offset(1,9223372036854775808))",
            "1\n",
            "index out of bounds",
        ),
        (
            "data.set(offset(1,18446744073709551615),byte())",
            "1\n2\n",
            "index out of bounds",
        ),
        (
            "let _=data.slice(offset(1,9223372036854775808),offset(2,18446744073709551615))",
            "1\n2\n",
            "slice bounds invalid",
        ),
    ] {
        let source = format!(
            "struct Log{{n:I64}}\nimpl Drop for Log{{fn drop(self:&mut Log)->Unit{{let _=print_i64(self.n)}}}}\nfn offset(mark:I64,value:U64)->U64{{let _=print_i64(mark);value}}\nfn byte()->U8{{let _=print_i64(2);66}}\nfn main()->I64{{let guard=Log{{n:9}};var data=bytes();data.push(65);var items:List[I64]=list();items.push(7);{body};0}}"
        );
        let binary = directory.build(&source, "unsigned-bounds");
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
