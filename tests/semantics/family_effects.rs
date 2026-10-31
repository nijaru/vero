use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn finite_hidden_mutation_paths_and_shared_clamps_run_natively() {
    let source = r#"
enum E { Empty, Full(I64) }
struct Handle['a] { slot: &'a mut E }
struct Outer['a] { inner: &'a mut Handle['a] }

fn identity[T](value: T) -> T { value }
fn inspect[T](value: &mut T) -> Unit {}
fn readonly[T](value: &T) -> Unit {}

fn run(empty: Bool) -> I64 {
    var e = if empty { E.Empty } else { E.Full(7) }
    var handle = Handle { slot: &mut e }
    let outer = Outer { inner: &mut handle }
    let _ = identity(outer)
    inspect(&mut handle)
    readonly(&handle)

    match e {
        E.Empty => { 0 },
        E.Full(n) => { n }
    }
}

fn main() -> I64 {
    let _ = print_i64(run(true))
    let _ = print_i64(run(false))
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "finite-family-effects");
    expect(&Command::new(binary).output().unwrap(), 0, b"0\n7\n", b"");
}
