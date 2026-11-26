use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn recursive_constructors_cover_tagged_products_and_public_empty_cases() {
    for source in [
        "enum N{A(Result[bool,u8]),B,Dead(never)};struct R{inner:N,flag:bool};fn f(v:R)->i64{match v{R{inner:N.A(Ok(true)),..}=>{1},R{inner:N.A(Ok(false)),..}=>{2},R{inner:N.A(Err(0..=127)),..}=>{3},R{inner:N.A(Err(128..=255)),..}=>{4},R{inner:N.B,..}=>{5}}}",
        "enum Inner{Only(never)};enum N{A(Inner),B(bool)};fn f(v:Result[N,never])->i64{match v{Ok(N.A(Inner.Only(_)))=>{false},Ok(N.B(true))=>{1},Ok(N.B(false))=>{2}}}",
        "enum E{A,B};struct R{a:E,b:E};fn f(v:R)->i64{match v{R{a:E.A,b:E.A}=>{1},R{a:E.A,b:E.B}=>{2},R{a:E.B,b:E.A}=>{3},R{a:E.B,b:E.B}=>{4}}}",
        "struct R[T]{inner:Result[i64,T]};fn empty[T]()->R[T]{R{inner:Ok(7)}};fn witness(v:ref R[never])->void{};fn f()->i64{let v=empty();let out=match ref v{R{inner:Ok(n)}=>{deref n},R{inner:Err(_)}=>{false}};witness(ref v);out}",
        "struct R[T]{inner:Result[i64,T],flag:bool};fn empty[T]()->R[T]{R{inner:Ok(7),flag:true}};fn witness(v:ref R[never])->void{};fn f()->i64{let v=empty();let out=match ref v{R{inner:Ok(_),..}=>{7},R{flag:true,..}=>{false},_=>{false}};witness(ref v);out}",
        "fn f[T](v:Result[Result[T,never],never])->T{let Ok(Ok(n))=v;n}",
        "fn f()->i64{let Ok(n):Result[i64,never]=Ok(7);n}",
        "fn make[T]()->Result[Result[List[T],never],never]{Ok(Ok(List[_].new()))};fn f()->i64{let Ok(Ok(items)):Result[Result[List[u8],never],never]=make();i64.from(items.len())}",
        "struct R[T]{n:T};fn f()->i64{let R{n}:R[u8]=R{n:7};let 0..=255:u8=n;i64.from(n)}",
        "enum E{Only,Dead(never)};fn f(v:ref E)->void{let E.Only=v;()}",
        "fn f(v:Result[u8,never])->u8{match v{Ok(0..=127)=>{0},Ok(128..=255)=>{255}}}",
    ] {
        check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn recursive_constructors_reject_gaps_refutable_declarations_and_bad_ownership() {
    for (source, code) in [
        (
            "enum E{A,B};struct R{a:E,b:E};fn f(v:R)->i64{match v{R{a:E.A,b:E.A}=>{1},R{a:E.B,b:E.B}=>{2}}}",
            "T004",
        ),
        (
            "enum E{A,B};fn f(v:Result[E,never])->i64{match v{Ok(E.A)=>{1}}}",
            "T004",
        ),
        ("fn f[T,E](v:Result[T,E])->T{let Ok(n)=v;n}", "T004"),
        ("fn f()->i64{let Ok(n)=Ok(7);n}", "T001"),
        ("fn f()->i64{let Ok(n):Result[i64,bool]=Ok(7);n}", "T004"),
        (
            "fn f(v:Result[bool,never])->void{let Ok(true)=v;()}",
            "T004",
        ),
        (
            "fn f(v:Result[u8,never])->void{let Ok(0..=127)=v;()}",
            "T004",
        ),
        (
            "enum E{A};enum Other{A};fn f(v:Result[E,never])->i64{match v{Ok(Other.A)=>{0}}}",
            "T001",
        ),
        (
            "enum E{A(never)};enum Other{A};fn f(v:Result[E,never])->i64{match v{Ok(Other.A)=>{0}}}",
            "T001",
        ),
        (
            "enum E{A(Bytes)};impl Drop for E{fn drop(self:mut E)->void{}};fn f(v:Result[E,never])->i64{match v{Ok(E.A(n))=>{i64.from(n.len())}}}",
            "B001",
        ),
        (
            "fn f(v:Result[Result[i64,never],never])->i64{match v{Ok(Ok(n))=>{missing}}}",
            "N002",
        ),
        (
            "struct Ticket{n:i64};fn f(v:Result[Result[Ticket,never],never])->i64{let item=match v{Ok(Ok(n))=>{n}};let _=item;match v{_=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(i64)};fn f(v:ref E)->void{match v{E.A(var n)=>{deref n=1}}}",
            "B004",
        ),
        (
            "enum E{A(i64)};struct Holder[origin d]{r:mut[d] E};fn f[origin h,origin d](v:mut[h] Holder[origin d])->mut[d] i64{match v{Holder{r:E.A(n)}=>{n}}}",
            "B003",
        ),
        (
            "fn f(v:Result[Result[u8,never],never])->i64{match v{Ok(Ok(256..=0))=>{0},_=>{1}}}",
            "T001",
        ),
    ] {
        let source = format!("{source}\nfn main()->i64{{0}}");
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("invalid program accepted: {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn scalar_axis_refresh_is_covered_by_the_match_budget() {
    let variants = (0..400)
        .map(|i| format!("V{i}(bool)"))
        .collect::<Vec<_>>()
        .join(",");
    let arms = (0..400)
        .map(|i| format!("E.V{i}(false)=>{{0}},E.V{i}(true)=>{{1}},"))
        .collect::<String>();
    let source =
        format!("enum E{{{variants}}};fn f(v:E)->i64{{match v{{{arms}}}}};fn main()->i64{{0}}");
    let error = check_source(&source)
        .err()
        .expect("coverage work must be bounded");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
}

const NATIVE: &str = r#"
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct Pair{a:Trace,b:Trace,flag:bool}
enum Choice[T]{Item(T),Empty}
fn choose(v:Choice[Result[Pair,i64]])->i64{
    match v{
        Choice.Item(Ok(Pair{flag:true,a,b:_}))=>{a.n+1000},
        Choice.Item(Ok(Pair{flag:false,a,b:_}))=>{a.n+2000},
        Choice.Item(Err(n))=>{n},
        Choice.Empty=>{3000}
    }
}
fn fallback(v:Choice[Result[Pair,i64]])->i64{
    match v{
        Choice.Item(Ok(Pair{flag:true,..}))=>{0},
        whole=>{match whole{Choice.Item(Ok(Pair{a,b,..}))=>{a.n+b.n},_=>{0}}}
    }
}
fn code(v:Result[Choice[u8],i64])->i64{
    match v{Ok(Choice.Item(0..=127))=>{1},Ok(Choice.Item(128..=255))=>{2},Ok(Choice.Empty)=>{3},Err(n)=>{n}}
}
fn signed(v:Result[Result[i8,never],never])->i64{
    match v{Ok(Ok(-128..=-1))=>{4},Ok(Ok(0..=127))=>{5}}
}
fn extract[T](v:Result[Result[T,never],never])->T{let Ok(Ok(n))=v;n}
enum Watched{Item(i64),Empty}
impl Drop for Watched{fn drop(self:mut Watched)->void{match ref deref self{Watched.Item(n)=>{let _=print_i64(deref n)},Watched.Empty=>{()}}}}
struct Holder[origin d]{r:mut[d] Watched}
fn detached[origin d](v:Holder[origin d])->mut[d] i64{match v{Holder{r:Watched.Item(n)}=>{n},Holder{r:Watched.Empty}=>{loop{}}}}
fn borrowed[origin h,origin d](v:mut[h] Holder[origin d])->mut[h] i64{match v{Holder{r:Watched.Item(n)}=>{n},Holder{r:Watched.Empty}=>{loop{}}}}
fn inspect(v:ref Holder)->i64{match v{Holder{r:Watched.Item(n)}=>{deref n},Holder{r:Watched.Empty}=>{0}}}
enum Inner{Only(never)}
enum Outer{Dead(Inner),Live(bool)}
fn live(v:Result[Outer,never])->i64{match v{Ok(Outer.Dead(Inner.Only(_)))=>{false},Ok(Outer.Live(true))=>{1},Ok(Outer.Live(false))=>{2}}}
fn once(counter:mut i64)->Choice[Result[Pair,i64]]{deref counter=deref counter+1;Choice.Item(Ok(Pair{a:Trace{n:11},b:Trace{n:12},flag:true}))}
fn main()->Result[i64,IoError]{
    var counter=0
    print_i64(choose(once(mut counter)))?
    print_i64(counter)?
    print_i64(choose(Choice.Item(Ok(Pair{a:Trace{n:21},b:Trace{n:22},flag:false}))))?
    print_i64(choose(Choice.Item(Err(77))))?
    print_i64(choose(Choice.Empty))?
    print_i64(fallback(Choice.Item(Ok(Pair{a:Trace{n:31},b:Trace{n:32},flag:false}))))?
    let item=extract(Ok(Ok(Trace{n:41})))
    print_i64(item.n)?;let _=item
    {
        var value=Watched.Item(50)
        let holder=Holder{r:mut value}
        print_i64(inspect(ref holder))?
        let n=detached(holder);deref n=60
    }
    {
        var value=Watched.Item(70)
        var holder=Holder{r:mut value}
        {let n=borrowed(mut holder);deref n=80}
        print_i64(inspect(ref holder))?
    }
    print_i64(live(Ok(Outer.Live(true))))?
    print_i64(live(Ok(Outer.Live(false))))?
    print_i64(code(Ok(Choice.Item(0))))?;print_i64(code(Ok(Choice.Item(255))))?
    print_i64(code(Ok(Choice.Empty)))?
    print_i64(signed(Ok(Ok(-128))))?;print_i64(signed(Ok(Ok(127))))?
    let Ok(Ok(var n)):Result[Result[i64,never],never]=extract_source()
    n=n+1;print_i64(n)?
    Ok(0)
}
fn extract_source()->Result[Result[i64,never],never]{Ok(Ok(90))}
"#;

#[test]
fn native_constructor_tests_dominate_payload_reads_and_acquisition() {
    let formatted = vero::format_source(NATIVE).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "constructor-patterns");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n11\n1011\n1\n22\n21\n2021\n77\n3000\n32\n31\n63\n41\n41\n50\n60\n80\n80\n1\n2\n1\n2\n3\n4\n5\n91\n",
        b"",
    );
}
