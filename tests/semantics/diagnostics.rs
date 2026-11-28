use crate::support;
use crate::support::trap;

use std::process::Command;
use support::{Directory, compiler, expect};
use vero::check_source;

#[test]
fn bare_variant_like_binding_points_to_the_covering_pattern() {
    let source =
        "fn f(value: Option[int]) -> i64 { match value { None => { 0 }, Some(_) => { 1 } } }";
    let error = check_source(source)
        .err()
        .expect("bare name silently became a variant");
    assert_eq!(error.code, "T004");
    let note = &error.related[0];
    assert_eq!(&source[note.span.start..note.span.end], "None");
    assert!(note.message.contains("write `.None`"), "{error:?}");
    assert!(check_source(&source.replace("None =>", ".None =>")).is_ok());
}

#[test]
fn final_variant_like_binding_warns_without_changing_coverage() {
    let source =
        "enum Color{Red,Green,Blue};fn f(c:Color)->i64{match c{Color.Red=>{1},Green=>{2}}}";
    let program = check_source(source).unwrap();
    let [warning] = program.warnings() else {
        panic!("expected one warning, got {:?}", program.warnings());
    };
    assert_eq!(warning.code, "W003");
    assert_eq!(&source[warning.span.start..warning.span.end], "Green");
    assert!(warning.message.contains("write `.Green`"));
    let explicit = source.replace("Green=>", ".Green=>");
    assert_eq!(check_source(&explicit).err().unwrap().code, "T004");
    let exhaustive = explicit.replace(".Green=>{2}", ".Green|.Blue=>{2}");
    assert!(check_source(&exhaustive).unwrap().warnings().is_empty());
    assert!(
        check_source(&source.replace("Green=>", "other=>"))
            .unwrap()
            .warnings()
            .is_empty()
    );
}

#[test]
fn variant_binding_warns_in_borrowed_matches_and_loop_replays() {
    let source = "fn f(v:Option[i64])->void{while false{let _=match ref v{Some(n)=>{deref n},None=>{0}}};()}";
    let program = check_source(source).unwrap();
    let [warning] = program.warnings() else {
        panic!("expected one warning, got {:?}", program.warnings());
    };
    assert_eq!(warning.code, "W003");
    assert_eq!(&source[warning.span.start..warning.span.end], "None");
}

#[test]
fn loop_replays_warn_once_per_source_statement() {
    for (source, expected) in [
        (
            "fn main()->i64{var n=0;while n<2{let p=ref n;1;let _=deref p;n=n+1};0}",
            1,
        ),
        (
            "fn main()->i64{7;var n=0;while n<2{let p=ref n;1;while false{2;};let _=deref p;n=n+1};3;0}",
            4,
        ),
    ] {
        let program = check_source(source).unwrap();
        let warnings = program.warnings();
        assert_eq!(warnings.len(), expected, "{warnings:?}");
        assert!(warnings.iter().all(|warning| warning.code == "W001"));
        let spans = warnings
            .iter()
            .map(|warning| warning.span)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(spans.len(), expected);
    }
}

#[test]
fn irrefutable_declaration_else_warns_from_public_types_not_values() {
    for (source, pattern) in [
        (
            "fn f(v:i64)->i64{let number=v else{return 0};number}",
            Some("number"),
        ),
        (
            "fn f(v:bool)->void{let true|false=v else{return};()}",
            Some("true|false"),
        ),
        (
            "fn f(v:u8)->void{let 0..=127|128..=255=v else{return};()}",
            Some("0..=127|128..=255"),
        ),
        (
            "enum E{Dead(never),Live(i64)};fn f(v:ref E)->i64{let E.Live(n)=v else{return 0};deref n}",
            Some("E.Live(n)"),
        ),
        (
            "fn f[T](v:Result[T,never])->T{let Ok(n)=v else{loop{}};n}",
            Some("Ok(n)"),
        ),
        ("fn f(v:bool)->void{let true=v else{return};()}", None),
        ("fn f()->void{let true=true else{return};()}", None),
        (
            "enum E{A,B};fn make()->E{E.A};fn f()->void{let E.A=make() else{return};()}",
            None,
        ),
        (
            "fn f[E](v:Result[i64,E])->i64{let Ok(n)=v else{return 0};n};fn main()->i64{f[never](Ok(1))}",
            None,
        ),
        ("fn f(v:u8)->void{let 0..=255=v;()}", None),
        ("fn f(v:never)->void{let _=v else{return}}", None),
        ("fn f()->void{let n:i64=loop{} else{return}}", None),
    ] {
        let program = check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let warnings = program.warnings();
        assert_eq!(
            warnings.len(),
            usize::from(pattern.is_some()),
            "{source}\n{warnings:?}"
        );
        if let Some(pattern) = pattern {
            let warning = &warnings[0];
            assert_eq!(warning.code, "W002");
            assert_eq!(&source[warning.span.start..warning.span.end], pattern);
            assert!(warning.message.contains("else block cannot be selected"));
        }
    }
}

