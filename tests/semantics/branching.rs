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
struct Guard[origin a] { count: mut[a] i64, value: i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) {
        deref self.count = deref self.count + 1
        let _ = print_i64(9)
    }
}
impl[origin a] Guard[origin a] {
    fn peek(self: ref Guard[origin a], present: bool) -> Option[ref i64] {
        if present { Some(ref self.value) } else { None }
    }
}
fn run(stop: bool) -> Result[void, IoError] {
    var count: i64 = 0
    var i: i64 = 0
    'next: while let Some(view) = (Guard { count: mut count, value: i }).peek(i < 2) {
        print_i64(deref view)?
        i = i + 1
        if i == 1 { continue 'next }
        if stop { break 'next }
    }
    print_i64(count)
}
fn main() -> Result[i64, IoError] { run(false)?; run(true)?; Ok(0) }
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
        "fn f(v:Option[i64])->void{while let Some(n)=v{break n}}",
        "T001",
    );
    rejects(
        "fn f(v:Option[i64])->i64{while let Some(n)=v{()};n}",
        "N002",
    );
    rejects("fn f(v:Option[i64])->void{while let Some(n)=v{n}}", "T001");
    let irrefutable = check_source("fn f(v:bool)->void{while let _=v{break}}").unwrap();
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
            "fn f(x:Option[i64])->i64{if let Some(n)=x{n}else if false{9}else{0}}",
            0,
        ),
        ("fn f(x:bool)->void{if let true=x{()}}", 0),
        ("fn f(x:bool)->i64{if let n=x{if n{1}else{2}}else{3}}", 1),
        ("fn f(x:bool)->i64{if let true|false=x{1}else{2}}", 1),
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
        "fn f(x:Option[i64])->i64{if let Some(n)=x{n}else{n}}",
        "N002",
    );
    rejects("fn f(x:bool)->void{if let n=x{1}}", "T001");
    rejects("fn f(x:bool)->i64{if let n=x{1}else{missing}}", "N002");
}

#[test]
fn if_let_keeps_support_on_success_and_cleans_before_else() {
    let source = r#"
struct Guard[origin a] { count: mut[a] i64, value: i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) { deref self.count = deref self.count + 1 }
}
impl[origin a] Guard[origin a] {
    fn peek(self: ref Guard[origin a], present: bool) -> Option[ref i64] {
        if present { Some(ref self.value) } else { None }
    }
}
fn read(value: ref i64) -> i64 { deref value }
fn run(present: bool) -> Result[void, IoError] {
    var count: i64 = 0
    let fallback: i64 = 42
    let result = read(if let Some(view) = (Guard { count: mut count, value: 7 }).peek(present) {
        view
    } else {
        print_i64(count)?
        ref fallback
    })
    print_i64(result)?
    print_i64(count)
}
fn main() -> Result[i64, IoError] { run(true)?; run(false)?; Ok(0) }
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
        "fn f(n:i64)->i64{if n==0{1}else if n==1{2}else if n==2{3}else{4}}\nfn main()->i64{f(2)}",
        "fn main()->i64{if true{return 7}else\nif false{8}else{9}}",
        "enum E{A(Bytes),B}\nfn main()->i64{let e=E.A(Bytes.new());match ref e{_=>{()}};let moved=move e;0}",
        "enum E{A(Bytes),B}\nfn main()->i64{var e=E.A(Bytes.new());match mut e{_=>{e=E.B;()}};0}",
        "fn f(x:Result[never,i64])->i64{loop{match x{Err(n)=>{return n},_=>{break true}}}}\nfn main()->i64{f(Err(7))}",
        "enum Empty{}\nfn f(x:Empty)->never{match x{_=>{()}}}\nfn main()->i64{0}",
        "fn main()->i64{match 7{_=>{0}}}",
        "enum E{A}\nimpl Drop for E{fn drop(self:mut E)->void{}}\nfn main()->i64{match E.A{E.A=>{0},_=>{0}}}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{}: {source}", e.message));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (source, code) in [
        (
            "enum E{A,B}\nfn f(e:E)->i64{match e{E.A=>{1}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "enum E{A,B}\nfn f(e:E)->i64{match e{_=>{1},E.A=>{2}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "enum E{A,B}\nfn f(e:E)->i64{match e{_=>{1},_=>{2}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "enum E{A}\nfn f(e:E)->i64{match e{E.A=>{1},E.A=>{2},_=>{3}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "enum E{A}\nfn f(e:E)->i64{match e{E.A=>{1},_=>{missing}}}\nfn main()->i64{0}",
            "N002",
        ),
        (
            "enum E{A(Bytes)}\nfn main()->i64{let e=E.A(Bytes.new());match e{_=>{()}};match e{_=>{0}}}",
            "B001",
        ),
        (
            "enum E{A(Bytes)}\nfn f(e:ref E)->i64{match deref e{_=>{0}}}\nfn main()->i64{0}",
            "B001",
        ),
        (
            "enum E{A}\nfn main()->i64{let e=E.A;match mut e{_=>{0}}}",
            "B004",
        ),
        (
            "fn main()->i64{let x:Result[i64,i64]=Ok(1);match x{_=>{true}}}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
    check_source(
        "struct Hold[origin a]{owner:ref[a] Bytes}\nimpl[origin a] Drop for Hold[origin a]{fn drop(self:mut Hold[origin a])->void{let _=self.owner.len()}}\nenum E[origin a]{A(Hold[origin a]),B}\nfn main()->i64{let owner=Bytes.new();let e=E.A(Hold{owner:ref owner});match e{_=>{let taken=move owner;()}};0}",
    ).unwrap();
}

#[test]
fn headers_continue_required_types_without_eating_declaration_boundaries() {
    let source = r#"
import std.text as words
type Count =
i64
type Text = words
.
Text
struct Row[origin a]{view:ByteView[origin a]}
type Borrow[origin a] = ref[a]

Count
impl[origin a] Row
[origin a]
{
    fn read(self:Row[origin a])->ByteView[origin a]{self.view}
}
fn main()->Count{let text=Text.new();let row=Row{view:text.as_bytes()};i64.from(row.read().len())}
"#;
    check_source(source).unwrap();
    let formatted = vero::format_source(source).unwrap();
    check_source(&formatted).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    // A complete alias still needs a separator; multiline types do not
    // consume a following declaration or permit expression continuation.
    rejects("type Count=i64 fn main()->Count{0}", "parse");
    rejects("fn main()->i64{1\n+2}", "parse");
}

#[test]
fn public_builtin_names_have_one_reservation_and_resolution_contract() {
    for name in [
        "replace",
        "swap",
        "read_file",
        "print_view",
        "print_i64",
        "print_u64",
    ] {
        rejects(
            &format!("fn {name}()->i64{{7}}\nfn main()->i64{{0}}"),
            "N001",
        );
        rejects(
            &format!("import std.text as {name}\nfn main()->i64{{0}}"),
            "N004",
        );
        check_source(&format!("fn main()->i64{{let {name}=7;{name}}}")).unwrap();
    }
    for name in ["bytes", "list"] {
        check_source(&format!(
            "fn {name}()->i64{{7}}\nfn main()->i64{{{name}()}}"
        ))
        .unwrap();
    }
    check_source("fn argument()->i64{7}\nfn main()->i64{argument()}").unwrap();
    rejects("fn main()->i64{let _=argument(0);0}", "N002");
    rejects("fn main()->i64{let _=_argument(0);0}", "N002");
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
