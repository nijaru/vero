use crate::{rejected_at, support};
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn assignment_context_does_not_read_the_destination_before_the_rhs() {
    for source in [
        "struct Row{n:i64}\nfn main()->i64{var a=Row{n:1};var b=Row{n:2};var p=mut a;let q=move p;(deref p).n={p=mut b;7};q.n+b.n}",
        "struct Row{n:i64,b:Bytes}\nfn main()->i64{var a=Row{n:1,b:Bytes.new()};let old=move a;a=Row{n:7,b:Bytes.new()};a.n+old.n}",
        "struct Row{n:i64,b:Bytes}\nfn main()->i64{var a=Row{n:1,b:Bytes.new()};let old=move a;a.n={a=Row{n:2,b:Bytes.new()};7};a.n+old.n}",
        "struct Row{n:i64}\nfn main()->i64{var a=Row{n:1};var p=mut a;let q=move p;(deref p).n={return 7}}",
        "fn pick(flag:bool)->i64{if flag{var n=0;deref {let unused=mut n;move unused}={return 1}}else{let live=2;live}}\nfn main()->i64{pick(false)}",
        "fn stop()->never{stop()}\nfn f()->never{var b=Bytes.new();let v=b.view();var n=0;deref {let _=v.len();mut n}={b.push(66).unwrap();stop()}}\nfn main()->i64{0}",
        "fn slot[origin a](p:mut[a] Result[i8,void])->mut[a] Result[i8,void]{move p}\nfn main()->i64{var r:Result[i8,void]=Ok(1);deref slot(mut r)=Err(());match (r){Ok(v)=>{i64.from(v)},Err(_)=>{9}}}",
        "struct Flag[origin a]{n:i8}\nimpl[origin a] Flag[origin a]{fn slot[origin b](p:mut[b] Flag[origin a])->mut[b] Flag[origin a]{move p}}\nfn main()->i64{var f:Flag[origin static]=Flag{n:1};deref Flag[origin static].slot(mut f)=Flag{n:7};i64.from(f.n)}",
        "fn main()->i64{var n=0;var b=Bytes.new();b.push(0).unwrap();var p=mut n;deref p={b.push(deref p).unwrap();1};n=255;i64.from(n)}",
        "struct Ticket[origin a,origin b]{n:i64}\nimpl[origin x,origin y] Drop for Ticket[origin y,origin x]{fn drop(self:mut Ticket[origin y,origin x])->void{let _=print_i64(self.n)}}\nfn reset[origin a,origin b](slot:mut Ticket[origin a,origin b])->void{deref slot=Ticket{n:41}}\nfn main()->i64{var ticket:Ticket[origin static,origin static]=Ticket{n:40};reset(mut ticket);0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    for (body, code) in [
        (
            "var a=Row{n:1,b:Bytes.new()};var p=mut a;let q=move p;(deref p).n=7; q.n",
            "B001",
        ),
        (
            "var a=Row{n:1,b:Bytes.new()};let old=move a;a.n=7;old.n",
            "B001",
        ),
        (
            "var n=0;var p=mut n;deref p={let byte:i8=1;byte};n=256;0",
            "T001",
        ),
        (
            "var a=Bytes.new();a.push(65).unwrap();let v=a.view();var slot:ByteView=b\"A\";deref {a.push(66).unwrap();mut slot}=v;0",
            "B002",
        ),
    ] {
        let source = format!("struct Row{{n:i64,b:Bytes}}\nfn main()->i64{{{body}}}");
        let error = match check_source(&source) {
            Ok(_) => panic!("invalid assignment accepted: {source}"),
            Err(error) => error,
        };
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
}

#[test]
fn shared_assignment_inputs_borrow_without_transferring_source_authority() {
    for body in [
        "let seed=Bytes.new();let data=Bytes.new();var saved:ref Bytes=ref seed;saved=data;i64.from(saved.len()+data.len())",
        "let zero:i64=0;let n:i64=7;var saved:ref i64=ref zero;saved=n;deref saved+n",
        "let zero:i64=0;var n:i64=7;let parent=mut n;var saved:ref i64=ref zero;saved=parent;let snapshot=deref saved;deref parent=8;snapshot+deref parent",
        "let zero:i64=0;let n:i64=7;let p=ref n;let q=ref p;var saved:ref i64=ref zero;saved=q;deref saved",
    ] {
        let source = format!("fn main()->i64{{{body}}}");
        check_source(&source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }

    let source = "fn main()->i64{let seed=Bytes.new();var data=Bytes.new();var saved:ref Bytes=ref seed;deref {data.push(66).unwrap();mut saved}=data;i64.from(saved.len())}";
    let error = check_source(source)
        .err()
        .expect("RHS loan is already active");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&source[error.span.start..error.span.end], "data.push");

    for (body, code) in [
        (
            "let seed=Bytes.new();var saved:ref Bytes=ref seed;saved=Bytes.new();i64.from(saved.len())",
            "B003",
        ),
        (
            "let seed=Bytes.new();let data=Bytes.new();var saved:ref Bytes=ref seed;deref {let _=data.len();mut saved}=move data;0",
            "B001",
        ),
    ] {
        let source = format!("fn main()->i64{{{body}}}");
        let error = check_source(&source)
            .err()
            .expect("invalid shared assignment");
        assert_eq!(error.code, code, "{source}: {error:?}");
    }
}

#[test]
fn native_shared_assignment_freezes_the_rhs_target_before_destination_effects() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/assignment/native_shared_assignment_freezes_the_rhs_target_before_destination_effects.vro"),
        "shared-assignment-target",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n4\n9\n6\n",
        b"",
    );
}