#[test]
fn declaration_else_warnings_are_lexical_across_choices_and_loop_replays() {
    let source = "fn f(flag:bool)->i64{let true|false=flag;var i=0;while i<2{let n=i else{continue};1;i=n+1};i}";
    let program = check_source(source).unwrap();
    let warnings = program.warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    for (warning, (code, snippet)) in warnings.iter().zip([("W002", "n"), ("W001", "1")]) {
        assert_eq!(warning.code, code);
        assert_eq!(&source[warning.span.start..warning.span.end], snippet);
    }
}

#[test]
fn move_notes_come_from_continuing_uninitialized_paths() {
    for branches in [
        "if flag{let _=a;}else{let _=a;return 0}",
        "if flag{let _=a;return 0}else{let _=a;}",
        "if flag{}else{let _=a;}",
    ] {
        let source =
            format!("struct T{{}}\nfn f(flag:bool)->i64{{let a=T{{}};{branches};let _=a;0}}");
        let error = check_source(&source).err().unwrap();
        assert_eq!(error.code, "B001");
        assert_eq!(error.span.start, source.rfind("=a;").unwrap() + 1);
        assert_eq!(error.related.len(), 1, "{error:?}");
        assert_eq!(error.related[0].message, "moved here");
        assert_eq!(
            error.related[0].span.start,
            source.find("=a;}").unwrap() + 1,
            "{error:?}"
        );
    }
}

#[test]
fn loan_note_selects_an_overlapping_candidate() {
    let source =
        "fn f(flag:bool)->i64{var a=0;var b=0;let p=if flag{mut a}else{mut b};b=1;let _=deref p;0}";
    let error = check_source(source).err().unwrap();
    assert_eq!(error.code, "B002");
    assert_eq!(error.span.start, source.find("b=1").unwrap());
    assert_eq!(error.related.len(), 2, "{error:?}");
    assert_eq!(error.related[0].message, "conflicting loan created here");
    assert_eq!(error.related[0].span.start, source.find("mut b").unwrap());
    assert_eq!(
        error.related[1].span.start,
        source.find("deref p").unwrap() + "deref ".len()
    );
}

#[test]
fn loan_note_points_to_the_demanded_view_not_a_later_sibling_use() {
    let source = "struct Views[origin a,origin b]{first:ByteView[origin a],other:ByteView[origin b]};fn f()->int{var data=Bytes.new();let other=Bytes.new();let v=Views{first:data.view(),other:other.view()};data.push(66).unwrap();v.first.len()+v.other.len()}";
    let error = check_source(source).err().unwrap();
    assert_eq!(error.code, "B002");
    let use_note = error
        .related
        .iter()
        .find(|note| note.message.contains("this use keeps"))
        .unwrap();
    assert_eq!(&source[use_note.span.start..use_note.span.end], "v.first");
}

#[test]
fn loan_note_can_point_back_to_a_use_on_the_next_iteration() {
    let source = "fn f(flag:bool)->void{var data=Bytes.new();let v=data.view();while flag{let _=v.len();data.push(66).unwrap()}}";
    let error = check_source(source).err().unwrap();
    assert_eq!(error.code, "B002");
    let note = error
        .related
        .iter()
        .find(|note| note.message.contains("this use keeps"))
        .unwrap();
    assert_eq!(note.span.start, source.find("v.len()").unwrap());
    assert!(note.span.start < error.span.start);
}

