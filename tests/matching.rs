mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const TYPES: &str = r#"
enum Pick['a]{Empty,Full(&'a mut I64)}
enum Packet{Data(Bytes),Empty}
enum Pair{One(I64),Two(I64)}
enum Wrap['a]{Wrap(&'a mut I64)}
fn shared_packet(packet:&Packet)->I64{
    match packet{Packet.Data(data)=>{I64.from(data.len())},Packet.Empty=>{0}}
}
fn exclusive_packet(packet:&mut Packet)->I64{
    match &mut *packet{Packet.Data(data)=>{data.push(66);I64.from(data.len())},Packet.Empty=>{0}}
}
fn take_packet(packet:Packet)->Bytes{
    match packet{Packet.Data(data)=>{data},Packet.Empty=>{bytes()}}
}
fn first(pair:&Pair)->&I64{match pair{Pair.One(n)=>{n},Pair.Two(n)=>{n}}}
fn read_wrap['a](wrapped:&Wrap['a])->I64{match wrapped{Wrap.Wrap(v)=>{**v}}}
fn write_wrap['a](wrapped:&mut Wrap['a])->I64{match &mut *wrapped{Wrap.Wrap(v)=>{**v=7;**v}}}
fn take_pick['a](value:Pick['a])->I64{match value{Pick.Empty=>{0},Pick.Full(v)=>{*v}}}
fn touch(value:&Packet)->I64{0}
fn same['a](value:&'a Packet)->&'a Packet{match value{whole=>{whole}}}
fn take_whole(packet:Packet)->Bytes{match packet{whole=>{match whole{Packet.Data(data)=>{data},Packet.Empty=>{bytes()}}}}}
"#;

