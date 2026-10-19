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
            "enum E{A(I64),B}\nfn f(e:E)->I64{match e{E.A(n)=>{n},whole=>{0}}}\nfn main()->I64{0}",
            "T010",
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
