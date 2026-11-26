use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn record_match_checks_products_inference_and_uninhabited_heads() {
    for source in [
        "struct R{a:Bool,b:Bool};fn f(v:R)->I64{match v{R{a:true,b:true}=>{1},R{b:false,a:true}=>{2},R{a:false,b:true}=>{3},R{a:false,b:false}=>{4}}}",
        "struct R[T]{n:T};type Byte=R[U8];fn f(v:Byte)->I64{match v{Byte{n:0..=127}=>{1},R[U8]{n:128..=255}=>{2}}}",
        "struct R{};fn f(v:R)->I64{match v{R{}=>{4}}}",
        "struct R{b:Bool,never:Never};fn f(v:R)->I64{match v{R{b:true,..}=>{false}}};fn empty(v:R)->Never{match v{}}",
        "struct Pair[A,B]{a:A,b:B};fn f()->I64{let v=Pair{a:7,b:8};match v{Pair{a:-9223372036854775808..=9223372036854775807,b:-9223372036854775808..=9223372036854775807}=>{1},_=>{false}}}",
        "@derive(Copy) struct Pair[A,B]{a:A,b:B};fn witness(v:ref Pair[U8,U16])->void{};fn f()->I64{let v=Pair{a:7,b:300};let out=match v{Pair{a:0..=255,b:0..=65535}=>{1},_=>{false}};witness(ref v);out}",
        "struct Box[T]{n:T};fn empty[T]()->Box[List[T]]{Box{n:list()}};fn identity[T](v:T)->T{v};fn f()->I64{match identity(empty()){Box[List[U8]]{n}=>{I64.from(n.len())}}}",
    ] {
        check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn record_match_rejects_gaps_invalid_decomposition_and_loan_escape() {
    for (source, code, message) in [
        (
            "struct Dead{never:Never};struct Pair{a:I64,b:I64};fn f(v:Dead)->I64{match v{Pair{a,b}=>{a}}}",
            "T001",
            "",
        ),
        (
            "struct Dead{never:Never};struct Pair{a:I64,b:I64};fn f(v:Result[Dead,Never])->I64{match v{Ok(Pair{a,b})=>{a}}}",
            "T001",
            "",
        ),
        (
            "struct Dead{never:Never};struct Pair{a:I64,b:I64};fn f(v:Dead)->I64{let Pair{a,b}=v;a}",
            "T001",
            "",
        ),
        (
            "struct R[T]{a:T,never:Never};fn f(v:R[I64])->I64{match v{R[Bool]{a,..}=>{0}}}",
            "T001",
            "",
        ),
        (
            "struct R{a:Bool,b:Bool};fn f(v:R)->I64{match v{R{a:true,b:true}=>{1},R{a:false,b:false}=>{2}}}",
            "T004",
            "every case",
        ),
        (
            "struct R{a:U8,b:U8};fn f(v:R)->I64{match v{R{a:0..=127,b:0..=127}=>{1},R{a:128..=255,b:128..=255}=>{2}}}",
            "T004",
            "every case",
        ),
        (
            "struct R{a:Bool,b:Bool};fn f(v:R)->I64{match v{R{a:true,b:false}=>{1},R{b:false,a:true}=>{2},_=>{3}}}",
            "T004",
            "duplicate",
        ),
        (
            "struct R{a:Bool};fn f(v:R)->I64{match v{_=>{1},R{a:true}=>{2}}}",
            "T004",
            "final",
        ),
        (
            "struct R{a:Bool,b:Bool};fn f(v:R)->I64{match v{R{a:x,b:x}=>{1}}}",
            "N001",
            "duplicate binding",
        ),
        (
            "struct R{a:Bool,b:Bool};fn f(v:R)->I64{match v{R{a}=>{1}}}",
            "T001",
            "every field",
        ),
        (
            "struct R{a:U8};fn f(v:R)->I64{match v{R{a:256..=0}=>{1},_=>{2}}}",
            "T001",
            "",
        ),
        (
            "struct R{a:U8};fn f(v:R)->I64{match v{R{a:5..=3}=>{missing},_=>{2}}}",
            "N002",
            "missing",
        ),
        (
            "struct R{a:Bytes};impl Drop for R{fn drop(self:mut R)->void{}};fn f(v:R)->Bytes{match v{R{a}=>{a}}}",
            "B001",
            "custom Drop",
        ),
        (
            "struct R{n:I64};struct Holder['d]{r:mut[d] R};fn f['h,'d](v:mut[h] Holder['d])->mut[d] I64{match v{Holder{r:R{n}}=>{n}}}",
            "B003",
            "",
        ),
        (
            "struct R{n:I64};fn f(v:ref R)->void{match v{R{n:var value}=>{deref value=1}}}",
            "B004",
            "",
        ),
        (
            "struct R{n:Bytes};fn f(v:R)->Bytes{let out=match v{R{n}=>{n}};let _=v;out}",
            "B001",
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

const NATIVE: &str = r#"
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct Bag{first:Trace,flag:Bool,code:U8,last:Trace}
fn head(count:mut I64)->Bag{deref count=deref count+1;Bag{first:Trace{n:11},flag:true,code:40,last:Trace{n:12}}}
fn select(v:Bag)->I64{
    match v{
        Bag{first:kept,flag:true,code:0..=9,..}=>{1000+kept.n},
        Bag{first:kept,flag:true,code:10..=255,..}=>{2000+kept.n},
        Bag{flag:false,..}=>{3000}
    }
}
fn whole(v:Bag)->I64{
    match v{Bag{flag:true,code:0..=9,..}=>{0},rest=>{let _=print_i64(90);rest.first.n+rest.last.n}}
}
struct Wrap[T]{flag:Bool,item:T}
fn extract[T](v:Wrap[T])->T{match v{Wrap{flag:true,item}=>{item},Wrap{flag:false,item}=>{item}}}
struct R{flag:Bool,n:I64}
impl Drop for R{fn drop(self:mut R)->void{let _=print_i64(self.n)}}
struct Holder['d]{inner:mut[d] R}
fn detached['d](v:Holder['d])->mut[d] I64{
    match v{Holder{inner:R{flag:true,n}}=>{n},Holder{inner:R{flag:false,n}}=>{n}}
}
fn borrowed['h,'d](v:mut[h] Holder['d])->mut[h] I64{match v{Holder{inner:R{n,..}}=>{n}}}
fn inspect(v:ref Holder)->I64{match v{Holder{inner:R{flag:true,n}}=>{deref n},_=>{0}}}
fn layers['s,'d](v:ref[s] ref[d] R)->ref[s] ref[d] R{match v{R{flag:false,..}=>{v},rest=>{rest}}}
struct Mixed[T]{n:T,b:Bool}
fn refined()->I8{
    let n=7
    match (Mixed{n,b:true}){
        # Body context fixes the width before the next candidate.
        Mixed{n:-128..=127,b:true}=>{n},
        Mixed{b:true,..}=>{false},
        Mixed{b:false,..}=>{0}
    }
}
fn remaining()->U8{let n=0;match (Mixed{n,b:false}){Mixed{n:0..=255,b:true}=>{1},_=>{n}}}
fn split()->U8{let n=7;match (Mixed{n,b:true}){Mixed{n:0..=127,..}=>{1},Mixed{n:value,..}=>{value}}}
struct Empty{}
fn empty(v:Empty)->I64{match v{Empty{}=>{4}}}
fn main()->Result[I64,IoError]{
    var count=0
    print_i64(select(head(mut count)))?;print_i64(count)?
    print_i64(select(Bag{first:Trace{n:21},flag:false,code:40,last:Trace{n:22}}))?
    print_i64(whole(Bag{first:Trace{n:41},flag:true,code:40,last:Trace{n:42}}))?
    let item=extract(Wrap{flag:true,item:Trace{n:31}})
    print_i64(item.n)?;let _=item
    {
        var r=R{flag:true,n:50}
        let holder=Holder{inner:mut r}
        print_i64(inspect(ref holder))?
        let n=detached(holder)
        deref n=60
    }
    {
        var r=R{flag:true,n:70}
        var holder=Holder{inner:mut r}
        {let n=borrowed(mut holder);deref n=80}
        print_i64(inspect(ref holder))?
    }
    {
        let r=R{flag:true,n:100}
        let inner=ref r
        print_i64(layers(ref inner).n)?
    }
    print_i64(I64.from(refined()))?;print_i64(I64.from(remaining()))?;print_i64(I64.from(split()))?
    print_i64(empty(Empty{}))?
    match (Wrap{flag:true,item:5}){Wrap{flag:true,item:var n}=>{n=n+1;print_i64(n)?},_=>{()}}
    Ok(0)
}
"#;

#[test]
fn native_root_records_keep_acquisition_cleanup_and_descriptor_layers() {
    let formatted = vero::format_source(NATIVE).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    assert!(formatted.contains("n: -128 ..= 127"), "{formatted}");
    assert!(formatted.contains("# Body context fixes"), "{formatted}");
    let directory = Directory::new();
    let binary = directory.build(&formatted, "record-match");
    expect(&Command::new(binary).output().unwrap(), 0,
        b"12\n11\n2011\n1\n21\n22\n3000\n90\n41\n42\n83\n31\n31\n50\n60\n80\n80\n100\n100\n7\n0\n1\n4\n6\n", b"");
}
