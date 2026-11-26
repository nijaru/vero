use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn finite_hidden_mutation_paths_and_shared_clamps_run_natively() {
    let source = r#"
enum E { Empty, Full(i64) }
struct Handle[origin a] { slot: mut[a] E }
struct Outer[origin a] { inner: mut[a] Handle[origin a] }

fn identity[T](value: T) -> T { value }
fn inspect[T](value: mut T) -> void {}
fn readonly[T](value: ref T) -> void {}

fn run(empty: bool) -> i64 {
    var e = if empty { E.Empty } else { E.Full(7) }
    var handle = Handle { slot: mut e }
    let outer = Outer { inner: mut handle }
    let _ = identity(outer)
    inspect(mut handle)
    readonly(ref handle)

    match e {
        E.Empty => { 0 },
        E.Full(n) => { n }
    }
}

fn main() -> i64 {
    let _ = print_i64(run(true))
    let _ = print_i64(run(false))
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "finite-family-effects");
    expect(&Command::new(binary).output().unwrap(), 0, b"0\n7\n", b"");
}
