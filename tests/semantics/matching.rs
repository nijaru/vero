use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const TYPES: &str = r#"
enum Pick[origin a]{Empty,Full(mut[a] i64)}
enum Packet{Data(Bytes),Empty}
enum Pair{One(i64),Two(i64)}
enum Wrap[origin a]{Wrap(mut[a] i64)}
fn shared_packet(packet:ref Packet)->i64{
    match packet{Packet.Data(data)=>{i64.from(data.len())},Packet.Empty=>{0}}
}
fn exclusive_packet(packet:mut Packet)->i64{
    match mut deref packet{Packet.Data(data)=>{data.push(66).unwrap();i64.from(data.len())},Packet.Empty=>{0}}
}
fn take_packet(packet:Packet)->Bytes{
    match packet{Packet.Data(data)=>{data},Packet.Empty=>{Bytes.new()}}
}
fn first(pair:ref Pair)->ref i64{match pair{Pair.One(n)=>{n},Pair.Two(n)=>{n}}}
fn read_wrap[origin a](wrapped:ref Wrap[origin a])->i64{match wrapped{Wrap.Wrap(v)=>{deref deref v}}}
fn write_wrap[origin a](wrapped:mut Wrap[origin a])->i64{match mut deref wrapped{Wrap.Wrap(v)=>{deref deref v=7;deref deref v}}}
fn take_pick[origin a](value:Pick[origin a])->i64{match value{Pick.Empty=>{0},Pick.Full(v)=>{deref v}}}
fn touch(value:ref Packet)->i64{0}
fn same[origin a](value:ref[a] Packet)->ref[a] Packet{match value{whole=>{whole}}}
fn take_whole(packet:Packet)->Bytes{match packet{whole=>{match whole{Packet.Data(data)=>{data},Packet.Empty=>{Bytes.new()}}}}}
"#;

#[test]
fn native_matching_defaults_to_consuming_and_borrows_explicitly() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
fn main()->Result[i64,IoError]{{
    var packet=Packet.Data(Bytes.new())
    match mut packet{{Packet.Data(data)=>{{data.push(65).unwrap();()}},Packet.Empty=>{{()}}}}
    let alias=same(ref packet)
    print_i64(shared_packet(alias))?;
    print_i64(exclusive_packet(mut packet))?;
    let data=take_packet(packet)
    print_view(data.view())?;
    print_view(b"\n")?;
    let pair=Pair.One(3)
    print_i64(deref first(ref pair))?
    var n=1
    var wrapped=Wrap.Wrap(mut n)
    print_i64(read_wrap(ref wrapped))?
    print_i64(write_wrap(mut wrapped))?
    var m=9
    var pick=Pick.Full(mut m)
    {{
        let child=match mut pick{{Pick.Full(v)=>{{v}},Pick.Empty=>{{loop{{}}}}}}
        deref deref child=10
    }}
    match mut pick{{Pick.Full(v)=>{{deref deref v=11;()}},Pick.Empty=>{{()}}}}
    let _=pick
    print_i64(m)?
    let picked=take_pick(Pick.Full(mut m))
    print_i64(picked)?
    Ok(0)
}}
"#
        ),
        "matching-defaults",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\nAB\n3\n1\n7\n11\n11\n",
        b"",
    );
}

#[test]
fn native_mixed_arms_bind_the_original_owner_or_reference_once() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
struct Trace{{n:i64}}
impl Drop for Trace{{fn drop(self:mut Trace)->void{{let _=print_i64(self.n)}}}}
enum Traced{{First(Trace),Last(Trace)}}
fn dispose(value:Traced)->void{{
    match value{{Traced.First(_)=>{{()}},whole=>{{let _=whole}}}}
}}
fn fallback(packet:Packet)->Bytes{{
    match packet{{Packet.Empty=>{{Bytes.new()}},whole=>{{take_packet(whole)}}}}
}}
fn remaining[origin a](value:mut[a] Pair)->mut[a] Pair{{
    match value{{Pair.One(_)=>{{loop{{}}}},whole=>{{whole}}}}
}}
fn observe[origin a](value:ref[a] Pair,count:mut i64)->ref[a] Pair{{deref count=deref count+1;value}}
fn keep[T](value:Result[T,i64])->Result[T,i64]{{
    match value{{Err(_)=>{{loop{{}}}},whole=>{{whole}}}}
}}
fn keep_shared[origin a,T](value:ref[a] Result[T,i64])->ref[a] Result[T,i64]{{
    match value{{Err(_)=>{{loop{{}}}},whole=>{{whole}}}}
}}
fn main()->Result[i64,IoError]{{
    var data=Bytes.new()
    data.push(65).unwrap()
    let data=fallback(Packet.Data(data))
    print_view(data.view())?
    print_view(b"\n")?
    let _=fallback(Packet.Empty)
    var pair=Pair.Two(7)
    var count=0
    let shared=match observe(ref pair,mut count){{Pair.One(n)=>{{loop{{}}}},whole=>{{whole}}}}
    print_i64(deref first(shared))?
    print_i64(count)?
    {{
        let exclusive=remaining(mut pair)
        match mut deref exclusive{{Pair.One(n)=>{{deref n=8;()}},whole=>{{
            match whole{{Pair.One(n)=>{{()}},Pair.Two(n)=>{{deref n=9;()}}}}
        }}}}
    }}
    print_i64(deref first(ref pair))?
    {{
        var descriptor=mut pair
        let layers=match mut descriptor{{Pair.One(_)=>{{loop{{}}}},whole=>{{whole}}}}
        match mut deref deref layers{{Pair.One(n)=>{{()}},Pair.Two(n)=>{{deref n=11;()}}}}
    }}
    print_i64(deref first(ref pair))?
    dispose(Traced.First(Trace{{n:31}}))
    dispose(Traced.Last(Trace{{n:32}}))
    let kept=keep[Trace](Ok(Trace{{n:33}}))
    let inspected=keep_shared(ref kept)
    match inspected{{Ok(trace)=>{{print_i64(trace.n)?;}},Err(_)=>{{()}}}}
    let _=kept
    Ok(0)
}}
"#
        ),
        "matching-mixed",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\n7\n1\n9\n11\n31\n32\n33\n33\n",
        b"",
    );
}

