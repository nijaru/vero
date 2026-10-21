mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn alternatives_share_names_types_and_joint_match_coverage() {
    for source in [
        "fn f[T](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{x}}}",
        "enum E[T]{A(T),B(T)};fn make[T](x:T)->E[T]{E.A(x)};fn f()->I16{let e=make(1);match e{E.A(-128..=127)=>{loop{}},E.B(0..=255)=>{loop{}},E.A(n)|E.B(n)=>{n}}}",
        "fn f[T:Copy](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{let y=x;x}}}",
        "fn f['a,'b,'r](v:Result[&'a I64,&'b I64])->&'r I64 where 'a:'r,'b:'r{match v{Ok(x)|Err(x)=>{x}}}",
        "struct R['a]{r:&'a I64};fn f['a,'b](v:Result[R['a],R['b]])->R['a] where 'a:'b,'b:'a{match v{Ok(x)|Err(x)=>{x}}}",
        "enum E{A(I64),B(I64)};struct H[\'d]{r:&\'d mut E};fn f[\'d](v:H[\'d])->&\'d mut I64{match v{H{r:E.A(n)}|H{r:E.B(n)}=>{n}}}",
        "fn f(v:Bool)->I64{match v{true|true|false=>{1}}}",
        "fn f(v:U8)->I64{match v{0..=127|64..=255=>{1}}}",
        "struct R{a:Bool,b:Bool};fn f(v:R)->I64{match v{R{a:(true|false),b:(false|true)}=>{1}}}",
        "enum E{A(I64),B(I64)};fn f(v:Result[E,Never])->I64{match v{Ok((E.A(n)|E.B(n)))=>{n}}}",
        "struct P{a:I64,b:I64};enum E{A(P),B(P)};fn f(v:E)->I64{match v{E.A(P{a:x,b:y})|E.B(P{b:y,a:x})=>{x+y}}}",
        "fn f['a](v:&'a mut Result[I64,I64])->&'a mut I64{match v{Ok(n)|Err(n)=>{n}}}",
        "fn f(v:&Result[I64,I64])->I64{match v{Ok(var n)|Err(var n)=>{let v=*n;n=n;v}}}",
        "fn f[T](v:T)->T{match v{x|x=>{x}}}",
        "fn f(v:Result[Bool,Never])->I64{match v{Ok((true|(true|false)))=>{1}}}",
        "enum E{Dead(Never),Live};fn f(v:E)->I64{match v{E.Dead(_)|E.Live=>{1}}}",
    ] {
        check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn alternatives_reject_changed_contracts_and_preserve_source_checks() {
    for (source, code, message) in [
        (
            "fn f(v:Result[I64,I64])->I64{match v{Ok(x)|Err(y)=>{0}}}",
            "N001",
            "same names",
        ),
        (
            "fn f(v:Result[I64,Bool])->I64{match v{Ok(x)|Err(x)=>{0}}}",
            "T001",
            "",
        ),
        (
            "fn f(v:Result[I64,I64])->I64{match v{Ok(var x)|Err(x)=>{0}}}",
            "T001",
            "same binding permissions",
        ),
        (
            "struct P{a:I64,b:I64};fn f(v:P)->I64{match v{P{a:x,b:x}|P{a:x,b:_}=>{0}}}",
            "N001",
            "duplicate binding",
        ),
        (
            "fn f(v:Bool)->I64{match v{true|true=>{0}}}",
            "T004",
            "every case",
        ),
        (
            "fn f(v:Bool)->I64{match v{true|false=>{1},true=>{2}}}",
            "T004",
            "duplicate",
        ),
        (
            "fn f(v:Bool)->I64{match v{_|true=>{1},false=>{2}}}",
            "T004",
            "final match arm",
        ),
        ("fn f(v:U8)->I64{match v{0..=255|256..=0=>{1}}}", "T001", ""),
        (
            "fn f(v:Bool)->I64{match v{true|false=>{missing}}}",
            "N002",
            "",
        ),
        (
            "struct T{n:I64};fn f(v:Result[T,T])->I64{match v{Ok(x)|Err(x)=>{let _=x;x.n}}}",
            "B001",
            "",
        ),
        (
            "enum E{A(I64),B(I64)};impl Drop for E{fn drop(self:&mut E)->Unit{}};fn f(v:E)->I64{match v{E.A(x)|E.B(x)=>{x}}}",
            "B001",
            "custom Drop",
        ),
        (
            "fn f(v:&Result[I64,I64])->Unit{match v{Ok(var n)|Err(var n)=>{*n=1}}}",
            "B004",
            "",
        ),
        (
            "fn f(v:Result[I64,I64])->&'static I64{match v{Ok(n)|Err(n)=>{&n}}}",
            "B003",
            "",
        ),
        (
            "struct Inner{n:I64};struct P['a]{direct:&'a I64,nested:&'a Inner};fn f['a](v:P['a])->I64{match v{P{direct:x,nested:_}|P{direct:_,nested:Inner{n:x}}=>{*x}}}",
            "T001",
            "same acquisition kind",
        ),
        (
            "fn f[T](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{let y=x;x}}}",
            "B001",
            "",
        ),
        (
            "enum E{A(I64),B(I64)};struct H[\'d]{r:&\'d mut E};fn f[\'h,\'d](v:&\'h mut H[\'d])->&\'d mut I64{match v{H{r:E.A(n)}|H{r:E.B(n)}=>{n}}}",
            "B003",
            "",
        ),
        (
            "fn f(v:Result[I64,I64])->I64{let Ok(n)|Err(n)=v;n}",
            "T010",
            "alternative declaration",
        ),
        (
            "fn f(v:Result[Bool,Never])->I64{match v{Ok(true|false)=>{1}}}",
            "parse",
            "",
        ),
    ] {
        let source = format!("{source}\nfn main()->I64{{0}}");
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
        check_source("fn f(v:Bool)->I64{match v{true|false=>{1;0}}};fn main()->I64{0}").unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");
}

#[test]
fn alternative_bindings_do_not_relabel_invariant_or_nested_origins() {
    for source in [
        "struct R['a]{r:&'a I64};fn bad['a,'b](v:Result[R['a],R['b]])->R['a]{match v{Ok(x)|Err(x)=>{x}}};fn leak['b](p:&'b I64)->R['static]{bad['static,'b](Err(R{r:p}))}",
        "fn bad['a,'b,'c](v:Result[&'a &'b I64,&'a &'c I64])->&'a &'b I64{match v{Ok(x)|Err(x)=>{x}}}",
        "struct R['a]{r:&'a I64};fn bad['h,'a,'b](v:&'h mut Result[R['a],R['b]])->&'h mut R['a]{match v{Ok(x)|Err(x)=>{x}}}",
        "struct R['a]{r:&'a I64};fn bad['a,'b](v:Result[List[R['a]],List[R['b]]])->List[R['a]]{match v{Ok(x)|Err(x)=>{x}}}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .err()
            .expect("alternative relabeled an invariant origin");
        assert_eq!(error.code, "B003", "{source}\n{error:?}");
    }
}

#[test]
fn each_selected_cleanup_is_checked_against_its_actual_retained_loans() {
    let guards = r#"
struct Guard['a]{value:&'a mut I64}
impl['a] Drop for Guard['a]{fn drop(self:&mut Guard['a])->Unit{*self.value=*self.value+1}}
struct Parts['a]{parent:Guard['a],child:Guard['a],tag:Bool}
fn f(tag:Bool)->I64{
    var n=0
    let parent=Guard{value:&mut n}
    let child=Guard{value:&mut *parent.value}
    let parts=Parts{parent:move parent,child:move child,tag}
    match parts{
"#;
    let suffix = "=>{()}};n}\nfn main()->I64{0}";
    // Both choices destroy the child before its parent, despite exchanging
    // the names and their written initialization order.
    check_source(&format!(
        "{guards}Parts{{tag:true,parent:a,child:b}}|Parts{{tag:false,parent:b,child:a}}{suffix}"
    ))
    .unwrap();
    // The second choice alone has parent-first cleanup.
    let error = check_source(&format!(
        "{guards}Parts{{tag:true,parent:a,child:b}}|Parts{{tag:false,child:b,parent:a}}{suffix}"
    ))
    .err()
    .expect("unsafe selected cleanup accepted");
    assert_eq!(error.code, "B002", "{error:?}");
}

#[test]
fn candidate_and_body_expansion_share_the_explicit_work_budget() {
    let choices = std::iter::repeat_n("true", 100)
        .chain(["false"])
        .collect::<Vec<_>>()
        .join("|");
    let statements = "let _=0;".repeat(3000);
    let error = check_source(&format!(
        "fn f(v:Bool)->I64{{match v{{{choices}=>{{{statements}0}}}}}};fn main()->I64{{0}}"
    ))
    .err()
    .expect("unbounded body expansion accepted");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
    let mut body = "0".to_owned();
    for _ in 0..6 {
        body = format!("match v{{true|false|true|false|true|false|true|false=>{{{body}}}}}");
    }
    let error = check_source(&format!("fn f(v:Bool)->I64{{{body}}};fn main()->I64{{0}}"))
        .err()
        .expect("nested replay escaped the function work budget");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
}

const NATIVE: &str = r#"
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->Unit{let _=print_i64(self.n)}}
struct P{a:Trace,b:Trace,tag:Bool}
fn order(v:P)->Unit{
    match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{let _=print_i64(x.n+y.n+100)}}
}
struct Cell{p:Trace,q:Trace,tag:Bool}
struct Pair{left:Cell,right:Cell}
fn nested(v:Pair)->I64{
    match v{Pair{
        left:(Cell{tag:true,p:x,q:_}|Cell{p:_,q:x,..}),
        right:(Cell{tag:true,p:y,q:_}|Cell{p:_,q:y,..})
    }=>{x.n*100+y.n}}
}
fn take[T](v:Result[T,T])->T{match v{Ok(x)|Err(x)=>{x}}}
fn view['a](v:&'a mut Result[I64,I64])->&'a mut I64{match v{Ok(n)|Err(n)=>{n}}}
fn classify(v:U8)->I64{match v{0..=127|64..=255=>{1}}}
fn returned(v:P)->Trace{match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{return x}}}
fn fail()->Result[Unit,I64]{Err(7)}
fn failed(v:P)->Result[Unit,I64]{match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{fail()?;Ok(())}}}
fn jumped(v:P)->I64{loop{match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{break x.n+y.n}}}}
fn repeated()->Unit{
    var i=0
    while i<2{
        let v=P{a:Trace{n:90+i*10},b:Trace{n:91+i*10},tag:i==0}
        match v{P{tag:true,a:x,b:y}|P{tag:false,b:y,a:x}=>{i=i+1;continue}}
    }
}
enum Watched{A(I64),B(I64)}
impl Drop for Watched{fn drop(self:&mut Watched)->Unit{match &*self{Watched.A(n)|Watched.B(n)=>{let _=print_i64(*n)}}}}
struct Holder['d]{r:&'d mut Watched}
fn detached['d](v:Holder['d])->&'d mut I64{match v{Holder{r:Watched.A(n)}|Holder{r:Watched.B(n)}=>{n}}}
fn once(counter:&mut I64)->P{*counter=*counter+1;P{a:Trace{n:11},b:Trace{n:12},tag:true}}
fn main()->Result[I64,IoError]{
    var counter=0
    order(once(&mut counter));print_i64(counter)?
    order(P{a:Trace{n:21},b:Trace{n:22},tag:false})
    print_i64(nested(Pair{
        left:Cell{p:Trace{n:31},q:Trace{n:32},tag:true},
        right:Cell{p:Trace{n:41},q:Trace{n:42},tag:false}
    }))?
    let item=take(Err(Trace{n:51}));print_i64(item.n)?;let _=item
    var v:Result[I64,I64]=Err(60)
    {let n=view(&mut v);*n=*n+1}
    print_i64(match &v{Ok(n)|Err(n)=>{*n}})?
    print_i64(classify(0))?;print_i64(classify(255))?
    let item=returned(P{a:Trace{n:71},b:Trace{n:72},tag:false})
    print_i64(item.n)?;let _=item
    let _=failed(P{a:Trace{n:81},b:Trace{n:82},tag:false})
    print_i64(jumped(P{a:Trace{n:85},b:Trace{n:86},tag:false}))?
    repeated()
    {var watched=Watched.B(110);let n=detached(Holder{r:&mut watched});*n=111}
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