#[test]
fn native_assignment_resolves_late_targets_and_drops_only_displaced_values() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/assignment/native_assignment_resolves_late_targets_and_drops_only_displaced_values.vro"),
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
struct Log{n:i64}
impl Drop for Log{fn drop(self:mut Log)->void{let _=print_i64(self.n)}}
fn main()->i64{
    let guard=Log{n:1}
    ({return 0}).unused=Log{n:2}
}
"#,
        "assignment-target-exit",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"2\n1\n", b"");
}

#[test]
fn native_compound_assignment_reserves_the_place_then_updates_or_cancels() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/assignment/compound.vro"),
        "compound-assignment",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n21\n43\n",
        b"",
    );
}

#[test]
fn compound_assignment_rejects_conflicts_and_nonprimitive_targets() {
    for (source, code, message, operation) in [
        (
            "fn bad() { var x: int = 1; x += { x = 7; 2 } }",
            "B002",
            "protects reserved storage",
            "x = 7",
        ),
        (
            "fn bad() { var xs: List[int] = List[_].new(); xs[0] += { xs.try_push(1).unwrap(); 2 } }",
            "B002",
            "protects reserved storage",
            "xs.try_push(1)",
        ),
        (
            "fn bad() { var x: i64 = 1; let p = ref x; x += 2; let _ = deref p }",
            "B002",
            "live loan",
            "x += 2",
        ),
        (
            "fn bad(x: ref int) { deref x += 1 }",
            "B004",
            "modification requires",
            "deref x += 1",
        ),
        (
            "fn bad(var x: mut int) { x += 1 }",
            "T001",
            "found mut",
            "x += 1",
        ),
        (
            "fn bad() { var x: f32 = 1.0; x %= 1.0 }",
            "T001",
            "found f32",
            "x %= 1.0",
        ),
        (
            "fn bad() { var x: i64 = 1; x += u8.from(1) }",
            "T001",
            "expected i64, found u8",
            "u8.from(1)",
        ),
        (
            "fn bad() { var x: i64 = 1; let result = (x += 1) }",
            "parse",
            "expected ')'",
            "x += 1",
        ),
    ] {
        rejected_at(source, code, message, operation);
    }
}

#[test]
fn native_compound_assignment_traps_at_the_place_before_rhs_and_checks_overflow() {
    for (source, stdout, trap) in [
        (
            "fn main() -> Result[void, IoError] { var xs: List[int] = List[_].new(); xs[0] += { print_i64(99)?; 2 }; Ok(()) }",
            b"".as_slice(),
            "vero trap: index out of bounds",
        ),
        (
            "fn main() -> Result[void, IoError] { var n: i8 = 127; n += { print_i64(1)?; 1 }; Ok(()) }",
            b"1\n".as_slice(),
            "vero trap: integer arithmetic overflow or zero divisor",
        ),
    ] {
        let directory = Directory::new();
        let binary = directory.build(source, "compound-trap");
        let output = Command::new(binary).output().unwrap();
        assert_eq!(output.status.code(), Some(70), "{output:?}");
        assert_eq!(output.stdout, stdout, "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with(trap),
            "{output:?}"
        );
    }
}