#[test]
fn pattern_copy_errors_distinguish_generic_proof_from_known_affinity() {
    for (parameters, ty, caller, reason) in [
        (
            "[T]",
            "T",
            ";fn main()->i64{extract(R{value:7})}",
            "T is not proven Copy by the generic interface; later instantiations do not change acquisition",
        ),
        (
            "",
            "Bytes",
            "",
            "Bytes is not Copy; borrow the owner to inspect its fields without consuming it",
        ),
    ] {
        let source = format!(
            "struct R[T]{{value:T}};impl[T] Drop for R[T]{{fn drop(self:mut R[T])->void{{}}}};fn extract{parameters}(owner:R[{ty}])->{ty}{{let R{{value}}=owner;value}}{caller}"
        );
        let error = check_source(&source).err().unwrap();
        assert_eq!(error.code, "B001", "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "value");
        assert!(
            error.related.iter().any(|note| note.message == reason),
            "{error:?}"
        );
        let owner = error
            .related
            .iter()
            .find(|note| note.message.contains("Drop at pattern completion"))
            .unwrap();
        assert_eq!(&source[owner.span.start..owner.span.end], "R{value}");
    }
}

#[test]
fn pattern_drop_errors_explain_implicit_cleanup_without_releasing_live_results() {
    for body in [
        "let Guard{pair:Pair{left,..}}=Guard{pair:mut pair};deref left",
        "let Guard{pair:Pair{flag:true,left,..}}|Guard{pair:Pair{flag:false,left,..}}=Guard{pair:mut pair};deref left",
        "let Guard{pair:Pair{flag:true,left,..}}=Guard{pair:mut pair}else{return 0};deref left",
        "match (Guard{pair:mut pair}){Guard{pair:Pair{left,..}} if deref left>0=>{deref left},_=>{0}}",
    ] {
        let source = format!(
            "struct Pair{{flag:bool,left:i64}};struct Guard[origin a]{{pair:mut[a] Pair}};impl[origin a] Drop for Guard[origin a]{{fn drop(self:mut Guard[origin a])->void{{}}}};fn main()->i64{{var pair=Pair{{flag:true,left:1}};{body}}}"
        );
        let error = check_source(&source)
            .err()
            .expect("live result crossed owner Drop");
        assert_eq!(error.code, "B002", "{source}\n{error:?}");
        assert!(
            error
                .message
                .contains("implicit Drop at pattern completion"),
            "{error:?}"
        );
        let owner = error
            .related
            .iter()
            .find(|note| note.message.contains("implicit Drop at pattern completion"))
            .unwrap_or_else(|| panic!("{source}\n{error:?}"));
        let pattern = &source[owner.span.start..owner.span.end];
        assert!(
            pattern.starts_with("Guard{") && pattern.contains("left"),
            "{pattern}"
        );
    }
}

#[test]
fn repeated_owned_field_extraction_reports_the_moved_field() {
    let source = "struct T{}\nstruct S{t:T}\nfn f()->i64{let s=S{t:T{}};let t=s.t;let again=s.t;0}";
    let error = check_source(source).err().unwrap();
    assert_eq!(error.code, "B001");
    assert_eq!(error.span.start, source.rfind("s.t").unwrap());
    assert_eq!(&source[error.span.start..error.span.end], "s.t");
    assert_eq!(error.related[0].span.start, source.find("s.t").unwrap());
    assert!(error.message.contains("moved"));
}

#[test]
fn cli_bounds_each_excerpt_on_a_long_warning_line() {
    let directory = Directory::new();
    let source = directory.write(
        "warnings.vro",
        format!("fn main()->i64{{{}0}}", "1;".repeat(4000)),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"checked 5 source file(s)\n");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.matches(": W001:").count(), 4000);
    assert!(stderr.len() < 4000 * 512, "{} stderr bytes", stderr.len());
    assert!(stderr.contains("..."));
    assert!(stderr.contains("warnings.vro:1:16: W001:"));
    assert!(stderr.contains("warnings.vro:1:8014: W001:"));
}

#[test]
fn cli_run_preserves_warning_and_runtime_error_stderr() {
    let directory = Directory::new();
    let path = directory.write("warning.vro", "fn main()->Result[void,bool]{1;Err(true)}");
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    expect(&output, 1, b"", format!(
        "{}:1:30: W001: unused value; bind or use it, or write `let _ =` to discard it\n    |\n  1 | fn main()->Result[void,bool]{{1;Err(true)}}\n    |                              ^\nbool\n",
        path.canonicalize().unwrap().display()
    ).as_bytes());
}

#[test]
fn native_trap_locations_preserve_byte_columns() {
    let directory = Directory::new();
    let binary = directory.build(
        "fn main()->i64{\tlet _=b\"界\";var zero=0;1/zero}",
        "columns",
    );
    let expected = trap::message(
        &binary.with_extension("vro"),
        "1/zero",
        "integer arithmetic overflow or zero divisor",
    );
    assert!(expected.ends_with(":1:41\n"), "{expected}");
    expect(
        &Command::new(binary).output().unwrap(),
        70,
        b"",
        expected.as_bytes(),
    );
}

