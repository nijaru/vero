use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

fn rejects(source: &str, code: &str) {
    let error = check_source(source).err().expect("invalid source accepted");
    assert_eq!(error.code, code, "{}\n{source}", error.message);
}

#[test]
fn while_let_cleans_support_on_every_iteration_exit() {
    let source = r#"
struct Guard['a] { count: mut[a] I64, value: I64 }
impl['a] Drop for Guard['a] {
    fn drop(self: mut Guard['a]) {
        deref self.count = deref self.count + 1
        let _ = print_i64(9)
    }
}
impl['a] Guard['a] {
    fn peek(self: ref Guard['a], present: Bool) -> Option[ref I64] {
        if present { Some(ref self.value) } else { None }
    }
}
fn run(stop: Bool) -> Result[void, IoError] {
    var count: I64 = 0
    var i: I64 = 0
    'next: while let Some(view) = (Guard { count: mut count, value: i }).peek(i < 2) {
        print_i64(deref view)?
        i = i + 1
        if i == 1 { continue 'next }
        if stop { break 'next }
    }
    print_i64(count)
}
fn main() -> Result[I64, IoError] { run(false)?; run(true)?; Ok(0) }
"#;
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "while-let-support");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n9\n1\n9\n9\n3\n0\n9\n1\n9\n2\n",
        b"",
    );
    rejects(
        &source.replace("print_i64(deref view)?", "print_i64(count)?"),
        "B002",
    );
    rejects(
        "fn f(v:Option[I64])->void{while let Some(n)=v{break n}}",
        "T001",
    );
    rejects(
        "fn f(v:Option[I64])->I64{while let Some(n)=v{()};n}",
        "N002",
    );
    rejects("fn f(v:Option[I64])->void{while let Some(n)=v{n}}", "T001");
    let irrefutable = check_source("fn f(v:Bool)->void{while let _=v{break}}").unwrap();
    let [warning] = irrefutable.warnings() else {
        panic!("expected a single coverage warning")
    };
    assert_eq!(warning.code, "W002");
    assert!(warning.message.contains("irrefutable while let"));
}

#[test]
fn if_let_scopes_bindings_and_warns_from_public_coverage() {
    for (source, warnings) in [
        (
            "fn f(x:Option[I64])->I64{if let Some(n)=x{n}else if false{9}else{0}}",
            0,
        ),
        ("fn f(x:Bool)->void{if let true=x{()}}", 0),
        ("fn f(x:Bool)->I64{if let n=x{if n{1}else{2}}else{3}}", 1),
        ("fn f(x:Bool)->I64{if let true|false=x{1}else{2}}", 1),
    ] {
        let formatted = vero::format_source(source).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
        let program =
            check_source(&formatted).unwrap_or_else(|error| panic!("{source}: {error:?}"));
        assert_eq!(
            program
                .warnings()
                .iter()
                .filter(|w| w.code == "W002")
                .count(),
            warnings
        );
    }
    rejects(
        "fn f(x:Option[I64])->I64{if let Some(n)=x{n}else{n}}",
        "N002",
    );
    rejects("fn f(x:Bool)->void{if let n=x{1}}", "T001");
    rejects("fn f(x:Bool)->I64{if let n=x{1}else{missing}}", "N002");
}

#[test]
fn if_let_keeps_support_on_success_and_cleans_before_else() {
    let source = r#"
struct Guard['a] { count: mut[a] I64, value: I64 }
impl['a] Drop for Guard['a] {
    fn drop(self: mut Guard['a]) { deref self.count = deref self.count + 1 }
}
impl['a] Guard['a] {
    fn peek(self: ref Guard['a], present: Bool) -> Option[ref I64] {
        if present { Some(ref self.value) } else { None }
    }
}
fn read(value: ref I64) -> I64 { deref value }
fn run(present: Bool) -> Result[void, IoError] {
    var count: I64 = 0
    let fallback: I64 = 42
    let result = read(if let Some(view) = (Guard { count: mut count, value: 7 }).peek(present) {
        view
    } else {
        print_i64(count)?
        ref fallback
    })
    print_i64(result)?
    print_i64(count)
}
fn main() -> Result[I64, IoError] { run(true)?; run(false)?; Ok(0) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "if-let-support");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n1\n1\n42\n1\n",
        b"",
    );
    rejects(
        &source.replace("        view\n", "        ref count\n"),
        "B002",
    );
}

#[test]
fn branch_sugar_preserves_types_coverage_and_owner_permissions() {
    for source in [
        "fn f(n:I64)->I64{if n==0{1}else if n==1{2}else if n==2{3}else{4}}\nfn main()->I64{f(2)}",
        "fn main()->I64{if true{return 7}else\nif false{8}else{9}}",
        "enum E{A(Bytes),B}\nfn main()->I64{let e=E.A(bytes());match ref e{_=>{()}};let moved=move e;0}",
        "enum E{A(Bytes),B}\nfn main()->I64{var e=E.A(bytes());match mut e{_=>{e=E.B;()}};0}",
        "fn f(x:Result[Never,I64])->I64{loop{match x{Err(n)=>{return n},_=>{break true}}}}\nfn main()->I64{f(Err(7))}",
        "enum Empty{}\nfn f(x:Empty)->Never{match x{_=>{()}}}\nfn main()->I64{0}",
        "fn main()->I64{match 7{_=>{0}}}",
        "enum E{A}\nimpl Drop for E{fn drop(self:mut E)->void{}}\nfn main()->I64{match E.A{E.A=>{0},_=>{0}}}",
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
            "enum E{A(Bytes)}\nfn main()->I64{let e=E.A(bytes());match e{_=>{()}};match e{_=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(Bytes)}\nfn f(e:ref E)->I64{match deref e{_=>{0}}}\nfn main()->I64{0}",
            "B001",
        ),
        (
            "enum E{A}\nfn main()->I64{let e=E.A;match mut e{_=>{0}}}",
            "B004",
        ),
        (
            "fn main()->I64{let x:Result[I64,I64]=Ok(1);match x{_=>{true}}}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
    check_source(
        "struct Hold['a]{owner:ref[a] Bytes}\nimpl['a] Drop for Hold['a]{fn drop(self:mut Hold['a])->void{let _=self.owner.len()}}\nenum E['a]{A(Hold['a]),B}\nfn main()->I64{let owner=bytes();let e=E.A(Hold{owner:ref owner});match e{_=>{let taken=move owner;()}};0}",
    ).unwrap();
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
type Borrow['a] = ref[a]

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
    check_source("fn argument()->I64{7}\nfn main()->I64{argument()}").unwrap();
    rejects("fn main()->I64{let _=argument(0);0}", "N002");
    rejects("fn main()->I64{let _=_argument(0);0}", "N002");
}

#[test]
fn native_branches_preserve_precedence_and_ordered_whole_value_discard() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/branching/native_branches_preserve_precedence_and_ordered_whole_value_discard.vro"),
        "branches",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"-3\n-3\n1\n-128\n3\n1\n2\n3\n4\n8\n7\n5\n6\n99\n10\n11\n12\n",
        b"",
    );
}