#[test]
fn native_reference_locals_select_once_and_keep_real_loans() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/assignment/borrowed_locals.vro"),
        "reference-locals",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"10\n", b"");
}

#[test]
fn reference_locals_do_not_implicitly_borrow_or_reborrow() {
    for (source, code, message, operation) in [
        (
            "fn bad() { let n: int = 1; let a = mut n; deref a += 2 }",
            "B004",
            "modification requires",
            "mut n; deref a += 2",
        ),
        (
            "fn bad() { var n: int = 1; var p = mut n; let slot: mut mut int = p; let _ = deref deref slot }",
            "T001",
            "expected mut[_] int, found int",
            "p; let _",
        ),
        (
            "fn bad() { let a: ref Bytes = ref Bytes.new(); let _ = a.len() }",
            "B003",
            "cannot retain a temporary owner",
            "ref Bytes.new()",
        ),
        (
            "fn bad() { var n: int = 1; let a = ref n; deref a += 1 }",
            "B004",
            "modification requires",
            "deref a += 1",
        ),
        (
            "fn bad() { var n: int = 1; let a: mut int = mut n; n += 2; deref a += 3 }",
            "B002",
            "live loan",
            "n += 2",
        ),
        (
            "fn bad(p: ref mut int) { let a = mut deref deref p; deref a += 2 }",
            "B004",
            "modification requires",
            "mut deref deref p",
        ),
        (
            "fn bad() { var n: int = 1; let p = mut n; let q: mut int = p; deref q += 1; deref p += 1 }",
            "B001",
            "moved",
            "p += 1",
        ),
        (
            "fn bad() { var n: int = 1; let p: mut int = mut n; p = mut n }",
            "B004",
            "modification requires",
            "p = mut",
        ),
        (
            "fn bad(p: mut int) { let q: ref int = p; let _ = q }",
            "T001",
            "expected ref",
            "p; let",
        ),
        (
            "fn bad(n: int) { let p: mut int = n; let _ = p }",
            "T001",
            "expected mut",
            "n; let",
        ),
        (
            "fn bad(xs: List[int]) { let p: ref Slice[int] = xs; let _ = p }",
            "T001",
            "expected ref",
            "xs; let",
        ),
        (
            "fn bad(var xs: List[int]) { let p: mut Slice[int] = mut xs; let _ = p }",
            "T001",
            "expected Slice",
            "mut xs; let",
        ),
        (
            "fn bad(n: int) { let p: ref int = { n }; let _ = p }",
            "T001",
            "expected ref",
            "n }; let",
        ),
        (
            "fn bad(n: int) { let p: ref int = if true { n } else { ref n }; let _ = p }",
            "T001",
            "expected ref",
            "n } else",
        ),
        (
            "fn bad(n: int) { let p: ref int = match true { true => { n }, false => { ref n } }; let _ = p }",
            "T001",
            "expected ref",
            "n }, false",
        ),
        (
            "fn bad(n: int) { let p: ref int = loop { break n }; let _ = p }",
            "T001",
            "expected ref",
            "n }; let",
        ),
        (
            "fn bad(n: int) { let p = loop { if true { break ref n }; break n }; let _ = p }",
            "T001",
            "expected ref",
            "n }; let",
        ),
        (
            "fn bad(n: (int,)) { let (p,): ref (int,) = n; let _ = p }",
            "T001",
            "expected ref",
            "n; let",
        ),
    ] {
        rejected_at(source, code, message, operation);
    }
}

#[test]
fn formatter_keeps_reference_bindings_and_compound_operators() {
    let formatted =
        vero::format_source("fn half(x:mut i64){let target:mut i64=mut deref x;deref target>>=1}")
            .unwrap();
    assert!(
        formatted.contains("let target: mut i64 = mut deref x"),
        "{formatted}"
    );
    assert!(formatted.contains("deref target >>= 1"), "{formatted}");
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    check_source(&formatted).unwrap();
}