#[test]
fn native_matching_defaults_to_consuming_and_borrows_explicitly() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
fn main()->Result[I64,IoError]{{
    var packet=Packet.Data(bytes())
    match &mut packet{{Packet.Data(data)=>{{data.push(65);()}},Packet.Empty=>{{()}}}}
    let alias=same(&packet)
    print_i64(shared_packet(alias))?;
    print_i64(exclusive_packet(&mut packet))?;
    let data=take_packet(packet)
    print_view(data.view())?;
    print_view(b"\n")?;
    let pair=Pair.One(3)
    print_i64(*first(&pair))?
    var n=1
    var wrapped=Wrap.Wrap(&mut n)
    print_i64(read_wrap(&wrapped))?
    print_i64(write_wrap(&mut wrapped))?
    var m=9
    var pick=Pick.Full(&mut m)
    {{
        let child=match &mut pick{{Pick.Full(v)=>{{v}},Pick.Empty=>{{loop{{}}}}}}
        **child=10
    }}
    match &mut pick{{Pick.Full(v)=>{{**v=11;()}},Pick.Empty=>{{()}}}}
    let _=pick
    print_i64(m)?
    let picked=take_pick(Pick.Full(&mut m))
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
struct Trace{{n:I64}}
impl Drop for Trace{{fn drop(self:&mut Trace)->Unit{{let _=print_i64(self.n)}}}}
enum Traced{{First(Trace),Last(Trace)}}
fn dispose(value:Traced)->Unit{{
    match value{{Traced.First(_)=>{{()}},whole=>{{let _=whole}}}}
}}
fn fallback(packet:Packet)->Bytes{{
    match packet{{Packet.Empty=>{{bytes()}},whole=>{{take_packet(whole)}}}}
}}
fn remaining['a](value:&'a mut Pair)->&'a mut Pair{{
    match value{{Pair.One(_)=>{{loop{{}}}},whole=>{{whole}}}}
}}
fn observe['a](value:&'a Pair,count:&mut I64)->&'a Pair{{*count=*count+1;value}}
fn keep[T](value:Result[T,I64])->Result[T,I64]{{
    match value{{Err(_)=>{{loop{{}}}},whole=>{{whole}}}}
}}
fn keep_shared['a,T](value:&'a Result[T,I64])->&'a Result[T,I64]{{
    match value{{Err(_)=>{{loop{{}}}},whole=>{{whole}}}}
}}
fn main()->Result[I64,IoError]{{
    var data=bytes()
    data.push(65)
    let data=fallback(Packet.Data(data))
    print_view(data.view())?
    print_view(b"\n")?
    let _=fallback(Packet.Empty)
    var pair=Pair.Two(7)
    var count=0
    let shared=match observe(&pair,&mut count){{Pair.One(n)=>{{loop{{}}}},whole=>{{whole}}}}
    print_i64(*first(shared))?
    print_i64(count)?
    {{
        let exclusive=remaining(&mut pair)
        match &mut *exclusive{{Pair.One(n)=>{{*n=8;()}},whole=>{{
            match whole{{Pair.One(n)=>{{()}},Pair.Two(n)=>{{*n=9;()}}}}
        }}}}
    }}
    print_i64(*first(&pair))?
    {{
        var descriptor=&mut pair
        let layers=match &mut descriptor{{Pair.One(_)=>{{loop{{}}}},whole=>{{whole}}}}
        match &mut **layers{{Pair.One(n)=>{{()}},Pair.Two(n)=>{{*n=11;()}}}}
    }}
    print_i64(*first(&pair))?
    dispose(Traced.First(Trace{{n:31}}))
    dispose(Traced.Last(Trace{{n:32}}))
    let kept=keep[Trace](Ok(Trace{{n:33}}))
    let inspected=keep_shared(&kept)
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
        r#"
fn by_value(value:Bool)->I64{match value{true=>{11},false=>{13}}}
fn by_shared(value:&Bool)->I64{match value{false=>{19},true=>{17}}}
fn by_exclusive(value:&mut Bool)->I64{
    match value{true=>{23},whole=>{*whole=true;29}}
}
fn nested(value:&&Bool)->I64{match value{true=>{31},false=>{37}}}
fn input(count:&mut I64)->Bool{*count=*count+1;false}
fn choose[T](flag:Bool,left:T,right:T)->T{match flag{true=>{left},false=>{right}}}
fn unreachable_tail(value:Bool)->I64{
    match value{true=>{41},false=>{43},whole=>{bytes()}}
}
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->Unit{let _=print_i64(self.n)}}
fn main()->Result[I64,IoError]{
    print_i64(by_value(true))?
    print_i64(by_value(false))?
    var flag=false
    print_i64(by_shared(&flag))?
    print_i64(by_exclusive(&mut flag))?
    print_i64(by_exclusive(&mut flag))?
    print_i64(nested(&&flag))?
    flag=false
    {
        var descriptor=&mut flag
        let layers=match &mut descriptor{true=>{loop{}},whole=>{whole}}
        **layers=true
    }
    print_i64(by_value(flag))?
    var count=0
    print_i64(match input(&mut count){true=>{1},false=>{2}})?
    print_i64(count)?
    print_i64(unreachable_tail(true))?
    {
        let winner=choose(false,Trace{n:47},Trace{n:53})
        print_i64(winner.n)?
    }
    Ok(0)
}
"#,
        "matching-bool",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n13\n19\n29\n23\n31\n11\n2\n1\n41\n47\n53\n53\n",
        b"",
    );
    check_source(
        "fn later()->I64{var values=list();let n=match values.at(0){true=>{1},false=>{0}};values.push(true);n}\nfn main()->I64{0}",
    )
    .unwrap();
}

