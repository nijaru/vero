mod support;
use std::process::Command;
use support::{Directory, expect};

const SHARED: &str = r#"
struct Read['a]{view:ByteView['a]}
impl['a] Drop for Read['a]{
    fn drop(mut self:Read['a])->Unit{let _=print_view(self.view)}
}
"#;

#[test]
fn destruction_retains_borrowed_dependencies_after_the_last_explicit_use() {
    for body in [
        "var data=bytes();data.push(65);let read=Read{view:data.view()};0",
        "var data=bytes();data.push(65);{let read=Read{view:data.view()}};data.push(66);0",
        "let read=Read{view:b\"static\"};let moved=move read;0",
        "var reads:List[Read['static]]=list();reads.push(Read{view:b\"static\"});0",
    ] {
        kero::check_source(&format!("{SHARED}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for (body, code) in [
        (
            "var data=bytes();let read=Read{view:data.view()};data.push(65);0",
            "B002",
        ),
        (
            "let data=bytes();let read=Read{view:data.view()};let taken=move data;0",
            "B002",
        ),
        ("let read=Read{view:bytes().view()};0", "B003"),
        (
            "let read={let data=bytes();Read{view:data.view()}};0",
            "B003",
        ),
        (
            "let read=Read{view:b\"static\"};let Read{view}=move read;0",
            "B001",
        ),
    ] {
        let error = kero::check_source(&format!("{SHARED}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    // Even an empty hook conservatively uses borrowed referents.
    let empty = "struct Read['a]{view:ByteView['a]}\nimpl['a] Drop for Read['a]{fn drop(mut self:Read['a])->Unit{}}";
    let error=kero::check_source(&format!("{empty}\nfn main()->I64{{var data=bytes();let read=Read{{view:data.view()}};data.push(65);0}}")).err().unwrap();
    assert_eq!(error.code, "B002");
    // A scalar result does not release a temporary receiver's cleanup loans.
    let method = "impl['a] Read['a]{fn size(self:Read['a])->U64{self.view.len()}}\nfn add(a:U64,b:U64)->U64{a+b}";
    let error=kero::check_source(&format!("{SHARED}\n{method}\nfn main()->I64{{let data=bytes();I64.from(add(Read{{view:data.view()}}.size(),{{let taken=move data;0}}))}}")).err().unwrap();
    assert_eq!(error.code, "B002");
}

#[test]
fn cleanup_retains_actual_shared_evidence_without_inventing_inactive_paths() {
    let declarations = format!(
        "{SHARED}\nenum Choice['a]{{Full(Read['a]),Empty}}\nstruct Outer['a]{{inner:Read['a]}}"
    );
    for body in [
        "let empty:Choice['static]=Choice.Empty;0",
        "var reads:List[Read['static]]=list();0",
        "let mixed:Result[Read['static],IoError]=Err(IoError.Read);0",
        "let outer=Outer{inner:Read{view:b\"S\"}};0",
        "var data=bytes();let reads={var reads:List[Read]=list();reads.push(Read{view:data.view()});move reads};0",
    ] {
        kero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for wrapper in [
        "let held=Choice.Full(Read{view:data.view()})",
        "var held:List[Read]=list();held.push(Read{view:data.view()})",
        "let held=Outer{inner:Read{view:data.view()}}",
    ] {
        let error = kero::check_source(&format!(
            "{declarations}\nfn main()->I64{{var data=bytes();{wrapper};data.push(65);0}}"
        ))
        .err()
        .unwrap();
        assert_eq!(error.code, "B002", "{wrapper}: {}", error.message);
    }
}

#[test]
fn borrowed_drop_does_not_admit_exclusive_or_conditional_hook_dependencies() {
    for declarations in [
        "struct R['a]{p:&'a mut I64}\nimpl['a] Drop for R['a]{fn drop(mut self:R['a])->Unit{}}",
        "struct Inner['a]{p:&'a mut I64}\nstruct R['a,'b]{p:&'a Inner['b]}\nimpl['a,'b] Drop for R['a,'b]{fn drop(mut self:R['a,'b])->Unit{}}",
        "enum R['a]{Full(ByteView['a]),Empty}\nimpl['a] Drop for R['a]{fn drop(mut self:R['a])->Unit{}}",
        "struct R['a]{items:List[ByteView['a]]}\nimpl['a] Drop for R['a]{fn drop(mut self:R['a])->Unit{}}",
    ] {
        assert_eq!(
            kero::check_source(&format!("{declarations}\nfn main()->I64{{0}}"))
                .err()
                .unwrap()
                .code,
            "T010"
        );
    }
    let via = r#"
struct Via['a,'b]{view:&'a ByteView['b]}
impl['a,'b] Drop for Via['a,'b]{fn drop(mut self:Via['a,'b])->Unit{let _=print_view(*self.view)}}
fn main()->I64{var data=bytes();let carrier=data.view();let via=Via{view:&carrier};data.push(65);0}
"#;
    assert_eq!(kero::check_source(via).err().unwrap().code, "B002");
    let hidden = r#"
struct Read['a]{p:&'a I64}
impl['a] Drop for Read['a]{fn drop(mut self:Read['a])->Unit{}}
fn main()->I64{var n=0;let parent=&mut n;let read=Read{p:&*parent};*parent=1;0}
"#;
    assert_eq!(kero::check_source(hidden).err().unwrap().code, "B002");
}

#[test]
fn native_shared_borrowed_hooks_run_before_fields_through_transfers_and_errors() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"
{SHARED}
struct Log{{n:I64}}
impl Drop for Log{{fn drop(mut self:Log)->Unit{{let _=print_i64(self.n)}}}}
struct Pair['a]{{view:ByteView['a],log:Log}}
impl['a] Drop for Pair['a]{{fn drop(mut self:Pair['a])->Unit{{let _=print_view(self.view)}}}}
struct Scalar['a]{{value:&'a I64}}
impl['a] Drop for Scalar['a]{{fn drop(mut self:Scalar['a])->Unit{{let _=print_i64(*self.value)}}}}
struct Via['a,'b]{{view:&'a ByteView['b]}}
impl['a,'b] Drop for Via['a,'b]{{fn drop(mut self:Via['a,'b])->Unit{{let _=print_view(*self.view)}}}}
enum Choice['a]{{Full(Read['a]),Empty}}
fn take['a](move read:Read['a])->Unit{{}}
fn forward['a](view:ByteView['a])->ByteView['a]{{let read=Read{{view:view}};read.view}}
fn error()->Result[Unit,IoError]{{Err(IoError.Read)}}
fn fail['a](view:ByteView['a])->Result[I64,IoError]{{let read=Read{{view:view}};error()?;Ok(99)}}
fn main()->I64{{
    var data=bytes()
    data.push(65)
    {{let pair=Pair{{view:data.view(),log:Log{{n:1}}}}}}
    take(Read{{view:b"B"}})
    match fail(data.view()){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let view=forward(data.view())
    let _=print_view(view)
    {{let choice=Choice.Full(Read{{view:b"C"}});let empty:Choice['static]=Choice.Empty}}
    {{var empty:List[Read['static]]=list();var reads:List[Read['static]]=list();reads.push(Read{{view:b"D"}});reads.push(Read{{view:b"E"}})}}
    let n=7
    {{let scalar=Scalar{{value:&n}}}}
    let carrier=data.view()
    {{let via=Via{{view:&carrier}}}}
    var count=0
    loop{{let read=Read{{view:b"G"}};count=count+1;if count<2{{continue}};break}}
    var read=Read{{view:data.view()}}
    read=Read{{view:b"F"}}
    let moved=move read
    0
}}
"#),"shared-borrowed-hooks");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A1\nBAAACDE7\nAGGAF",
        b"",
    );
}
