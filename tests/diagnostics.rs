mod support;
#[path = "support/trap.rs"]
mod trap;

use std::process::Command;
use support::{Directory, compiler, expect};
use vero::check_source;

#[test]
fn loop_replays_warn_once_per_source_statement() {
    for (source, expected) in [
        (
            "fn main()->I64{var n=0;while n<2{let p=&n;1;let _=*p;n=n+1};0}",
            1,
        ),
        (
            "fn main()->I64{7;var n=0;while n<2{let p=&n;1;while false{2;};let _=*p;n=n+1};3;0}",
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
fn move_notes_come_from_continuing_uninitialized_paths() {
    for branches in [
        "if flag{let _=a;}else{let _=a;return 0}",
        "if flag{let _=a;return 0}else{let _=a;}",
        "if flag{}else{let _=a;}",
    ] {
        let source =
            format!("struct T{{}}\nfn f(flag:Bool)->I64{{let a=T{{}};{branches};let _=a;0}}");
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
        "fn f(flag:Bool)->I64{var a=0;var b=0;let p=if flag{&mut a}else{&mut b};b=1;let _=*p;0}";
    let error = check_source(source).err().unwrap();
    assert_eq!(error.code, "B002");
    assert_eq!(error.span.start, source.find("b=1").unwrap());
    assert_eq!(error.related.len(), 1, "{error:?}");
    assert_eq!(error.related[0].message, "conflicting loan created here");
    assert_eq!(error.related[0].span.start, source.find("&mut b").unwrap());
}

#[test]
fn owned_field_extraction_reports_the_implementation_limit() {
    let error = check_source("struct T{}\nstruct S{t:T}\nfn f()->I64{let s=S{t:T{}};let t=s.t;0}")
        .err()
        .unwrap();
    assert_eq!(error.code, "B001");
    assert_eq!(
        error.message,
        "owned field extraction is not yet supported; move the whole record instead"
    );
}

#[test]
fn cli_bounds_each_excerpt_on_a_long_warning_line() {
    let directory = Directory::new();
    let source = directory.write(
        "warnings.vro",
        format!("fn main()->I64{{{}0}}", "1;".repeat(4000)),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"checked 2 source file(s)\n");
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
    let path = directory.write("warning.vro", "fn main()->Result[Unit,Bool]{1;Err(true)}");
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    expect(&output, 1, b"", format!(
        "{}:1:30: W001: unused value; bind or use it, or write `let _ =` to discard it\n    |\n  1 | fn main()->Result[Unit,Bool]{{1;Err(true)}}\n    |                              ^\nBool\n",
        path.canonicalize().unwrap().display()
    ).as_bytes());
}

#[test]
fn native_trap_locations_use_the_same_display_columns_as_diagnostics() {
    let directory = Directory::new();
    let binary = directory.build(
        "fn main()->I64{\tlet _=b\"界\";var zero=0;1/zero}",
        "columns",
    );
    let expected = trap::message(
        &binary.with_extension("vro"),
        "1/zero",
        "integer arithmetic overflow or zero divisor",
    );
    assert!(expected.ends_with(":1:40\n"), "{expected}");
    expect(
        &Command::new(binary).output().unwrap(),
        70,
        b"",
        expected.as_bytes(),
    );
}

#[test]
fn stderr_helpers_never_swallow_unknown_output_after_a_warning() {
    let directory = Directory::new();
    let binary = directory.build("fn main()->I64{1;0}", "warning");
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
