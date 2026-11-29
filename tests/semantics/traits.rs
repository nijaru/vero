use super::support::{Directory, expect};
use std::process::Command;

const SOURCE: &str = r#"
import std.io

pub fn trace(line: ByteView) {
    var out = io.stdout()
    out.write_all(line).unwrap()
}

pub trait Source {
    type Item
    fn take(self: Self, left: int, right: int) -> Self.Item
}

pub struct Token { pub value: int }
impl Drop for Token {
    fn drop(self: mut Token) { trace(b"drop token\n") }
}

pub struct Packet { token: Token }
pub fn packet() -> Packet {
    trace(b"receiver\n")
    Packet {token: Token {value: 42}}
}

impl Source for Packet {
    type Item = Token
    fn take(input: Self, a: int, b: int) -> Self.Item {
        assert(a * 10 + b == 12)
        trace(b"body\n")
        let item: Self.Item = input.token
        item
    }
}
"#;

#[test]
fn imported_trait_uses_requirement_labels_and_written_evaluation_order() {
    let directory = Directory::new();
    directory.write("source.vro", SOURCE);
    let binary = directory.build(
        r#"
import "source.vro" as source
import source.Source as Extract

fn left() -> int { source.trace(b"left\n"); 1 }
fn right() -> int { source.trace(b"right\n"); 2 }

fn main() {
    let item = source.packet().take(right: right(), left: left())
    assert(item.value == 42)
    source.trace(b"result\n")
    let _ = item
    let another = source.Source.take(right: right(), self: source.packet(), left: left())
    assert(another.value == 42)
    source.trace(b"result\n")
}
"#,
        "order",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"receiver\nright\nleft\nbody\nresult\ndrop token\nright\nreceiver\nleft\nbody\nresult\ndrop token\n",
        b"",
    );
}

#[test]
fn nominal_wide_trait_lookup_requires_scope_and_does_not_retry() {
    let directory = Directory::new();
    directory.write("source.vro", SOURCE);
    let path = directory.write(
        "not-in-scope.vro",
        r#"
import "source.vro" as source
fn main() { let _ = source.packet().take(1, 2) }
"#,
    );
    reject_file(
        &path,
        "N002: method take requires importing Source or qualifying the call",
    );

    let conflict = format!(
        "{SOURCE}\n{}",
        r#"
trait Other { fn take(self: Self, n: bool) }
impl Other for Packet { fn take(self: Self, n: bool) {} }
fn main() { let _ = packet().take(1, 2) }
"#,
    );
    reject(&conflict, "T001: ambiguous trait method take");

    let inherent = format!(
        "{SOURCE}\n{}",
        r#"
impl Packet { fn take(self: Packet) -> int { 7 } }
fn main() { assert(packet().take() == 7) }
"#,
    );
    let path = directory.write("inherent.vro", inherent);
    vero::compile(&path).unwrap_or_else(|error| panic!("{error}"));

    let field = r#"
trait Run { fn run(self: Self) -> bool }
struct Task { run: fnptr() -> int }
impl Run for Task { fn run(self: Self) -> bool { true } }
fn code() -> int { 7 }
fn main() {
    let task = Task {run: code}
    assert(task.run() == 7)
}
"#;
    let path = directory.write("field.vro", field);
    vero::compile(&path).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn trait_declarations_and_even_unused_implementations_are_checked() {
    for (source, diagnostic) in [
        (
            "trait Broken { fn get(ref self: Self) -> Self.Missing }",
            "N002: unknown associated type",
        ),
        (
            "trait Broken { type Item; type Item }",
            "N001: duplicate or reserved trait member",
        ),
        (
            "trait T { type Item }\nstruct A { value: int }\nimpl T for A {}",
            "T001: missing associated type Item",
        ),
        (
            "trait T { fn get(self: Self) -> int }\nstruct A { value: int }\nimpl T for A {}",
            "T001: missing trait method get",
        ),
        (
            r#"
trait T { type Item; fn get(self: Self) -> Self.Item }
struct A { value: int }
impl T for A { type Item = bool; fn get(self: Self) -> int { self.value } }
"#,
            "T001: method get does not match the trait signature",
        ),
        (
            r#"
trait T { fn get[origin call](ref[call] self: Self) -> int }
struct A { value: int }
impl T for A {
    fn get[origin call](self: ref[call] Self) -> int where origin call: static { self.value }
}
"#,
            "T001: trait method implementation adds an input requirement",
        ),
        (
            r#"
trait T { type Item }
struct A[origin d] { s: TextView[origin d] }
type Forever[origin d] = TextView[origin d] where origin d: static
impl[origin d] T for A[origin d] { type Item = Forever[origin d] }
"#,
            "B003: output well-formedness requires an origin outlives bound",
        ),
        (
            r#"
trait T { type Item }
struct A[origin d] { s: TextView[origin d] }
type Alias[origin d] = A[origin d]
impl[origin d] T for A[origin d] { type Item = int }
impl[origin a] T for Alias[origin a] { type Item = bool }
"#,
            "T001: overlapping trait implementation",
        ),
        (
            "trait T {}\nstruct A { value: int }\nimpl[origin a] T for A {}",
            "T001: unconstrained trait implementation parameter",
        ),
        (
            "trait T {}\nfn helper[A: T](input: A) -> A { input }",
            "T010: generic trait requirements are not supported yet",
        ),
    ] {
        reject(source, diagnostic);
    }
}

#[test]
fn trait_method_origin_arguments_use_the_ordinary_receiver_contract() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
trait Peek {
    fn peek[origin call](ref[call] self: Self) -> ref[call] int
}
struct Cell { value: int }
impl Peek for Cell {
    fn peek[origin a](self: ref[a] Self) -> ref[a] int { ref self.value }
}
fn read[origin a](cell: ref[a] Cell) -> ref[a] int {
    cell.peek[origin a]()
}
fn main() {
    let cell = Cell {value: 42}
    assert(deref read(cell) == 42)
}
"#,
        "origins",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn a_third_module_cannot_implement_a_foreign_trait_for_a_type_alias() {
    let directory = Directory::new();
    directory.write("source.vro", "pub trait T { type Item }");
    directory.write("nominal.vro", "pub struct A { value: int }");
    let path = directory.write(
        "orphan.vro",
        r#"
import "source.vro" as source
import "nominal.vro" as nominal
type Alias = nominal.A
impl source.T for Alias { type Item = int }
"#,
    );
    reject_file(
        &path,
        "N003: implementation must be in the trait or type's defining module",
    );
}

fn reject(source: &str, expected: &str) {
    let directory = Directory::new();
    reject_file(&directory.write("invalid.vro", source), expected);
}

fn reject_file(path: &std::path::Path, expected: &str) {
    let error = vero::compile(path)
        .err()
        .expect("expected checker rejection");
    assert!(error.contains(expected), "expected {expected}, got {error}");
}
