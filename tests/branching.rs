mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

fn rejects(source: &str, code: &str) {
    let error = check_source(source).err().expect("invalid source accepted");
    assert_eq!(error.code, code, "{}\n{source}", error.message);
}

#[test]
fn branch_sugar_preserves_types_coverage_and_owner_permissions() {
    for source in [
        "fn f(n:I64)->I64{if n==0{1}else if n==1{2}else if n==2{3}else{4}}\nfn main()->I64{f(2)}",
        "fn main()->I64{if true{return 7}else\nif false{8}else{9}}",
        "enum E{A(Bytes),B}\nfn main()->I64{let e=E.A(bytes());match e{_=>{()}};let moved=move e;0}",
        "enum E{A(Bytes),B}\nfn main()->I64{var e=E.A(bytes());match mut e{_=>{e=E.B;()}};0}",
        "fn f(x:Result[Never,I64])->I64{loop{match x{Err(n)=>{return n},_=>{break true}}}}\nfn main()->I64{f(Err(7))}",
        "enum Empty{}\nfn f(x:Empty)->Never{match move x{_=>{()}}}\nfn main()->I64{0}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{}: {source}", e.message));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (source, code) in [
        (
            "enum E{A,B}\nfn f(e:E)->I64{match e{E.A=>{1}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "enum E{A,B}\nfn f(e:E)->I64{match e{_=>{1},E.A=>{2}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "enum E{A,B}\nfn f(e:E)->I64{match e{_=>{1},_=>{2}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "enum E{A}\nfn f(e:E)->I64{match e{E.A=>{1},E.A=>{2},_=>{3}}}\nfn main()->I64{0}",
            "T004",
        ),
        (
            "enum E{A}\nfn f(e:E)->I64{match e{E.A=>{1},_=>{missing}}}\nfn main()->I64{0}",
            "N002",
        ),
        (
            "enum E{A(Bytes)}\nfn main()->I64{let e=E.A(bytes());match move e{_=>{()}};match e{_=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(Bytes)}\nfn f(e:&E)->I64{match move *e{_=>{0}}}\nfn main()->I64{0}",
            "B001",
        ),
        (
            "enum E{A}\nfn main()->I64{let e=E.A;match mut e{_=>{0}}}",
            "B004",
        ),
        ("fn main()->I64{match 7{_=>{0}}}", "T001"),
        (
            "fn main()->I64{let x:Result[I64,I64]=Ok(1);match x{_=>{true}}}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
    check_source(
        "struct Hold['a]{owner:&'a Bytes}\nimpl['a] Drop for Hold['a]{fn drop(self:&mut Hold['a])->Unit{let _=self.owner.len()}}\nenum E['a]{A(Hold['a]),B}\nfn main()->I64{let owner=bytes();let e=E.A(Hold{owner:&owner});match move e{_=>{let taken=move owner;()}};0}",
    ).unwrap();
    rejects(
        "enum E{A}\nimpl Drop for E{fn drop(self:&mut E)->Unit{}}\nfn main()->I64{match move E.A{E.A=>{0},_=>{0}}}",
        "B001",
    );
}

#[test]
fn headers_continue_required_types_without_eating_declaration_boundaries() {
    let source = r#"
import std.text as words
type Count =
I64
type Text = words
.
Text
struct Row['a]{view:ByteView['a]}
type Borrow['a] = &
'a
Count
impl['a] Row
['a]
{
    fn read(self:Row['a])->ByteView['a]{self.view}
}
fn main()->Count{let text=Text.new();let row=Row{view:text.as_bytes()};I64.from(row.read().len())}
"#;
    check_source(source).unwrap();
    let formatted = vero::format_source(source).unwrap();
    check_source(&formatted).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    // A complete alias still needs a separator; multiline types do not
    // consume a following declaration or permit expression continuation.
    rejects("type Count=I64 fn main()->Count{0}", "parse");
    rejects("fn main()->I64{1\n+2}", "parse");
}

#[test]
fn public_builtin_names_have_one_reservation_and_resolution_contract() {
    for name in [
        "bytes",
        "list",
        "replace",
        "swap",
        "argument",
        "read_file",
        "print_view",
        "print_i64",
        "print_u64",
    ] {
        rejects(
            &format!("fn {name}()->I64{{7}}\nfn main()->I64{{0}}"),
            "N001",
        );
        rejects(
            &format!("import std.text as {name}\nfn main()->I64{{0}}"),
            "N004",
        );
        check_source(&format!("fn main()->I64{{let {name}=7;{name}}}")).unwrap();
    }
}

#[test]
fn native_branches_preserve_precedence_and_ordered_whole_value_discard() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Guard{n:I64}
impl Drop for Guard{fn drop(self:&mut Guard)->Unit{let _=print_i64(self.n)}}
enum Event{Data(Guard),Empty}
enum Hook{Data(Guard),Empty}
impl Drop for Hook{fn drop(self:&mut Hook)->Unit{let _=print_i64(10)}}
fn fail()->Result[I64,I64]{Err(99)}
fn early(e:Event)->Result[I64,I64]{match move e{_=>{let later=Guard{n:6};let _=fail()?;Ok(0)}}}
fn choose(n:I64)->I64{if n==0{1}else if n==1{2}else if n==2{3}else{4}}
fn main()->Result[Unit,IoError]{
    print_i64(-1.wrapping_add(2))?
    print_i64(-(1).wrapping_add(2))?
    print_i64((-1).wrapping_add(2))?
    let minimum:I8=-(128)
    print_i64(I64.from(minimum))?
    print_i64(choose(2))?
    let preserved=Event.Data(Guard{n:1})
    match preserved{_=>{print_i64(2)?;()}}
    print_i64(3)?
    match move Event.Data(Guard{n:4}){Event.Empty=>{()},_=>{let later=Guard{n:7};print_i64(8)?;()}}
    match early(Event.Data(Guard{n:5})){Ok(n)=>{print_i64(n)?;()},Err(n)=>{print_i64(n)?;()}}
    match move Hook.Data(Guard{n:11}){_=>{print_i64(12)?;()}}
    Ok(())
}
"#,
        "branches",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"-3\n-3\n1\n-128\n3\n2\n3\n4\n8\n7\n5\n6\n99\n10\n11\n12\n1\n",
        b"",
    );
}
