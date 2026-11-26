use crate::support;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn refutable_declarations_use_ordinary_types_and_original_scope_bindings() {
    for source in [
        "fn f[T,E](v:Result[T,E])->void{let Ok(x)=v else{return};let _=x;()}",
        "fn f(v:Result[i64,i64])->i64{var Ok(x)=v else{return 8};x=x+1;x}",
        "fn f(v:bool)->i64{let true=v else{return 1};0}",
        "fn f(v:u8)->i64{let 1..=3=v else{return 1};0}",
        "fn f(v:i64)->i64{let 2..=1=v else{return 1}}",
        "fn f(v:Result[never,i64])->i64{let Ok(x)=v else{return 2}}",
        "fn f(v:bool)->void{let true|false=v else{return};()}",
        "fn f(v:Result[i64,i64])->i64{let x=9;let Ok(x)=v else{return x};x}",
        "fn f(v:mut Result[i64,i64])->i64{let Ok(x)=v else{return 0};deref x=deref x+1;deref x}",
        "fn f(v:mut Result[i64,i64])->i64{let Ok(x)=mut deref v else{deref v=Ok(1);return 0};deref x}",
        "fn f[origin a](v:ref[a] Result[i64,i64])->ref[a] i64{let Ok(x)=v else{loop{}};x}",
        "fn f(v:Result[i64,i64])->i64{let Ok(x)=v\nelse\n{return 0};x}",
        "fn f(v:i64)->bool{loop{let x=v else{break 1};let _=x;break true}}",
        "fn f()->bool{loop{let 0..=255:u8=1 else{break 1};break true}}",
        "fn need(v:u8)->void{};fn f()->bool{loop{let n=1;let 0..=255=n else{break 1};need(n);break true}}",
        "fn f()->i64{let Ok(x):Result[i64,i64]=loop{} else{return 1}}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn else_requires_a_structural_exit_and_uses_only_outer_names() {
    for (source, code, message) in [
        (
            "fn f(v:bool)->void{let true=v else{};()}",
            "T005",
            "must not continue",
        ),
        (
            "fn f(v:i64)->void{let x=v else{};()}",
            "T005",
            "must not continue",
        ),
        (
            "fn f()->void{let Ok(x):Result[i64,i64]=loop{} else{} }",
            "T005",
            "must not continue",
        ),
        (
            "fn fail()->void{loop{}};fn f(v:bool)->void{let true=v else{fail()};()}",
            "T005",
            "must not continue",
        ),
        (
            "fn possible()->Result[void,i64]{Ok(())};fn f(v:bool)->Result[void,i64]{let true=v else{possible()?};Ok(())}",
            "T005",
            "must not continue",
        ),
        (
            "fn f(v:Result[i64,i64])->i64{let Ok(x)=v else{return x};x}",
            "N002",
            "x",
        ),
        (
            "fn f(v:bool)->void{let true=v else{let _=missing;return};()}",
            "N002",
            "missing",
        ),
        (
            "fn f(v:bool)->void{let true|false=v else{let _=missing;return};()}",
            "N002",
            "missing",
        ),
        (
            "fn f(v:bool)->void{let true if false=v else{return};()}",
            "parse",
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
fn failure_and_selected_cleanup_preserve_real_ownership_and_borrowing() {
    for (source, code, message) in [
        (
            "struct T{};fn f(x:T,v:Result[T,i64])->i64{let Ok(x)= {let _=x;v} else{let _=x;return 0};0}",
            "B001",
            "",
        ),
        (
            "fn f(v:mut Result[i64,i64])->void{let Ok(x)=mut deref v else{return};let _=replace(v,Err(2));deref x=3;()}",
            "B002",
            "",
        ),
        (
            "fn f(v:ref Result[mut i64,i64])->void{let Ok(x)=v else{return};deref deref x=1;()}",
            "B004",
            "",
        ),
        (
            "fn f[origin a]()->ref[a] i64{let Ok(x):Result[i64,i64]=Ok(1) else{loop{}};ref x}",
            "B003",
            "",
        ),
        (
            "struct R{n:i64};impl R{fn get(self:ref R)->Result[ref i64,void]{Ok(ref self.n)}};fn f()->i64{let Ok(x)=(R{n:1}).get() else{return 0};deref x}",
            "B003",
            "temporary owner",
        ),
        (
            "struct D{n:Bytes};impl Drop for D{fn drop(self:mut D)->void{()}};fn f()->i64{let D{n:x}:D=loop{} else{return 1}}",
            "B001",
            "custom Drop",
        ),
        (
            "struct Clear[origin a]{p:mut[a] Bytes};impl[origin a] Drop for Clear[origin a]{fn drop(self:mut Clear[origin a])->void{deref self.p=Bytes.new()}};fn f[origin a](p:mut[a] Bytes)->ByteView[origin a]{let Ok(c):Result[Clear[origin a],void]=Ok(Clear{p}) else{loop{}};c.p.view()}",
            "B002",
            "live loan",
        ),
        (
            "fn f(v:bool)->i64{loop{let true=v else{break false};break 1}}",
            "T001",
            "",
        ),
        (
            "fn f()->bool{loop{let n=1;let 0..=255=n else{break 1};break true}}",
            "T001",
            "",
        ),
        (
            "fn f[E](v:Result[void,E])->bool{loop{let Ok(_)=v else{break 1};loop{}}}",
            "T001",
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

const NATIVE: &str = r#"
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
impl Trace{fn get(self:ref Trace)->Result[i64,void]{Ok(self.n)}}
struct Pair{a:Trace,b:Trace,tag:bool}
fn take(v:Result[Trace,Trace])->i64{
    let before=Trace{n:1}
    let Ok(item)=v else{let _=print_i64(100);return 9}
    let later=Trace{n:3}
    let _=print_i64(200)
    item.n
}
fn ordered(v:Pair)->i64{
    let Pair{a:var x,b:y,tag:true}|Pair{a:y,b:var x,tag:false}=v else{return 0}
    x.n=x.n+1
    let _=print_i64(300)
    x.n+y.n
}
fn range(v:u8)->i64{let 1..=3=v else{return 8};0}
fn empty_range(v:i64)->i64{let 2..=1=v else{return 1}}
fn empty_payload(v:Result[never,i64])->i64{let Ok(x)=v else{return 2}}
fn increment(v:mut Result[i64,i64])->i64{let Ok(n)=v else{return -1};deref n=deref n+1;deref n}
fn reference(v:ref Result[i64,i64])->i64{let Ok(n)=v else{return -2};deref n}
fn repair(v:mut Result[i64,i64])->i64{let Ok(n)=mut deref v else{deref v=Ok(20);return 0};deref n}
fn borrowed(v:ref Result[Trace,Trace])->void{let Ok(n)=v else{let _=print_i64(810);return};let _=n}
fn looped()->i64{
    var i=0
    loop{
        i=i+1
        let Ok(n):Result[i64,Trace]=if i<3{Err(Trace{n:400+i})}else{Ok(7)} else{continue}
        break n
    }
}
fn labeled()->i64{
    'outer:loop{
        loop{let Ok(n):Result[i64,Trace]=Err(Trace{n:403}) else{break 'outer 42};let _=n}
    }
}
fn fail()->Result[void,i64]{Err(9)}
fn propagate(v:Result[i64,Trace])->Result[i64,i64]{
    let Ok(n)=v else{let _=fail()?;return Ok(0)}
    Ok(n)
}
fn generic[T](v:Result[T,T])->void{let Ok(item)=v else{return};let _=item}
fn probe[T](v:T)->i64{let _=v;88}
fn only_else[T](v:Result[void,T])->i64{let Ok(_)=v else{return probe(Trace{n:700})};0}
fn auxiliary()->i64{
    let Ok(n)=(Trace{n:900}).get() else{return 0}
    let _=print_i64(901)
    n
}
struct Publish[origin s,origin d]{sink:mut[s] Result[ref[d] i64,void],value:ref[d] i64}
impl[origin s,origin d] Drop for Publish[origin s,origin d]{fn drop(self:mut Publish[origin s,origin d])->void{deref self.sink=Ok(self.value)}}
fn published[origin a](n:ref[a] i64)->i64{
    var out:Result[ref[a] i64,void]=Err(())
    let Ok(_):Result[void,Publish]=Err(Publish{sink:mut out,value:n}) else{
        return match out{Ok(value)=>{deref value},Err(_)=>{-3}}
    }
    0
}
fn main()->Result[i64,IoError]{
    print_i64(take(Ok(Trace{n:2})))?
    print_i64(take(Err(Trace{n:4})))?
    print_i64(ordered(Pair{a:Trace{n:5},b:Trace{n:6},tag:false}))?
    print_i64(range(2))?;print_i64(range(7))?
    print_i64(empty_range(0))?;print_i64(empty_payload(Err(3)))?
    var value:Result[i64,i64]=Ok(10)
    print_i64(increment(mut value))?
    value=Err(12)
    print_i64(reference(ref value))?
    print_i64(match value{Ok(n)|Err(n)=>{n}})?
    value=Err(13)
    print_i64(repair(mut value))?
    print_i64(match value{Ok(n)|Err(n)=>{n}})?
    let owner:Result[Trace,Trace]=Err(Trace{n:811})
    borrowed(ref owner)
    print_i64(812)?
    let _=owner
    print_i64(looped())?;print_i64(labeled())?
    print_i64(match propagate(Err(Trace{n:500})){Ok(n)|Err(n)=>{n}})?
    generic(Err(Trace{n:600}));generic(Ok(Trace{n:601}))
    print_i64(only_else(Err(Trace{n:800})))?
    print_i64(auxiliary())?
    let n=999
    print_i64(published(ref n))?
    let outer=77
    let Ok(outer):Result[i64,i64]=Err(0) else{return Ok(if outer==77{0}else{1})}
    Ok(outer)
}
"#;

#[test]
fn native_failure_disposes_whole_head_before_else_and_success_keeps_selected_order() {
    let directory = Directory::new();
    let source = directory.write("early.vro", NATIVE);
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
    let formatted = std::fs::read_to_string(&source).unwrap();
    let checked = check_source(&formatted).unwrap();
    let warnings = checked.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].code, "W002");
    assert!(formatted[warnings[0].span.start..warnings[0].span.end].starts_with("Pair {"));
    // Build must expose exactly the checked warnings, not hide them in the
    // generic fixture helper (which deliberately accepts only W001).
    let project = vero::compile(&source).unwrap();
    let stderr = format!("{}\n", project.warnings().collect::<Vec<_>>().join("\n"));
    let binary = directory.as_ref().join("early");
    expect(
        &Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("build")
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap(),
        0,
        b"",
        stderr.as_bytes(),
    );
    expect(&Command::new(binary).output().unwrap(),0,b"200\n3\n2\n1\n2\n4\n100\n1\n9\n300\n7\n5\n12\n0\n8\n1\n2\n11\n-2\n12\n0\n20\n810\n812\n811\n401\n402\n7\n403\n42\n500\n9\n600\n601\n800\n700\n88\n900\n901\n900\n999\n",b"");
}
