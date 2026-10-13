mod support;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn assignment_context_does_not_read_the_destination_before_the_rhs() {
    for source in [
        "struct Row{n:I64}\nfn main()->I64{var a=Row{n:1};var b=Row{n:2};var p=&mut a;let q=move p;(*p).n={p=&mut b;7};q.n+b.n}",
        "struct Row{n:I64,b:Bytes}\nfn main()->I64{var a=Row{n:1,b:bytes()};let old=move a;a=Row{n:7,b:bytes()};a.n+old.n}",
        "struct Row{n:I64,b:Bytes}\nfn main()->I64{var a=Row{n:1,b:bytes()};let old=move a;a.n={a=Row{n:2,b:bytes()};7};a.n+old.n}",
        "struct Row{n:I64}\nfn main()->I64{var a=Row{n:1};var p=&mut a;let q=move p;(*p).n={return 7}}",
        "fn pick(flag:Bool)->I64{if flag{var n=0;*{let unused=&mut n;move unused}={return 1}}else{let live=2;live}}\nfn main()->I64{pick(false)}",
        "fn stop()->Never{stop()}\nfn f()->Never{var b=bytes();let v=b.view();var n=0;*{let _=v.len();&mut n}={b.push(66);stop()}}\nfn main()->I64{0}",
        "fn slot['a](p:&'a mut Result[I8,Unit])->&'a mut Result[I8,Unit]{move p}\nfn main()->I64{var r:Result[I8,Unit]=Ok(1);*slot(&mut r)=Err(());match (r){Ok(v)=>{I64.from(v)},Err(_)=>{9}}}",
        "struct Flag['a]{n:I8}\nimpl['a] Flag['a]{fn slot['b](p:&'b mut Flag['a])->&'b mut Flag['a]{move p}}\nfn main()->I64{var f:Flag['static]=Flag{n:1};*Flag['static].slot(&mut f)=Flag{n:7};I64.from(f.n)}",
        "fn main()->I64{var n=0;var b=bytes();b.push(0);var p=&mut n;*p={b.push(*p);1};n=255;I64.from(n)}",
        "struct Ticket['a,'b]{n:I64}\nimpl['x,'y] Drop for Ticket['y,'x]{fn drop(self:&mut Ticket['y,'x])->Unit{let _=print_i64(self.n)}}\nfn reset['a,'b](slot:&mut Ticket['a,'b])->Unit{*slot=Ticket{n:41}}\nfn main()->I64{var ticket:Ticket['static,'static]=Ticket{n:40};reset(&mut ticket);0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    for (body, code) in [
        (
            "var a=Row{n:1,b:bytes()};var p=&mut a;let q=move p;(*p).n=7; q.n",
            "B001",
        ),
        (
            "var a=Row{n:1,b:bytes()};let old=move a;a.n=7;old.n",
            "B001",
        ),
        (
            "var n=0;var p=&mut n;*p={let byte:I8=1;byte};n=256;0",
            "T001",
        ),
        (
            "var a=bytes();a.push(65);let v=a.view();var slot:ByteView=b\"A\";*{a.push(66);&mut slot}=v;0",
            "B002",
        ),
    ] {
        let source = format!("struct Row{{n:I64,b:Bytes}}\nfn main()->I64{{{body}}}");
        let error = match check_source(&source) {
            Ok(_) => panic!("invalid assignment accepted: {source}"),
            Err(error) => error,
        };
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
}

#[test]
fn native_assignment_resolves_late_targets_and_drops_only_displaced_values() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Log{n:I64}
impl Drop for Log{fn drop(self:&mut Log)->Unit{let _=print_i64(self.n)}}
struct Row{n:I64}
struct Ticket['a,'b]{n:I64}
impl['x,'y] Drop for Ticket['y,'x]{fn drop(self:&mut Ticket['y,'x])->Unit{let _=print_i64(self.n)}}
fn reset['a,'b](slot:&mut Ticket['a,'b])->Unit{*slot=Ticket{n:41}}
fn mark(tag:I64)->I64{let _=print_i64(tag);tag}
fn slot['a](p:&'a mut Log)->&'a mut Log{let _=print_i64(4);move p}
fn early()->I64{
    let guard=Log{n:50}
    var log=Log{n:51}
    var p=&mut log
    let q=move p
    *slot(move p)={return 7}
}
fn main()->Result[I64,IoError]{
    var a=Row{n:10}
    var b=Row{n:20}
    var p=&mut a
    let q=move p
    (*p).n={p=&mut b;7}
    print_i64(q.n)?
    print_i64(b.n)?
    var c=0
    let target=&mut c
    *{let target_marker=mark(2);let _=target_marker;move target}={let rhs_marker=mark(1);rhs_marker}
    print_i64(c)?
    var log=Log{n:30}
    *{let _=mark(2);&mut log}={let _=mark(1);Log{n:31}}
    *slot(&mut log)={let _=mark(3);Log{n:32}}
    var ticket:Ticket['static,'static]=Ticket{n:40}
    reset(&mut ticket)
    print_i64(early())?
    Ok(0)
}
"#,
        "late-assignment",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n7\n1\n2\n1\n1\n2\n30\n3\n4\n31\n40\n51\n50\n7\n41\n32\n",
        b"",
    );
}

#[test]
fn native_assignment_preserves_prepared_rhs_cleanup_when_the_target_exits() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Log{n:I64}
impl Drop for Log{fn drop(self:&mut Log)->Unit{let _=print_i64(self.n)}}
fn main()->I64{
    let guard=Log{n:1}
    ({return 0}).unused=Log{n:2}
}
"#,
        "assignment-target-exit",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"2\n1\n", b"");
}