#[test]
fn bool_patterns_require_complete_typed_coverage_and_ordinary_borrowing() {
    for (source, code) in [
        (
            "fn f(value:Bool)->I64{match value{true=>{1}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "fn f(value:Bool)->I64{match value{true=>{1},true=>{2},false=>{0}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "fn f(value:Bool)->I64{match value{whole=>{1},true=>{2}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "fn f(value:I64)->I64{match value{true=>{1},false=>{0}}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "fn f[T](value:T)->I64{match value{true=>{1},false=>{0}}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "enum E{A}\nfn f(value:Bool)->I64{match value{E.A=>{1},false=>{0}}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "fn f(value:Bool)->I64{match value{true=>{1},false=>{2},whole=>{missing}}}\nfn main()->I64{0}",
            "N002",
        ),
        (
            "fn f()->&Bool{let value=false;match &value{true=>{loop{}},whole=>{whole}}}\nfn main()->I64{0}",
            "B003",
        ),
        (
            "fn main()->I64{var value=false;var p=&mut value;match p{true=>{()},false=>{()}};*p= true;0}",
            "B001",
        ),
        (
            "fn main()->I64{var value=false;var p=&mut value;match &p{true=>{0},whole=>{**whole=true;0}}}",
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
            "enum E{A(Bytes),B}\nfn main()->I64{let e=E.A(bytes());match e{_=>{()}};let moved=e;0}",
            "B001",
        ),
        (
            "enum E{A(Bytes),B}\nfn touch(e:&E)->I64{0}\nfn main()->I64{let e=E.A(bytes());let f=&e;match e{_=>{()}};touch(f)}",
            "B002",
        ),
        (
            "enum Wrap['a]{Wrap(&'a mut I64)}\nfn f['a](wrapped:&Wrap['a])->I64{match wrapped{Wrap.Wrap(v)=>{**v=9;0}}}\nfn main()->I64{0}",
            "B004",
        ),
        (
            "struct Log{n:I64}\nimpl Drop for Log{fn drop(self:&mut Log)->Unit{}}\nenum E{Full(Log)}\nimpl Drop for E{fn drop(self:&mut E)->Unit{}}\nfn main()->I64{match E.Full(Log{n:1}){E.Full(_)=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(I64),B}\nfn f(e:&E)->I64{match e{E.A(n)=>{n},E.B=>{0}}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "struct R{n:I64}\nenum E['a]{Full(&'a R)}\nfn f['a](e:&E['a])->I64{match e{E.Full(R{n})=>{*n}}}\nfn main()->I64{0}",
            "T010",
        ),
        (
            "fn main()->I64{var n=7;var p=&mut n;match p{_=>{()}};*p}",
            "B001",
        ),
        (
            "enum E{A(I64),B}\nfn f(e:&E)->&I64{match e{E.B=>{loop{}},whole=>{whole}}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "enum E{A(I64),B}\nfn f()->&E{let e=E.A(1);match &e{E.B=>{loop{}},whole=>{whole}}}\nfn main()->I64{0}",
            "B003",
        ),
        (
            "enum E{A(I64),B}\nfn main()->I64{var e=E.A(1);var p=&mut e;let q=match p{E.B=>{loop{}},whole=>{whole}};match p{_=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(I64),B}\nfn main()->I64{var e=E.A(1);var p=&mut e;match &p{E.B=>{0},whole=>{**whole=E.B;0}}}",
            "B004",
        ),
        (
            "fn keep[T](value:Result[T,I64])->Result[T,I64]{match value{Err(_)=>{loop{}},whole=>{whole}}}\nfn bad()->Result[&I64,I64]{let n=1;keep(Ok(&n))}\nfn main()->I64{0}",
            "B003",
        ),
        (
            "enum E{A(I64),B}\nfn f(e:E)->I64{match e{whole=>{0},other=>{1}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "enum E{Empty,Full(I64)}\nfn f(e:E)->I64{match e{Empty()=>{0},E.Full(n)=>{n}}}\nfn main()->I64{0}",
            "N002",
        ),
        (
            "struct Inner{n:I64}\nstruct Holder['a]{v:&'a mut Inner}\nfn main()->I64{var inner=Inner{n:1};var holder=Holder{v:&mut inner};let Holder{v:Inner{n}}=holder;n}",
            "T010",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}
