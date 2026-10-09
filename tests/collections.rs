mod support;
use kero::check_source;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn collection_counts_and_offsets_require_unsigned_types() {
    for source in [
        "fn length(b:Bytes)->U64{b.len()}\nfn main()->I64{I64.from(length(bytes()))}",
        "fn main()->I64{var xs:List[U8]=list();xs.push(7);var i=0;let value=xs.at(i);i=i+1;let length:U64=xs.len();I64.from(length+i)+I64.from(value)}",
        "fn slice['a](v:View['a],start:U64,end:U64)->View['a]{v.slice(start,end)}\nfn main()->I64{let length:U64=slice(\"AB\",0,2).len();I64.from(length)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    // No implicit signed conversion, magnitude-based fitting, or negative
    // literal reinterpretation can repair these mismatched source contracts.
    for body in [
        "let length:I64=\"A\".len();0",
        "let offset:I64=0;let _=\"A\".at(offset);0",
        "let _=\"A\".at(-1);0",
        "let _=\"A\".slice(0,-1);0",
        "var b=bytes();b.push(65);b.set(-1,66);0",
        "var xs:List[I64]=list();xs.push(7);let _=xs.at(-1);0",
    ] {
        let source = format!("fn main()->I64{{{body}}}");
        let error = match check_source(&source) {
            Ok(_) => panic!("invalid collection offset accepted: {source}"),
            Err(error) => error,
        };
        assert_eq!(error.code, "T001", "{source}: {}", error.message);
    }
}

#[test]
fn native_unsigned_offsets_evaluate_once_and_preserve_lending_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token{n:I64}
impl Drop for Token{fn drop(mut self:Token)->Unit{let _=print_i64(self.n)}}
fn offset(mark:I64)->U64{let _=print_i64(mark);1}
fn main()->Result[I64,IoError]{
    var data=bytes()
    data.push(65);data.push(66);data.push(67)
    let length:U64=data.len()
    print_i64(I64.from(length))?
    print_i64(data.at(offset(1)))?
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
            "struct Log{{n:I64}}\nimpl Drop for Log{{fn drop(mut self:Log)->Unit{{let _=print_i64(self.n)}}}}\nfn offset(mark:I64,value:U64)->U64{{let _=print_i64(mark);value}}\nfn byte()->I64{{let _=print_i64(2);66}}\nfn main()->I64{{let guard=Log{{n:9}};var data=bytes();data.push(65);var items:List[I64]=list();items.push(7);{body};0}}"
        );
        let binary = directory.build(&source, "unsigned-bounds");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            stdout.as_bytes(),
            format!("kero trap: {message}\n").as_bytes(),
        );
    }
}