#[test]
fn excessive_syntax_nesting_is_a_diagnostic_not_a_stack_abort() {
    let mut matches = "0".to_owned();
    let mut alternatives = "0".to_owned();
    for _ in 0..20 {
        matches = format!("match true{{true=>{{{matches}}},false=>{{0}}}}");
        alternatives = format!("match true{{true|false=>{{{alternatives}}}}}");
    }
    // Exercise recursive grammar, iterative Pratt/path construction, and
    // malformed input cleanup. These cases test syntax limits, not typing.
    let sources = [
        format!(
            "fn main()->i64{{{}0{}}}",
            "(".repeat(1000),
            ")".repeat(1000)
        ),
        format!("fn main()->i64{{{}", "(".repeat(1000)),
        format!("fn f(x:{}i64)->void{{}}", "ref ".repeat(1000)),
        format!(
            "fn f(x:{}i64{})->void{{}}",
            "List[".repeat(1000),
            "]".repeat(1000)
        ),
        format!("fn main()->bool{{{}true}}", "not ".repeat(1000)),
        format!("fn main()->i64{{{}0}}", "0+".repeat(1000)),
        format!("fn f()->i64{{x{}}}", ".field".repeat(1000)),
        format!("fn f()->i64{{match 0{{E{}=>{{0}}}}}}", ".Case".repeat(1000)),
        format!(
            "fn main()->i64{{let {}n{}=0;n}}",
            "(".repeat(1000),
            ")".repeat(1000)
        ),
        format!(
            "fn main()->i64{{match true{{{}true{}=>{{0}},false=>{{0}}}}}}",
            "(".repeat(1000),
            ")".repeat(1000)
        ),
        format!("fn main()->i64{{{}{{0}}}}", "if false{0}else ".repeat(1000)),
        format!("fn main()->i64{{{matches}}}"),
        format!("fn main()->i64{{{alternatives}}}"),
    ];
    let directory = Directory::new();
    for (index, source) in sources.iter().enumerate() {
        // Also exercise the public APIs on the ordinary Rust test-thread stack.
        for error in [
            check_source(source).err().expect("deep syntax accepted"),
            vero::format_source(source).expect_err("deep format accepted"),
        ] {
            assert_eq!(error.code, "T010", "case {index}: {error:?}");
            assert!(error.message.contains("source syntax nesting"), "{error:?}");
        }
        let path = directory.write(&format!("deep-{index}.vro"), source);
        for command in ["check", "fmt"] {
            let mut invocation = Command::new(env!("CARGO_BIN_EXE_vero"));
            invocation.arg(command).arg(&path);
            if command == "fmt" {
                invocation.arg("--write");
            }
            let output = invocation.output().unwrap();
            assert_eq!(output.status.code(), Some(1), "case {index}: {output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(stderr.contains(": T010: source syntax nesting"), "{stderr}");
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), *source);
    }
    // A bounded nested match still checks, and width does not spend depth.
    let mut body = "0".to_owned();
    for _ in 0..8 {
        body = format!("match true{{true=>{{{body}}},false=>{{0}}}}");
    }
    let source = format!("fn main()->i64{{{}{body}}}", "let _=0;".repeat(1000));
    check_source(&source).unwrap();
    let formatted = vero::format_source(&source).unwrap();
    check_source(&formatted).unwrap();
}

#[test]
fn stderr_helpers_never_swallow_unknown_output_after_a_warning() {
    let directory = Directory::new();
    let binary = directory.build("fn main()->i64{1;0}", "warning");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let source = directory.as_ref().join("warning.vro");
    let mut output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(source)
        .output()
        .unwrap();
    output.stdout.clear();
    compiler::expect_build(output.clone());
    // The generic/runtime helper must compare even known compiler warnings.
    assert!(std::panic::catch_unwind(|| expect(&output, 0, b"", b"")).is_err());
    let warning = output.stderr.clone();
    for suffix in [
        b"unexpected runtime output\n".as_slice(),
        b"file.vro:1:1: B002: error\n",
        b"file.vro:1:1: W999: new warning\n",
        b"\xff\n",
    ] {
        output.stderr = warning.clone();
        output.stderr.extend_from_slice(suffix);
        assert!(std::panic::catch_unwind(|| compiler::expect_build(output.clone())).is_err());
        assert!(std::panic::catch_unwind(|| expect(&output, 0, b"", &warning)).is_err());
    }
    // A W001-looking header is not sufficient without a complete known block.
    output.stderr = b"file.vro:1:1: W001: unknown warning\ntrailing output\n".to_vec();
    assert!(std::panic::catch_unwind(|| compiler::expect_build(output.clone())).is_err());
}
