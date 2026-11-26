use crate::support;
use std::process::Command;
use support::{Directory, expect};

const SHARED: &str = r#"
struct Read['a]{view:ByteView['a]}
impl['a] Drop for Read['a]{
    fn drop(self:mut Read['a])->void{let _=print_view(self.view)}
}
"#;

#[test]
fn destruction_retains_borrowed_dependencies_after_the_last_explicit_use() {
    for body in [
        "var data=Bytes.new();data.push(65);let read=Read{view:data.view()};0",
        "var data=Bytes.new();data.push(65);{let read=Read{view:data.view()}};data.push(66);0",
        "let read=Read{view:b\"static\"};let moved=move read;0",
        "let read=Read{view:b\"static\"};let Read{view}=move read;0",
        "var reads:List[Read['static]]=List[_].new();reads.push(Read{view:b\"static\"});0",
    ] {
        vero::check_source(&format!("{SHARED}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for (body, code) in [
        (
            "var data=Bytes.new();let read=Read{view:data.view()};data.push(65);0",
            "B002",
        ),
        (
            "let data=Bytes.new();let read=Read{view:data.view()};let taken=move data;0",
            "B002",
        ),
        ("let read=Read{view:Bytes.new().view()};0", "B003"),
        (
            "let read={let data=Bytes.new();Read{view:data.view()}};0",
            "B003",
        ),
    ] {
        let error = vero::check_source(&format!("{SHARED}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    // Even an empty hook conservatively uses borrowed referents.
    let empty = "struct Read['a]{view:ByteView['a]}\nimpl['a] Drop for Read['a]{fn drop(self:mut Read['a])->void{}}";
    let error=vero::check_source(&format!("{empty}\nfn main()->i64{{var data=Bytes.new();let read=Read{{view:data.view()}};data.push(65);0}}")).err().unwrap();
    assert_eq!(error.code, "B002");
    // A scalar result does not release a temporary receiver's cleanup loans.
    let method = "impl['a] Read['a]{fn size(self:ref Read['a])->int{self.view.len()}}\nfn add(a:int,b:int)->int{a+b}";
    let error=vero::check_source(&format!("{SHARED}\n{method}\nfn main()->i64{{let data=Bytes.new();i64.from(add(Read{{view:data.view()}}.size(),{{let taken=move data;0}}))}}")).err().unwrap();
    assert_eq!(error.code, "B002");
}

#[test]
fn cleanup_retains_actual_shared_evidence_without_inventing_inactive_paths() {
    let declarations = format!(
        "{SHARED}\nenum Choice['a]{{Full(Read['a]),Empty}}\nstruct Outer['a]{{inner:Read['a]}}"
    );
    for body in [
        "let empty:Choice['static]=Choice.Empty;0",
        "var reads:List[Read['static]]=List[_].new();0",
        "let mixed:Result[Read['static],IoError]=Err(IoError.Read);0",
        "let outer=Outer{inner:Read{view:b\"S\"}};0",
        "var data=Bytes.new();let reads={var reads:List[Read]=List[_].new();reads.push(Read{view:data.view()});move reads};0",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for wrapper in [
        "let held=Choice.Full(Read{view:data.view()})",
        "var held:List[Read]=List[_].new();held.push(Read{view:data.view()})",
        "let held=Outer{inner:Read{view:data.view()}}",
    ] {
        let error = vero::check_source(&format!(
            "{declarations}\nfn main()->i64{{var data=Bytes.new();{wrapper};data.push(65);0}}"
        ))
        .err()
        .unwrap();
        assert_eq!(error.code, "B002", "{wrapper}: {}", error.message);
    }
}

#[test]
fn borrowed_drop_keeps_readonly_dependencies_guarded() {
    vero::check_source(
        "struct R['a]{p:mut[a] i64,items:List[ByteView['a]]}\nimpl['a] Drop for R['a]{fn drop(self:mut R['a])->void{}}\nfn main()->i64{0}",
    )
    .unwrap();
    let readonly = "enum R['a]{Full(ref[a] i64),Empty}\nimpl['a] Drop for R['a]{fn drop(self:mut R['a])->void{match self{R.Full(p)=>{deref deref p=1},R.Empty=>{}}}}\nfn main()->i64{0}";
    assert_eq!(vero::check_source(readonly).err().unwrap().code, "B004");
    let via = r#"
struct Via['a,'b]{view:ref[a] ByteView['b]}
impl['a,'b] Drop for Via['a,'b]{fn drop(self:mut Via['a,'b])->void{let _=print_view(deref self.view)}}
fn main()->i64{var data=Bytes.new();let carrier=data.view();let via=Via{view:ref carrier};data.push(65);0}
"#;
    assert_eq!(vero::check_source(via).err().unwrap().code, "B002");
    let hidden = r#"
struct Read['a]{p:ref[a] i64}
impl['a] Drop for Read['a]{fn drop(self:mut Read['a])->void{}}
fn main()->i64{var n=0;let parent=mut n;let read=Read{p:ref deref parent};deref parent=1;0}
"#;
    assert_eq!(vero::check_source(hidden).err().unwrap().code, "B002");
}

#[test]
fn shared_conditional_hooks_retain_actual_dependencies_through_cleanup() {
    let declarations = format!(
        r#"
{SHARED}
enum Choice['a]{{Empty,Full(Read['a]),Many(List[Read['a]])}}
impl['a] Drop for Choice['a]{{fn drop(self:mut Choice['a])->void{{}}}}
struct Batch['a]{{items:List[Read['a]]}}
impl['a] Drop for Batch['a]{{fn drop(self:mut Batch['a])->void{{}}}}
struct Maybe['a]{{item:Result[Read['a],IoError]}}
impl['a] Drop for Maybe['a]{{fn drop(self:mut Maybe['a])->void{{}}}}
"#
    );
    let declarations = format!(
        "{declarations}\nfn install['a](choice:mut Choice['a],view:ByteView['a])->void{{deref choice=Choice.Full(Read{{view:view}})}}"
    );
    for body in [
        "let choice:Choice['static]=Choice.Empty;0",
        "let choice:Choice['static]=Choice.Many(List[_].new());0",
        "let batch:Batch['static]=Batch{items:List[_].new()};0",
        "let maybe:Maybe['static]=Maybe{item:Err(IoError.Read)};0",
        "let choice=Choice.Full(Read{view:b\"S\"});let moved=move choice;0",
        "var data=Bytes.new();{let choice=Choice.Full(Read{view:data.view()})};data.push(65);0",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for (body, code) in [
        (
            "var data=Bytes.new();let choice=Choice.Full(Read{view:data.view()});data.push(65);0",
            "B002",
        ),
        (
            "var data=Bytes.new();var choice:Choice=Choice.Empty;install(mut choice,data.view());data.push(65);0",
            "B002",
        ),
        (
            "var data=Bytes.new();let batch={var items:List[Read]=List[_].new();items.push(Read{view:data.view()});Batch{items:move items}};data.push(65);0",
            "B002",
        ),
        (
            "var data=Bytes.new();let maybe=Maybe{item:Ok(Read{view:data.view()})};let taken=move data;0",
            "B002",
        ),
        (
            "let choice=Choice.Full(Read{view:Bytes.new().view()});0",
            "B003",
        ),
        (
            "let choice={let data=Bytes.new();Choice.Full(Read{view:data.view()})};0",
            "B003",
        ),
        (
            "let choice=Choice.Full(Read{view:b\"S\"});match choice{Choice.Empty=>{},Choice.Full(read)=>{},Choice.Many(items)=>{}};0",
            "B001",
        ),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
}

#[test]
fn native_shared_conditional_hooks_use_updated_payloads_and_actual_elements() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"
{SHARED}
enum Choice['a]{{Empty,Full(Read['a]),Many(List[Read['a]])}}
impl['a] Drop for Choice['a]{{
    fn drop(self:mut Choice['a])->void{{
        match mut deref self{{
            Choice.Empty=>{{let _=print_view(b"0")}},
            Choice.Full(read)=>{{let _=print_view(b"1");let _=print_view(read.view)}},
            Choice.Many(reads)=>{{let _=print_i64(i64.from(reads.len()));reads.push(Read{{view:b"+"}})}}
        }}
    }}
}}
struct Batch['a]{{items:List[Read['a]]}}
impl['a] Drop for Batch['a]{{fn drop(self:mut Batch['a])->void{{let _=print_view(b"X");let _=print_i64(i64.from(self.items.len()))}}}}
fn take['a](choice:Choice['a])->void{{}}
fn error()->Result[void,IoError]{{Err(IoError.Read)}}
fn fail['a](view:ByteView['a])->Result[void,IoError]{{let choice=Choice.Full(Read{{view:view}});error()?;Ok(())}}
fn main()->i64{{
    {{let empty:Choice['static]=Choice.Empty}}
    {{let full=Choice.Full(Read{{view:b"A"}})}}
    {{let empty:Choice['static]=Choice.Many(List[_].new())}}
    {{var reads:List[Read['static]]=List[_].new();reads.push(Read{{view:b"B"}});reads.push(Read{{view:b"C"}});let many=Choice.Many(move reads)}}
    {{let empty:Batch['static]=Batch{{items:List[_].new()}}}}
    {{var reads:List[Read['static]]=List[_].new();reads.push(Read{{view:b"D"}});reads.push(Read{{view:b"E"}});let batch=Batch{{items:move reads}}}}
    {{let inactive:Result[Choice['static],IoError]=Err(IoError.Read)}}
    take(Choice.Full(Read{{view:b"F"}}))
    match fail(b"G"){{Ok(_)=>{{}},Err(_)=>{{}}}}
    var count=0
    loop{{let choice=Choice.Full(Read{{view:b"H"}});count=count+1;if count<2{{continue}};break}}
    var choice=Choice.Full(Read{{view:b"J"}})
    choice=Choice.Full(Read{{view:b"K"}})
    let moved=move choice
    0
}}
"#),"shared-conditional-hooks");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"01AA0\n+2\nBC+X0\nX2\nDE1FF1GG1HH1HH1JJ1KK",
        b"",
    );
}

#[test]
fn native_shared_borrowed_hooks_run_before_fields_through_transfers_and_errors() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"
{SHARED}
struct Log{{n:i64}}
impl Drop for Log{{fn drop(self:mut Log)->void{{let _=print_i64(self.n)}}}}
struct Pair['a]{{view:ByteView['a],log:Log}}
impl['a] Drop for Pair['a]{{fn drop(self:mut Pair['a])->void{{let _=print_view(self.view)}}}}
struct Scalar['a]{{value:ref[a] i64}}
impl['a] Drop for Scalar['a]{{fn drop(self:mut Scalar['a])->void{{let _=print_i64(deref self.value)}}}}
struct Via['a,'b]{{view:ref[a] ByteView['b]}}
impl['a,'b] Drop for Via['a,'b]{{fn drop(self:mut Via['a,'b])->void{{let _=print_view(deref self.view)}}}}
enum Choice['a]{{Full(Read['a]),Empty}}
fn take['a](read:Read['a])->void{{}}
fn forward['a](view:ByteView['a])->ByteView['a]{{let read=Read{{view:view}};read.view}}
fn error()->Result[void,IoError]{{Err(IoError.Read)}}
fn fail['a](view:ByteView['a])->Result[i64,IoError]{{let read=Read{{view:view}};error()?;Ok(99)}}
fn main()->i64{{
    var data=Bytes.new()
    data.push(65)
    {{let pair=Pair{{view:data.view(),log:Log{{n:1}}}}}}
    take(Read{{view:b"B"}})
    match fail(data.view()){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let view=forward(data.view())
    let _=print_view(view)
    {{let choice=Choice.Full(Read{{view:b"C"}});let empty:Choice['static]=Choice.Empty}}
    {{var empty:List[Read['static]]=List[_].new();var reads:List[Read['static]]=List[_].new();reads.push(Read{{view:b"D"}});reads.push(Read{{view:b"E"}})}}
    let n=7
    {{let scalar=Scalar{{value:ref n}}}}
    let carrier=data.view()
    {{let via=Via{{view:ref carrier}}}}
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