#[test]
fn native_bool_patterns_use_scalar_tests_and_preserve_reference_heads() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/matching/native_bool_patterns_use_scalar_tests_and_preserve_reference_heads.vro"),
        "matching-bool",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n13\n19\n29\n23\n31\n11\n2\n1\n41\n47\n53\n53\n",
        b"",
    );
    check_source(
        "fn later()->i64{var values=List[_].new();let n=match values[0]{true=>{1},false=>{0}};values.try_push(true).unwrap();n}\nfn main()->i64{0}",
    )
    .unwrap();
}

#[test]
fn bool_patterns_require_complete_typed_coverage_and_ordinary_borrowing() {
    for (source, code) in [
        (
            "fn f(value:bool)->i64{match value{true=>{1}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "fn f(value:bool)->i64{match value{true=>{1},true=>{2},false=>{0}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "fn f(value:bool)->i64{match value{whole=>{1},true=>{2}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "fn f(value:i64)->i64{match value{true=>{1},false=>{0}}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f[T](value:T)->i64{match value{true=>{1},false=>{0}}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "enum E{A}\nfn f(value:bool)->i64{match value{E.A=>{1},false=>{0}}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f(value:bool)->i64{match value{true=>{1},false=>{2},whole=>{missing}}}\nfn main()->i64{0}",
            "N002",
        ),
        (
            "fn f()->ref bool{let value=false;match ref value{true=>{loop{}},whole=>{whole}}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn main()->i64{var value=false;var p=mut value;match p{true=>{()},false=>{()}};deref p= true;0}",
            "B001",
        ),
        (
            "fn main()->i64{var value=false;var p=mut value;match ref p{true=>{0},whole=>{deref deref whole=true;0}}}",
            "B004",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn matching_rejects_owner_reuse_adjustment_mismatches_and_consuming_drop() {
    for (source, code) in [
        (
            "enum E{A(Bytes),B}\nfn main()->i64{let e=E.A(Bytes.new());match e{_=>{()}};let moved=e;0}",
            "B001",
        ),
        (
            "enum E{A(Bytes),B}\nfn touch(e:ref E)->i64{0}\nfn main()->i64{let e=E.A(Bytes.new());let f=ref e;match e{_=>{()}};touch(f)}",
            "B002",
        ),
        (
            "enum Wrap[origin a]{Wrap(mut[a] i64)}\nfn f[origin a](wrapped:ref Wrap[origin a])->i64{match wrapped{Wrap.Wrap(v)=>{deref deref v=9;0}}}\nfn main()->i64{0}",
            "B004",
        ),
        (
            "struct Log{n:i64}\nimpl Drop for Log{fn drop(self:mut Log)->void{}}\nenum E{Full(Log)}\nimpl Drop for E{fn drop(self:mut E)->void{}}\nfn main()->i64{match E.Full(Log{n:1}){E.Full(item)=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(i64),B}\nfn f(e:ref E)->i64{match e{E.A(n)=>{n},E.B=>{0}}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn main()->i64{var n=7;var p=mut n;match p{_=>{()}};deref p}",
            "B001",
        ),
        (
            "enum E{A(i64),B}\nfn f(e:ref E)->ref i64{match e{E.B=>{loop{}},whole=>{whole}}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "enum E{A(i64),B}\nfn f()->ref E{let e=E.A(1);match ref e{E.B=>{loop{}},whole=>{whole}}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "enum E{A(i64),B}\nfn main()->i64{var e=E.A(1);var p=mut e;let q=match p{E.B=>{loop{}},whole=>{whole}};match p{_=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(i64),B}\nfn main()->i64{var e=E.A(1);var p=mut e;match ref p{E.B=>{0},whole=>{deref deref whole=E.B;0}}}",
            "B004",
        ),
        (
            "fn keep[T](value:Result[T,i64])->Result[T,i64]{match value{Err(_)=>{loop{}},whole=>{whole}}}\nfn bad()->Result[ref i64,i64]{let n=1;keep(Ok(ref n))}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "enum E{A(i64),B}\nfn f(e:E)->i64{match e{whole=>{0},other=>{1}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "enum E{Empty,Full(i64)}\nfn f(e:E)->i64{match e{Empty()=>{0},E.Full(n)=>{n}}}\nfn main()->i64{0}",
            "N002",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}
