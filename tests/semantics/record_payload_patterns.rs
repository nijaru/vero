use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn record_predicates_cover_products_and_wait_for_ordinary_width_inference() {
    for source in [
        "struct R{a:Bool,b:Bool};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:true,b:true})=>{1},Ok(R{b:false,a:true})=>{2},Ok(R{a:false,b:true})=>{3},Ok(R{a:false,b:false})=>{4}}}",
        "struct R{n:U8};fn f(v:Result[R,I64])->I64{match v{Ok(R{n:0..=9})=>{1},_=>{2}}}",
        "struct Pair[A,B]{a:A,b:B};fn make[T](v:T)->Result[T,Never]{Ok(v)};fn f()->I64{let v=make(Pair{a:7,b:8});match v{Ok(Pair{a:-9223372036854775808..=9223372036854775807,b:-9223372036854775808..=9223372036854775807})=>{1},Ok(_)=>{false}}}",
        "@derive(Copy) struct Pair[A,B]{a:A,b:B};fn make[T](v:T)->Result[T,Never]{Ok(v)};fn witness(v:ref Pair[U8,U16])->void{};fn f()->I64{let v=Pair{a:7,b:300};let result=match make(v){Ok(Pair{a:0..=255,b:0..=65535})=>{1},Ok(_)=>{false}};witness(ref v);result}",
    ] {
        check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn record_predicates_reject_holes_wrong_types_and_ownership_shortcuts() {
    for (source, code, message) in [
        (
            "struct R{a:Bool,b:Bool};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:true,b:true})=>{1},Ok(R{a:false,b:false})=>{2}}}",
            "T004",
            "every case",
        ),
        (
            "struct R{a:U8,b:U8};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:0..=127,b:0..=127})=>{1},Ok(R{a:128..=255,b:128..=255})=>{2}}}",
            "T004",
            "every case",
        ),
        (
            "struct R{a:Bool,b:Bool};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:true,b:false})=>{1},Ok(R{b:false,a:true})=>{2},_=>{3}}}",
            "T004",
            "duplicate",
        ),
        (
            "struct R{a:Bool,n:U8};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:true,n:256..=0})=>{1},_=>{2}}}",
            "T001",
            "",
        ),
        (
            "struct R{a:Bool,n:U8};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:true,n:5..=3})=>{missing},_=>{2}}}",
            "N002",
            "missing",
        ),
        (
            "struct R[T]{a:Bool,n:T};fn f[T](v:Result[R[T],Never])->I64{match v{Ok(R{a:true,n:0..=9})=>{1},_=>{2}}}",
            "T001",
            "",
        ),
        (
            "struct R{a:Bool};fn f(v:R)->void{let R{a:true}=v}",
            "T004",
            "refutable",
        ),
        (
            "struct R{a:Bool,n:Bytes};impl Drop for R{fn drop(self:mut R)->void{}};fn f(v:Result[R,Never])->I64{match v{Ok(R{a:true,n})=>{I64.from(n.len())},_=>{2}}}",
            "B001",
            "custom Drop",
        ),
        (
            "struct R{flag:Bool,n:I64};enum E['d]{Full(mut[d] R),Empty};fn f['h,'d](v:mut[h] E['d])->mut[d] I64{match v{E.Full(R{flag:true,n})=>{n},E.Full(R{flag:false,n})=>{n},E.Empty=>{loop{}}}}",
            "B003",
            "",
        ),
        (
            "struct R{flag:Bool,n:I64};enum E['d]{Full(mut[d] R),Empty};fn f(v:ref E)->void{let _=match v{E.Full(R{flag:true,n})=>{deref n=1},_=>{()}}}",
            "B004",
            "",
        ),
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}

#[test]
fn product_explosion_reports_the_coverage_budget_not_nonexhaustiveness() {
    // Each independent pair excludes only false/false, multiplying remaining
    // rectangles. A final catchall makes the source plainly exhaustive.
    let fields = (0..24)
        .map(|n| format!("f{n}:Bool"))
        .collect::<Vec<_>>()
        .join(",");
    let arms = (0..12)
        .map(|n| format!("Ok(R{{f{}:false,f{}:false,..}})=>{{()}},", 2 * n, 2 * n + 1))
        .collect::<String>();
    let source =
        format!("struct R{{{fields}}};fn f(v:Result[R,Never])->void{{match v{{{arms}_=>{{()}}}}}}");
    let error = check_source(&source).err().expect("coverage work limit");
    assert_eq!(error.code, "T010");
    assert!(error.message.contains("implementation budget"), "{error:?}");
}

const NATIVE: &str = r#"
struct Grid{a:U8,b:U8}
fn grid(v:Result[Grid,Never])->I64{
    match v{
        Ok(Grid{a:8..=3,b:0..=255})=>{false},
        Ok(Grid{a:0..=9,b:0..=9})=>{1},
        Ok(Grid{b:5..=19,a:0..=19})=>{2},
        Ok(Grid{a:20..=255,..})=>{3},
        Ok(Grid{a:0..=19,..})=>{4}
    }
}
struct Pair[T]{a:T,b:T}
struct Mixed[T]{n:T,b:Bool}
fn sure[T](v:T)->Result[T,Never]{Ok(v)}
fn width_independent_catchall()->U8{
    let n=0
    match sure(Mixed{n,b:false}){Ok(Mixed{n:0..=255,b:true})=>{1},_=>{n}}
}
fn width_independent_payload()->U8{
    let n=0
    match sure(Mixed{n,b:false}){Ok(Mixed{n:0..=255,b:true})=>{1},Ok(Mixed{n:value,..})=>{value}}
}
fn signed_remaining()->I8{
    let n=-1
    match sure(Mixed{n,b:true}){Ok(Mixed{n:0..=127,..})=>{1},Ok(Mixed{n:value,..})=>{value}}
}
fn signed_root_remaining()->I8{let n=-1;match n{0..=127=>{1},_=>{n}}}
fn split_root_remaining()->U8{let n=7;match n{0..=127=>{1},_=>{n}}}
fn split_payload_remaining()->U8{
    let n=7
    match sure(Mixed{n,b:true}){Ok(Mixed{n:0..=127,..})=>{1},Ok(Mixed{n:value,..})=>{value}}
}
fn refined_candidate()->I8{
    let n=7
    match sure(Mixed{n,b:true}){
        Ok(Mixed{n:-128..=127,b:true})=>{n},
        Ok(Mixed{b:true,..})=>{false},
        Ok(Mixed{b:false,..})=>{0}
    }
}
enum Choice[T]{Empty,Value(T)}
fn root_remaining(flag:Bool)->U8{
    let n=8
    let v=if flag{Choice.Empty()}else{Choice.Value(Pair{a:n,b:n})}
    match v{Choice.Value(Pair{a:0..=255,b:0..=255})=>{1},Choice.Value(_)=>{2},_=>{n}}
}
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct Package{first:Trace,flag:Bool,code:U8,last:Trace}
enum Event{Data(Package),Other(Trace)}
fn head(count:mut I64)->Event{
    deref count=deref count+1
    Event.Data(Package{first:Trace{n:11},flag:true,code:40,last:Trace{n:12}})
}
fn select(v:Event)->I64{
    match v{
        Event.Data(Package{first:kept,flag:true,code:0..=9,..})=>{1000+kept.n},
        Event.Data(Package{first:kept,flag:true,code:10..=255,..})=>{2000+kept.n},
        Event.Data(Package{flag:false,..})=>{3000},
        Event.Other(kept)=>{4000+kept.n}
    }
}
struct Wrap[T]{code:U8,payload:T}
fn extract[T](v:Result[Wrap[T],Never])->T{
    match v{Ok(Wrap{code:0..=9,payload})=>{payload},Ok(Wrap{code:10..=255,payload})=>{payload}}
}
struct Watched{flag:Bool,code:U8,value:I64}
impl Drop for Watched{fn drop(self:mut Watched)->void{let _=print_i64(self.value)}}
struct Layer['d]{inner:mut[d] Watched}
enum Borrow['d]{Full(Layer['d]),Empty}
fn project['d](v:Borrow['d])->mut[d] I64{
    match v{
        Borrow.Full(Layer{inner:Watched{flag:true,code:0..=9,value}})=>{value},
        Borrow.Full(Layer{inner:Watched{flag:true,code:10..=255,value}})=>{value},
        Borrow.Full(Layer{inner:Watched{flag:false,value,..}})=>{value},
        Borrow.Empty=>{loop{}}
    }
}
fn inspect(v:ref Borrow)->I64{
    match v{
        Borrow.Full(Layer{inner:Watched{flag:true,code:10..=255,value}})=>{deref value},
        Borrow.Full(_)=>{0},Borrow.Empty=>{0}
    }
}
struct Edge[T]{flag:Bool,n:T}
fn main()->Result[I64,IoError]{
    var failures=0
    var a=0
    while a<256{
        var b=0
        while b<256{
            let expected=if a<10 and b<10{1}else{if a<20 and b>=5 and b<20{2}else{if a>=20{3}else{4}}}
            if grid(Ok(Grid{a:U8.from(a),b:U8.from(b)}))!=expected{failures=failures+1}
            b=b+1
        }
        a=a+1
    }
    print_i64(failures)?
    print_i64(I64.from(root_remaining(true)))?;print_i64(I64.from(root_remaining(false)))?
    print_i64(I64.from(width_independent_catchall()))?;print_i64(I64.from(width_independent_payload()))?
    print_i64(I64.from(signed_remaining()))?;print_i64(I64.from(signed_root_remaining()))?
    print_i64(I64.from(split_root_remaining()))?;print_i64(I64.from(split_payload_remaining()))?
    print_i64(I64.from(refined_candidate()))?
    var count=0
    print_i64(select(head(mut count)))?;print_i64(count)?
    print_i64(select(Event.Data(Package{first:Trace{n:21},flag:false,code:40,last:Trace{n:22}})))?
    print_i64(select(Event.Other(Trace{n:29})))?
    let item=extract(Ok(Wrap{code:40,payload:Trace{n:31}}))
    print_i64(item.n)?;let _=item
    {
        var watched=Watched{flag:true,code:40,value:50}
        let v=Borrow.Full(Layer{inner:mut watched})
        print_i64(inspect(ref v))?
        let value=project(v)
        deref value=60
    }
"#;

#[test]
fn native_record_tests_select_all_fields_before_transfer_and_cleanup() {
    let kinds = [
        ("I8", i8::MIN as i128, i8::MAX as i128),
        ("I16", i16::MIN as i128, i16::MAX as i128),
        ("I32", i32::MIN as i128, i32::MAX as i128),
        ("I64", i64::MIN as i128, i64::MAX as i128),
        ("U8", 0, u8::MAX as i128),
        ("U16", 0, u16::MAX as i128),
        ("U32", 0, u32::MAX as i128),
        ("U64", 0, u64::MAX as i128),
    ];
    let mut source = NATIVE.to_owned();
    for (name, min, max) in kinds {
        source.push_str(&format!("print_i64(edge_{name}(Ok(Edge{{flag:true,n:{min}}})))?;print_i64(edge_{name}(Ok(Edge{{flag:true,n:{max}}})))?;print_i64(edge_{name}(Ok(Edge{{flag:false,n:{max}}})))?\n"));
    }
    source.push_str("Ok(0)}\n");
    for (name, min, max) in kinds {
        source.push_str(&format!("fn edge_{name}(v:Result[Edge[{name}],Never])->I64{{match v{{Ok(Edge{{n:{min},flag:true}})=>{{1}},Ok(Edge{{flag:true,n:{min}..={max}}})=>{{2}},Ok(Edge{{flag:false,..}})=>{{3}}}}}}\n"));
    }
    let formatted = vero::format_source(&source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "record-payload-patterns");
    let mut expected = String::from(
        "0\n8\n1\n0\n0\n-1\n-1\n1\n1\n7\n12\n11\n2011\n1\n21\n22\n3000\n29\n4029\n31\n31\n50\n60\n",
    );
    for _ in kinds {
        expected.push_str("1\n2\n3\n");
    }
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
}
