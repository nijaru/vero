use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn guards_borrow_prospective_bindings_without_changing_their_types() {
    for source in [
        "fn f(v:Result[I64,I64])->I64{match v{Ok(x)|Err(x) if x>0=>{x},_=>{0}}}",
        "fn f(v:mut I64)->I64{match v{x if deref x>0=>{deref x=deref x+1;deref x},_=>{0}}}",
        "fn observe(v:ref I64)->Bool{deref v>0};fn f(v:mut I64)->I64{match v{x if observe(ref deref x)=>{deref x},_=>{0}}}",
        "fn f(v:ref Result[I64,I64])->Bool{match v{Ok(item) if {let p=ref item;deref deref p>0}=>{true},_=>{false}}}",
        "fn f(v:I64)->Bool{match v{x if {let p=ref x;deref p>0}=>{true},_=>{false}}}",
        "fn f[T:Copy](v:Result[T,T],test:Bool)->T{match v{Ok(x)|Err(x) if test=>{let y=x;x},Ok(x)|Err(x)=>{x}}}",
        "fn inspect[T](v:ref T)->Bool{true};fn f[T](v:Result[T,T])->T{match v{Ok(x)|Err(x) if inspect(ref x)=>{x},Ok(x)|Err(x)=>{x}}}",
        "fn f(v:mut Result[I64,I64])->void{match v{Ok(var x)|Err(var x) if deref x>0=>{deref x=deref x+1},_=>{}}}",
        "struct R{n:I64};impl R{fn positive(self:ref R)->Bool{self.n>0}};fn f(v:R)->I64{match v{x if x.positive()=>{x.n},_=>{0}}}",
        "fn f(v:Bool)->I64{match v{true if false=>{0},true if true=>{1},true=>{2},false=>{3}}}",
        "fn f()->U8{match 0{x if take(x)=>{x},x=>{x}}};fn take(x:U8)->Bool{true}",
    ] {
        check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for (source, code, message) in [
        (
            "fn f(v:Bool)->I64{match v{x if true=>{0}}}",
            "T004",
            "every case",
        ),
        (
            "fn f(v:Bool)->I64{match v{true if 1=>{0},_=>{1}}}",
            "T001",
            "Bool",
        ),
        (
            "fn eat(x:Bytes)->Bool{true};fn f(v:Bytes)->void{match v{x if eat(x)=>{},_=>{}}}",
            "B001",
            "ownership",
        ),
        (
            "fn f(v:I64)->void{match v{var x if {x=2;true}=>{},_=>{}}}",
            "B004",
            "modification",
        ),
        (
            "fn f(v:mut Result[I64,I64])->void{match v{Ok(x) if {deref x=2;true}=>{},_=>{}}}",
            "B004",
            "modification",
        ),
        (
            "fn test(x:mut I64)->Bool{true};fn f(v:I64)->void{match v{x if test(mut x)=>{},_=>{}}}",
            "B004",
            "modification",
        ),
        (
            "fn f(v:Bool)->I64{match v{_=>{0},_ if true=>{1}}}",
            "T004",
            "final",
        ),
        (
            "fn f(v:Bool)->I64{match v{true if false=>{missing},_=>{0}}}",
            "N002",
            "missing",
        ),
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .err()
            .expect(source);
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}

#[test]
fn prospective_guard_views_survive_nested_calls_and_loop_boundaries() {
    for source in [
        "fn ping()->Bool{true};fn f(v:Bool)->Bool{match v{flag if ping() and flag=>{true},_=>{false}}}",
        "fn f(v:Bool)->Bool{match v{flag if {loop{break true}} and flag=>{true},_=>{false}}}",
        "fn ping()->Bool{true};fn f(v:mut Result[I64,I64])->I64{match v{Ok(x)|Err(x) if ping() and deref x>0=>{deref x},_=>{0}}}",
        "fn inspect[T](v:ref T)->Bool{true};fn f(v:Bytes)->int{match v{value if inspect(ref value) and value.len()>0=>{value.len()},_=>{0}}}",
    ] {
        check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn retries_keep_actual_effects_and_disjoint_pattern_histories() {
    let prefix = "struct Ticket{};fn test(t:Ticket)->Bool{false};";
    // Each value encounters exactly one of these disjoint guards. Merging
    // failure states would invent an earlier move on the false-value path.
    let disjoint = "fn f(v:Bool,t:Ticket)->I64{match v{true|false if test(t)=>{0},_=>{1}}}";
    check_source(&format!("{prefix}{disjoint}\nfn main()->I64{{0}}")).unwrap();
    let repeated = "fn f(v:Bool,t:Ticket)->I64{match v{true|true if test(t)=>{0},_=>{1}}}";
    let error = check_source(&format!("{prefix}{repeated}\nfn main()->I64{{0}}"))
        .err()
        .expect("overlapping retry moves ticket twice");
    assert_eq!(error.code, "B001", "{error:?}");
    assert!(error.message.contains("moved"), "{error:?}");
    let later = "fn f(v:Bool,t:Ticket)->I64{match v{true if test(t)=>{0},false=>{let _=test(t);1},true=>{2}}}";
    check_source(&format!("{prefix}{later}\nfn main()->I64{{0}}")).unwrap();
}

#[test]
fn provisional_slots_expire_but_real_referent_loans_survive() {
    for borrow in ["ref deref item", "ref deref deref (ref item)"] {
        let source = format!(
            r#"
fn f['a](v:ref[a] Result[I64,I64])->ref[a] I64{{
    var out:Result[ref[a] I64,void]=Err(())
    match v{{
        Ok(item) if {{out=Ok({borrow});false}}=>{{item}}
        _=>{{match out{{Ok(value)=>{{value}},Err(_)=>{{loop{{}}}}}}}}
    }}
}}
fn main()->I64{{0}}
"#
        );
        check_source(&source).unwrap_or_else(|error| panic!("{borrow}\n{error:?}"));
    }
    let source = r#"
fn f(v:ref Result[I64,I64])->I64{
    var out:Result[ref ref I64,void]=Err(())
    match v{
        Ok(item) if {out=Ok(ref item);false}=>{0}
        _=>{match out{Ok(value)=>{deref deref value},Err(_)=>{0}}}
    }
}
fn main()->I64{0}
"#;
    let error = check_source(source).err().expect("guard slot escapes");
    assert_eq!(error.code, "B003", "{error:?}");
    let shared = "struct H['d]{r:ref[d] I64};fn f['h,'d](v:ref[h] H['d])->ref[d] I64{var out:Result[ref[d] I64,void]=Err(());match v{H{r:item} if {out=Ok(deref item);false}=>{deref item},_=>{match out{Ok(n)=>{n},Err(_)=>{loop{}}}}}};fn main()->I64{0}";
    check_source(shared).unwrap();
    let exclusive = "struct H['d]{r:mut[d] I64};fn f['h,'d](v:ref[h] H['d])->ref[d] I64{var out:Result[ref[d] I64,void]=Err(());match v{H{r:item} if {out=Ok(ref deref deref item);false}=>{loop{}},_=>{match out{Ok(n)=>{n},Err(_)=>{loop{}}}}}};fn main()->I64{0}";
    let error = check_source(exclusive)
        .err()
        .expect("actual stored exclusive slot must remain leased");
    assert_eq!(error.code, "B003", "{error:?}");
}

#[test]
fn tested_routes_stay_live_and_retry_work_is_bounded() {
    let source = "enum E{A(I64),B(I64)};struct H['a]{r:mut[a] E,tag:Bool};fn f()->I64{var e=E.A(1);let h=H{r:mut e,tag:true};match h{H{r:E.A(_),tag:true} if {e=E.B(2);false}=>{0},_=>{1}}};fn main()->I64{0}";
    let error = check_source(source)
        .err()
        .expect("guard retargets inspected storage");
    assert_eq!(error.code, "B002", "{error:?}");
    let warning = check_source("fn f(v:Bool)->I64{match v{true if false=>{0},_ if {1;false}=>{0},_=>{0}}};fn main()->I64{0}").unwrap();
    assert_eq!(warning.warnings().len(), 1);
    assert_eq!(warning.warnings()[0].code, "W001");
    let fields = (0..16)
        .map(|i| format!("b{i}:Bool"))
        .collect::<Vec<_>>()
        .join(",");
    let guards = (0..16)
        .map(|i| format!("R{{b{i}:true,..}} if false=>{{0}},"))
        .collect::<String>();
    let source = format!(
        "struct R{{{fields}}};fn f(v:R)->I64{{match v{{{guards}_=>{{1}}}}}};fn main()->I64{{0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("bounded retry expansion");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
}

#[test]
fn selected_cleanup_cannot_invalidate_an_implicit_arm_result() {
    for arms in [
        "guard if true=>{guard.p.view()},guard=>{guard.p.view()}",
        "guard=>{guard.p.view()}",
    ] {
        let source = format!(
            "struct Clear['a]{{p:mut[a] Bytes}};impl['a] Drop for Clear['a]{{fn drop(self:mut Clear['a])->void{{deref self.p=bytes()}}}};fn bad['a](p:mut[a] Bytes)->ByteView['a]{{match (Clear{{p:p}}){{{arms}}}}};fn main()->I64{{0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("cleanup invalidates returned view");
        assert_eq!(error.code, "B002", "{arms}\n{error:?}");
    }
}

const NATIVE: &str = r#"
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct Pair{a:Trace,b:Trace,tag:Bool}
fn tick(n:mut I64)->Bool{deref n=deref n+1;deref n==2}
fn ordered(p:Pair)->void{
    var n=0
    match p{
        Pair{tag:true,a:x,b:y}|Pair{tag:true,b:y,a:x} if tick(mut n)=>{let _=print_i64(100)}
        Pair{tag:false,a:x,b:y}=>{}
        _=>{}
    }
    let _=print_i64(n)
}
fn choose(v:Result[I64,I64],n:mut I64)->I64{
    match v{Ok(x)|Err(x) if {deref n=deref n+1;x>0}=>{x},_=>{-1}}
}
fn increment(v:mut Result[I64,I64])->void{
    match v{Ok(var x)|Err(var x) if deref x>0=>{deref x=deref x+1},_=>{}}
}
fn early(v:Result[Trace,Trace])->I64{
    match v{Ok(x)|Err(x) if {return 42}=>{0},_=>{1}}
}
struct Publish['s,'d]{sink:mut[s] Result[ref[d] I64,void],value:ref[d] I64}
impl['s,'d] Drop for Publish['s,'d]{fn drop(self:mut Publish['s,'d])->void{deref self.sink=Ok(self.value)}}
struct Flip['a]{flag:mut[a] Bool}
impl['a] Drop for Flip['a]{fn drop(self:mut Flip['a])->void{deref self.flag=false}}
fn saved['a](v:ref[a] Result[I64,I64])->I64{
    var out:Result[ref[a] I64,void]=Err(())
    match v{
        Ok(item) if {let publish=Publish{sink:mut out,value:ref deref item};false}=>{deref item}
        _=>{match out{Ok(n)=>{deref n},Err(_)=>{-1}}}
    }
}
fn frozen()->I64{
    var flag=true
    match 0{
        _ if {let flip=Flip{flag:mut flag};deref flip.flag}=>{if flag{10}else{20}}
        _=>{30}
    }
}
struct Owner{n:I64}
fn histories(flag:Bool)->I64{
    let a=Owner{n:11}
    let b=Owner{n:22}
    var p=ref b.n
    var q=ref b.n
    match flag{
        true if {p=ref a.n;false}=>{0}
        _ if {q=ref deref p;false}=>{0}
        true=>{let moved=b;moved.n*10+deref q}
        false=>{let moved=a;moved.n*10+deref q}
    }
}
fn fail()->Result[Bool,I64]{Err(9)}
fn failure(v:Result[Trace,Trace])->Result[I64,I64]{
    match v{Ok(x)|Err(x) if fail()?=>{Ok(1)},_=>{Ok(2)}}
}
fn looped()->I64{
    var n=0
    loop{
        n=n+1
        let value:Result[Trace,Trace]=Ok(Trace{n:200+n})
        match value{Ok(x)|Err(x) if {if n==1{continue};break 77}=>{},_=>{}}
    }
}
fn inspect[T](v:ref T)->Bool{true}
fn generic[T](v:Result[T,T])->T{match v{Ok(x)|Err(x) if inspect(ref x)=>{x},Ok(x)|Err(x)=>{x}}}
fn byte_guard(v:Bytes)->I64{match v{var word if word.len()>0=>{word.push(67);I64.from(word.len())},_=>{0}}}
fn main()->Result[I64,IoError]{
    ordered(Pair{a:Trace{n:1},b:Trace{n:2},tag:true})
    var n=0
    print_i64(choose(Ok(3),mut n))?
    print_i64(choose(Err(0),mut n))?
    print_i64(n)?
    var v:Result[I64,I64]=Ok(5)
    increment(mut v)
    print_i64(match v{Ok(x)|Err(x)=>{x}})?
    print_i64(early(Err(Trace{n:90})))?
    let source:Result[I64,I64]=Ok(7)
    print_i64(saved(ref source))?
    print_i64(frozen())?
    print_i64(histories(true))?
    print_i64(histories(false))?
    print_i64(match failure(Ok(Trace{n:91})){Ok(n)|Err(n)=>{n}})?
    print_i64(looped())?
    var bytes=bytes()
    bytes.push(65);bytes.push(66)
    print_i64(byte_guard(bytes))?
    var number=8
    print_i64(match mut number{x if {let p=ref x;deref deref p>0}=>{deref x=deref x+1;deref x},_=>{0}})?
    let selected=generic(Err(Trace{n:300}))
    print_i64(selected.n)?
    let _=selected
    Ok(0)
}
"#;

#[test]
fn native_guards_retry_before_acquisition_and_preserve_whole_head_exits() {
    let directory = Directory::new();
    let source = directory.write("match-guards.vro", NATIVE);
    expect(
        &Command::new(env!("CARGO_BIN_EXE_vero"))
            .args(["fmt", source.to_str().unwrap(), "--write"])
            .output()
            .unwrap(),
        0,
        b"",
        b"",
    );
    expect(
        &Command::new(env!("CARGO_BIN_EXE_vero"))
            .args(["fmt", source.to_str().unwrap(), "--check"])
            .output()
            .unwrap(),
        0,
        b"",
        b"",
    );
    let binary = directory.build(&std::fs::read_to_string(&source).unwrap(), "match-guards");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"100\n1\n2\n2\n3\n-1\n2\n6\n90\n42\n7\n20\n231\n132\n91\n9\n201\n202\n77\n3\n9\n300\n300\n",
        b"",
    );
}
