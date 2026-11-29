use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn parameter_ownership_is_independent_of_binding_writability() {
    let declarations = r#"
struct Token{n:i64}
fn consume(value:Token)->i64{value.n}
fn identity[T](value:T)->T{value}
fn inspect[T](value:ref T)->void{}
fn relay(value:mut i64)->mut i64{value}
fn local(var value:i64)->i64{value=value+1;value}
fn redirect[origin a](var value:mut[a] i64,next:mut[a] i64)->mut[a] i64{
    deref value=10;value=next;deref value=20;value
}
"#;
    for body in [
        "let token=Token{n:7};consume(token)",
        "let n=7;identity(n)+n+local(n)",
        "let token=Token{n:7};inspect(ref token);consume(token)",
        "var n=7;let parent=mut n;let child=relay(mut deref parent);deref child=8;deref parent",
        "var n=7;let parent=mut n;let moved=relay(move parent);deref moved",
        "var n=1;var m=2;let result=redirect(mut n,mut m);deref result=30;n+m",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (source, code) in [
        (
            "fn main()->i64{let t=Token{n:7};consume(t)+consume(t)}",
            "B001",
        ),
        (
            "fn main()->i64{var n=7;let p=mut n;let q=relay(move p);deref p}",
            "B001",
        ),
        (
            "fn bad(value:i64)->void{value=1}\nfn main()->i64{0}",
            "B004",
        ),
        (
            "fn bad[origin a](value:mut[a] i64,next:mut[a] i64)->void{value=next}\nfn main()->i64{0}",
            "B004",
        ),
    ] {
        let error = vero::check_source(&format!("{declarations}\n{source}"))
            .err()
            .expect("invalid owner operation");
        assert_eq!(error.code, code, "{source}: {error:?}");
    }
}

#[test]
fn drop_receiver_origin_is_universal_and_distinct_from_nominal_origins() {
    for receiver in [
        "mut[static] Token[origin a]",
        "mut[a] Token[origin a]",
        "ref Token[origin a]",
        "Token[origin a]",
    ] {
        let source = format!(
            "struct Token[origin a]{{n:i64}}\nimpl[origin a] Drop for Token[origin a]{{fn drop(self:{receiver})->void{{}}}}\nfn main()->i64{{0}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("non-universal Drop receiver");
        assert_eq!(error.code, "T001", "{receiver}: {error:?}");
        assert!(error.message.contains("Drop requires"), "{error:?}");
    }
    vero::check_source("struct Token[origin a,origin b]{n:i64}\nimpl[origin x,origin y] Drop for Token[origin y,origin x]{fn drop(self:mut Token[origin y,origin x])->void{}}\nfn main()->i64{let token=Token[origin static,origin static]{n:7};0}").unwrap();
}

#[test]
fn native_owned_parameters_drop_once_and_reference_parameters_own_only_descriptors() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/owned_headers/native_owned_parameters_drop_once_and_reference_parameters_own_only_descriptors.vro"),
        "owned-headers",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n4\n13\n10\n30\n6\n5\n7\n",
        b"",
    );
}
