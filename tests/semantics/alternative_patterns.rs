use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn alternatives_share_names_types_and_joint_match_coverage() {
    for source in [
        "fn f[T](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{x}}}",
        "enum E[T]{A(T),B(T)};fn make[T](x:T)->E[T]{E.A(x)};fn f()->i16{let e=make(1);match e{E.A(-128..=127)=>{loop{}},E.B(0..=255)=>{loop{}},E.A(n)|E.B(n)=>{n}}}",
        "fn f[T:Copy](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{let y=x;x}}}",
        "fn f[origin a,origin b,origin r](v:Result[ref[a] i64,ref[b] i64])->ref[r] i64 where origin a:r,origin b:r{match v{Ok(x)|Err(x)=>{x}}}",
        "struct R[origin a]{r:ref[a] i64};fn f[origin a,origin b](v:Result[R[origin a],R[origin b]])->R[origin a] where origin a:b,origin b:a{match v{Ok(x)|Err(x)=>{x}}}",
        "enum E{A(i64),B(i64)};struct H[origin d]{r:mut[d] E};fn f[origin d](v:H[origin d])->mut[d] i64{match v{H{r:E.A(n)}|H{r:E.B(n)}=>{n}}}",
        "fn f(v:bool)->i64{match v{true|true|false=>{1}}}",
        "fn f(v:u8)->i64{match v{0..=127|64..=255=>{1}}}",
        "struct R{a:bool,b:bool};fn f(v:R)->i64{match v{R{a:(true|false),b:(false|true)}=>{1}}}",
        "enum E{A(i64),B(i64)};fn f(v:Result[E,never])->i64{match v{Ok((E.A(n)|E.B(n)))=>{n}}}",
        "struct P{a:i64,b:i64};enum E{A(P),B(P)};fn f(v:E)->i64{match v{E.A(P{a:x,b:y})|E.B(P{b:y,a:x})=>{x+y}}}",
        "fn f[origin a](v:mut[a] Result[i64,i64])->mut[a] i64{match v{Ok(n)|Err(n)=>{n}}}",
        "fn f(v:ref Result[i64,i64])->i64{match v{Ok(var n)|Err(var n)=>{let v=deref n;n=n;v}}}",
        "fn f[T](v:T)->T{match v{x|x=>{x}}}",
        "fn f(v:Result[bool,never])->i64{match v{Ok((true|(true|false)))=>{1}}}",
        "enum E{Dead(never),Live};fn f(v:E)->i64{match v{E.Dead(_)|E.Live=>{1}}}",
    ] {
        check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn alternatives_reject_changed_contracts_and_preserve_source_checks() {
    for (source, code, message) in [
        (
            "fn f(v:Result[i64,i64])->i64{match v{Ok(x)|Err(y)=>{0}}}",
            "N001",
            "same names",
        ),
        (
            "fn f(v:Result[i64,bool])->i64{match v{Ok(x)|Err(x)=>{0}}}",
            "T001",
            "",
        ),
        (
            "fn f(v:Result[i64,i64])->i64{match v{Ok(var x)|Err(x)=>{0}}}",
            "T001",
            "same binding permissions",
        ),
        (
            "struct P{a:i64,b:i64};fn f(v:P)->i64{match v{P{a:x,b:x}|P{a:x,b:_}=>{0}}}",
            "N001",
            "duplicate binding",
        ),
        (
            "fn f(v:bool)->i64{match v{true|true=>{0}}}",
            "T004",
            "every case",
        ),
        (
            "fn f(v:bool)->i64{match v{true|false=>{1},true=>{2}}}",
            "T004",
            "duplicate",
        ),
        (
            "fn f(v:bool)->i64{match v{_|true=>{1},false=>{2}}}",
            "T004",
            "final match arm",
        ),
        ("fn f(v:u8)->i64{match v{0..=255|256..=0=>{1}}}", "T001", ""),
        (
            "fn f(v:bool)->i64{match v{true|false=>{missing}}}",
            "N002",
            "",
        ),
        (
            "struct T{n:i64};fn f(v:Result[T,T])->i64{match v{Ok(x)|Err(x)=>{let _=x;x.n}}}",
            "B001",
            "",
        ),
        (
            "enum E{A(Bytes),B(Bytes)};impl Drop for E{fn drop(self:mut E)->void{}};fn f(v:E)->Bytes{match v{E.A(x)|E.B(x)=>{x}}}",
            "B001",
            "custom Drop",
        ),
        (
            "fn f(v:ref Result[i64,i64])->void{match v{Ok(var n)|Err(var n)=>{deref n=1}}}",
            "B004",
            "",
        ),
        (
            "fn f(v:Result[i64,i64])->ref[static] i64{match v{Ok(n)|Err(n)=>{ref n}}}",
            "B003",
            "",
        ),
        (
            "struct Inner{n:i64};struct P[origin a]{direct:ref[a] i64,nested:ref[a] Inner};fn f[origin a](v:P[origin a])->i64{match v{P{direct:x,nested:_}|P{direct:_,nested:Inner{n:x}}=>{deref x}}}",
            "T001",
            "same acquisition kind",
        ),
        (
            "fn f[T](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{let y=x;x}}}",
            "B001",
            "",
        ),
        (
            "enum E{A(i64),B(i64)};struct H[origin d]{r:mut[d] E};fn f[origin h,origin d](v:mut[h] H[origin d])->mut[d] i64{match v{H{r:E.A(n)}|H{r:E.B(n)}=>{n}}}",
            "B003",
            "",
        ),
        (
            "fn f(v:Result[bool,never])->i64{match v{Ok(true|false)=>{1}}}",
            "parse",
            "",
        ),
    ] {
        let source = format!("{source}\nfn main()->i64{{0}}");
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}

#[test]
fn operational_paths_do_not_duplicate_source_warnings() {
    let program =
        check_source("fn f(v:bool)->i64{match v{true|false=>{1;0}}};fn main()->i64{0}").unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");
}

#[test]
fn alternative_bindings_do_not_relabel_invariant_or_nested_origins() {
    for source in [
        "struct R[origin a]{r:ref[a] i64};fn bad[origin a,origin b](v:Result[R[origin a],R[origin b]])->R[origin a]{match v{Ok(x)|Err(x)=>{x}}};fn leak[origin b](p:ref[b] i64)->R[origin static]{bad[origin static,origin b](Err(R{r:p}))}",
        "fn bad[origin a,origin b,origin c](v:Result[ref[a] ref[b] i64,ref[a] ref[c] i64])->ref[a] ref[b] i64{match v{Ok(x)|Err(x)=>{x}}}",
        "struct R[origin a]{r:ref[a] i64};fn bad[origin h,origin a,origin b](v:mut[h] Result[R[origin a],R[origin b]])->mut[h] R[origin a]{match v{Ok(x)|Err(x)=>{x}}}",
        "struct R[origin a]{r:ref[a] i64};fn bad[origin a,origin b](v:Result[List[R[origin a]],List[R[origin b]]])->List[R[origin a]]{match v{Ok(x)|Err(x)=>{x}}}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .expect("alternative relabeled an invariant origin");
        assert_eq!(error.code, "B003", "{source}\n{error:?}");
    }
}

#[test]
fn candidate_and_body_expansion_share_the_explicit_work_budget() {
    let choices = std::iter::repeat_n("true", 100)
        .chain(["false"])
        .collect::<Vec<_>>()
        .join("|");
    let statements = "let _=0;".repeat(3000);
    let error = check_source(&format!(
        "fn f(v:bool)->i64{{match v{{{choices}=>{{{statements}0}}}}}};fn main()->i64{{0}}"
    ))
    .err()
    .expect("unbounded body expansion accepted");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
    let mut body = "0".to_owned();
    for _ in 0..6 {
        body = format!("match v{{true|false|true|false|true|false|true|false=>{{{body}}}}}");
    }
    let error = check_source(&format!("fn f(v:bool)->i64{{{body}}};fn main()->i64{{0}}"))
        .err()
        .expect("nested replay escaped the function work budget");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
}

const NATIVE: &str = r#"
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct P{a:Trace,b:Trace,tag:bool}
fn order(v:P)->void{
    match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{let _=print_i64(x.n+y.n+100)}}
}
struct Cell{p:Trace,q:Trace,tag:bool}
struct Pair{left:Cell,right:Cell}
fn nested(v:Pair)->i64{
    match v{Pair{
        left:(Cell{tag:true,p:x,q:_}|Cell{p:_,q:x,..}),
        right:(Cell{tag:true,p:y,q:_}|Cell{p:_,q:y,..})
    }=>{x.n*100+y.n}}
}
fn take[T](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{x}}}
fn view[origin a](v:mut[a] Result[i64,i64])->mut[a] i64{match v{Ok(n)|Err(n)=>{n}}}
fn classify(v:u8)->i64{match v{0..=127|64..=255=>{1}}}
fn returned(v:P)->Trace{match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{return x}}}
fn fail()->Result[void,i64]{Err(7)}
fn failed(v:P)->Result[void,i64]{match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{fail()?;Ok(())}}}
fn jumped(v:P)->i64{loop{match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{break x.n+y.n}}}}
fn repeated()->void{
    var i=0
    while i<2{
        let v=P{a:Trace{n:90+i*10},b:Trace{n:91+i*10},tag:i==0}
        match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{i=i+1;continue}}
    }
}
enum Watched{A(i64),B(i64)}
impl Drop for Watched{fn drop(self:mut Watched)->void{match ref deref self{Watched.A(n)|Watched.B(n)=>{let _=print_i64(deref n)}}}}
struct Holder[origin d]{r:mut[d] Watched}
fn detached[origin d](v:Holder[origin d])->mut[d] i64{match v{Holder{r:Watched.A(n)}|Holder{r:Watched.B(n)}=>{n}}}
fn once(counter:mut i64)->P{deref counter=deref counter+1;P{a:Trace{n:11},b:Trace{n:12},tag:true}}
fn main()->Result[i64,IoError]{
    var counter=0
    order(once(mut counter));print_i64(counter)?
    order(P{a:Trace{n:21},b:Trace{n:22},tag:false})
    print_i64(nested(Pair{
        left:Cell{p:Trace{n:31},q:Trace{n:32},tag:true},
        right:Cell{p:Trace{n:41},q:Trace{n:42},tag:false}
    }))?
    let item=take(Err(Trace{n:51}));print_i64(item.n)?;let _=item
    var v:Result[i64,i64]=Err(60)
    {let n=view(mut v);deref n=deref n+1}
    print_i64(match ref v{Ok(n)|Err(n)=>{deref n}})?
    print_i64(classify(0))?;print_i64(classify(255))?
    let item=returned(P{a:Trace{n:71},b:Trace{n:72},tag:false})
    print_i64(item.n)?;let _=item
    let _=failed(P{a:Trace{n:81},b:Trace{n:82},tag:false})
    print_i64(jumped(P{a:Trace{n:85},b:Trace{n:86},tag:false}))?
    repeated()
    {var watched=Watched.B(110);let n=detached(Holder{r:mut watched});deref n=111}
    Ok(0)
}
"#;

#[test]
fn native_alternatives_select_complete_candidates_and_their_cleanup_order() {
    let formatted = vero::format_source(NATIVE).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "alternative-patterns");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"123\n12\n11\n1\n143\n21\n22\n32\n41\n42\n31\n3142\n51\n51\n61\n1\n1\n72\n71\n71\n81\n82\n85\n86\n171\n91\n90\n100\n101\n111\n",
        b"",
    );
}
