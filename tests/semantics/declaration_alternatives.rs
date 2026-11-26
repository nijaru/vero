use crate::support;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn joint_coverage_uses_complete_products_and_final_ordinary_types() {
    for source in [
        "fn f[T](v:Result[T,T])->T{let Ok(n)|Err(n)=v;n}",
        "fn f(v:bool)->void{let true|false=v;()}",
        "fn f(v:u8)->void{let 0..=127|64..=255=v;()}",
        "fn f()->void{let 0..=127|128..=255:u8=1;()}",
        "struct R[T]{n:T,tag:T};fn f()->u8{let R{n:x,tag:(0..=127|128..=255)}=R{n:1,tag:1};x}",
        "struct R{a:bool,b:bool};fn f(v:R)->void{let R{a:(true|false),b:(true|false)}=v;()}",
        "enum E{A(Result[bool,u8]),B,Dead(never)};fn f(v:E)->void{let E.A((Ok(true)|Ok(false)|Err(0..=255)))|E.B=v;()}",
        "enum Inner{Dead(never)};enum E{A(Inner),B(bool)};fn f(v:E)->void{let E.B((true|false))=v;()}",
        "fn f[origin a,origin b,origin r](v:Result[ref[a] i64,ref[b] i64])->ref[r] i64 where origin a:r,origin b:r{let Ok(x)|Err(x)=v;x}",
        "fn f[origin a](v:mut[a] Result[i64,i64])->mut[a] i64{let Ok(x)|Err(x)=v;x}",
        "fn f(v:Result[i64,i64])->i64{var Ok(x)|Err(x)=v;x=x+1;x}",
        "fn f[T:Copy](v:Result[T,T])->T{let Ok(x)|Err(x)=v;let y=x;x}",
        "fn f[T](v:Result[T,T])->void{let Ok(_)|Err(_)=v;()}",
        "struct D{n:i64};fn f()->i64{let D{n:x}|D{n:x}:D=loop{}}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn declarations_reject_holes_changed_contracts_and_actual_escapes() {
    for (source, code, message) in [
        (
            "fn f(v:bool)->void{let true|true=v;()}",
            "T004",
            "every case",
        ),
        (
            "struct R{a:bool,b:bool};fn f(v:R)->void{let R{a:true,b:true}|R{a:false,b:false}=v;()}",
            "T004",
            "every case",
        ),
        (
            "fn f[E](v:Result[i64,E])->i64{let Ok(n)|Ok(n)=v;n}",
            "T004",
            "every case",
        ),
        (
            "fn f(v:u8)->void{let 0..=254|0..=127=v;()}",
            "T004",
            "every case",
        ),
        ("fn f(v:u8)->void{let 0..=255|256=v;()}", "T001", ""),
        (
            "struct D{n:Bytes};impl Drop for D{fn drop(self:mut D)->void{()}};fn f()->i64{let D{n:x}|D{n:x}:D=loop{}}",
            "B001",
            "custom Drop",
        ),
        (
            "struct D{n:Bytes};impl Drop for D{fn drop(self:mut D)->void{()}};struct R{d:D,tag:bool};fn f()->i64{let R{d:D{n:x},tag:true}|R{d:D{n:x},tag:false}:R=loop{}}",
            "B001",
            "custom Drop",
        ),
        (
            "fn f()->u8{let 0..=127|128..=255=1;1}",
            "T004",
            "every case",
        ),
        (
            "fn f(v:Result[i64,i64])->i64{let Ok(x)|Err(y)=v;x}",
            "N001",
            "same names",
        ),
        (
            "fn f(v:Result[i64,bool])->i64{let Ok(x)|Err(x)=v;x}",
            "T001",
            "",
        ),
        (
            "fn f(v:Result[i64,i64])->i64{let Ok(var x)|Err(x)=v;x}",
            "T001",
            "same binding permissions",
        ),
        (
            "fn f[T](v:Result[T,T])->T{let Ok(x)|Err(x)=v;let y=x;x}",
            "B001",
            "",
        ),
        (
            "fn f()->ref[static] i64{let Ok(x)|Err(x):Result[i64,i64]=Ok(1);ref x}",
            "B003",
            "",
        ),
        (
            "fn f(v:ref Result[i64,i64])->void{let Ok(var x)|Err(var x)=v;deref x=2}",
            "B004",
            "",
        ),
        (
            "struct R[origin a]{r:ref[a] i64};fn bad[origin a,origin b](v:Result[R[origin a],R[origin b]])->R[origin a]{let Ok(x)|Err(x)=v;x}",
            "B003",
            "",
        ),
        (
            "fn bad[origin a,origin b](v:Result[ref[a] ref[a] i64,ref[b] ref[b] i64])->ref[a] ref[a] i64{let Ok(x)|Err(x)=v;x}",
            "B003",
            "",
        ),
        (
            "struct R[origin a]{r:ref[a] i64};fn bad[origin a,origin b,origin h](v:ref[h] Result[R[origin a],R[origin b]])->void{let Ok(x)|Err(x)=v;()}",
            "B003",
            "",
        ),
        (
            "enum E{A(i64),B(i64)};struct H[origin d]{r:mut[d] E};fn f[origin h,origin d](v:mut[h] H[origin d])->mut[d] i64{let H{r:E.A(n)}|H{r:E.B(n)}=v;n}",
            "B003",
            "",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}

#[test]
fn sequential_continuation_expansion_is_bounded_and_warnings_are_lexical() {
    let program = check_source("fn f(v:bool)->i64{let true|false=v;1;0}").unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");
    let source = format!(
        "fn f(v:bool)->i64{{{}0}}",
        "let true|false|true|false|true|false|true|false=v;".repeat(6)
    );
    let error = check_source(&source)
        .err()
        .expect("unbounded suffix expansion accepted");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
}

const NATIVE: &str = r#"
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct P{a:Trace,b:Trace,tag:bool}
fn order(v:P)->void{
    let prior=Trace{n:1}
    let P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=v
    let later=Trace{n:4}
    let x=Trace{n:5}
    let _=print_i64(100)
}
struct Aux{n:i64}
impl Drop for Aux{fn drop(self:mut Aux)->void{let _=print_i64(self.n)}}
impl Aux{fn out(self:ref Aux)->P{P{a:Trace{n:901},b:Trace{n:902},tag:false}}}
fn auxiliary()->void{let P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=(Aux{n:900}).out();let _=print_i64(300)}
fn take[T](v:Result[T,T])->T{let Ok(x)|Err(x)=v;x}
fn discarded[T](v:Result[T,T])->void{let Ok(_)|Err(_)=v;()}
fn called[T](x:T)->T{x}
fn wrapped(v:Result[i64,i64])->i64{10+{let Ok(n)|Err(n)=v;called(n)}}
fn conditional(flag:bool,v:Result[i64,i64])->i64{if flag{let Ok(n)|Err(n)=v;n}else{0}}
fn through_match(v:Result[i64,i64])->i64{match true{true=>{let Ok(n)|Err(n)=v;n},false=>{0}}}
fn view[origin a](v:mut[a] Result[i64,i64])->mut[a] i64{let Ok(n)|Err(n)=v;n}
fn returned(v:P)->Trace{
    let prior=Trace{n:6}
    let P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=v
    let later=Trace{n:7}
    return x
}
fn head_exit()->i64{let prior=Trace{n:400};let Ok(x)|Err(x):Result[i64,i64]={return 42}}
fn fail()->Result[void,i64]{Err(9)}
fn failed(v:P)->Result[void,i64]{
    let prior=Trace{n:8}
    let P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=v
    let later=Trace{n:9}
    fail()?
    Ok(())
}
fn jumped(v:P)->i64{loop{let P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=v;break x.n+y.n}}
fn repeated()->void{
    var i=0
    while i<2{
        let v=P{a:Trace{n:30+i*10},b:Trace{n:31+i*10},tag:i==0}
        let P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=v
        i=i+1
        continue
    }
}
fn inside(v:Result[i64,i64])->i64{let Ok(n)|Err(n)=v;var i=0;while i<n{i=i+1};i}
fn once(counter:mut i64)->P{deref counter=deref counter+1;P{a:Trace{n:11},b:Trace{n:12},tag:true}}
struct Cell{p:Trace,q:Trace,tag:bool}
struct Pair{left:Cell,right:Cell}
fn nested(v:Pair)->i64{
    let Pair{
        left:(Cell{tag:true,p:x,q:_}|Cell{p:_,q:x,..}),
        right:(Cell{tag:true,p:y,q:_}|Cell{p:_,q:y,..})
    }=v
    let _=print_i64(200)
    x.n*100+y.n
}
enum Watched{A(i64),B(i64)}
impl Drop for Watched{fn drop(self:mut Watched)->void{let Watched.A(n)|Watched.B(n)=ref deref self;let _=print_i64(deref n)}}
struct Holder[origin d]{r:mut[d] Watched}
fn detached[origin d](v:Holder[origin d])->mut[d] i64{let Holder{r:Watched.A(n)}|Holder{r:Watched.B(n)}=v;n}
fn main()->Result[i64,IoError]{
    auxiliary()
    print_i64(head_exit())?
    var counter=0
    order(once(mut counter));print_i64(counter)?
    order(P{a:Trace{n:21},b:Trace{n:22},tag:false})
    let item=take(Err(Trace{n:50}));print_i64(item.n)?;let _=item
    discarded(Ok(Trace{n:55}))
    print_i64(wrapped(Err(3)))?;print_i64(conditional(true,Ok(4)))?;print_i64(through_match(Err(5)))?
    var v:Result[i64,i64]=Err(60)
    {let n=view(mut v);deref n=61}
    print_i64(match ref v{Ok(n)|Err(n)=>{deref n}})?
    let item=returned(P{a:Trace{n:71},b:Trace{n:72},tag:false});print_i64(item.n)?;let _=item
    let _=failed(P{a:Trace{n:81},b:Trace{n:82},tag:false})
    print_i64(jumped(P{a:Trace{n:85},b:Trace{n:86},tag:false}))?
    repeated();print_i64(inside(Err(3)))?
    print_i64(nested(Pair{left:Cell{p:Trace{n:91},q:Trace{n:92},tag:true},right:Cell{p:Trace{n:101},q:Trace{n:102},tag:false}}))?
    {var watched=Watched.B(110);let n=detached(Holder{r:mut watched});deref n=111}
    Ok(0)
}
"#;

#[test]
fn native_declarations_complete_original_scopes_and_protect_results() {
    let formatted = vero::format_source(NATIVE).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "declaration-alternatives");
    expect(&Command::new(binary).output().unwrap(),0,
        b"900\n300\n901\n902\n400\n42\n100\n5\n4\n12\n11\n1\n1\n100\n5\n4\n21\n22\n1\n50\n50\n55\n13\n4\n5\n61\n7\n72\n6\n71\n71\n9\n81\n82\n8\n85\n86\n171\n31\n30\n40\n41\n3\n92\n101\n200\n102\n91\n9202\n111\n",b"");
}
