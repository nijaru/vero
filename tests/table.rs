use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
}

const PHYSICS: &str = r#"
import std.collections.{Table as Particles, TableSpan as ReadRows, MutTableSpan as WriteRows}

struct Particle { x: f32, vx: f32 }
fn advance(mut rows: WriteRows[Particle]) {
    for i in 0..rows.len() {
        rows.x[i] += rows.vx[i] * 0.5
    }
}
fn blend(mut x: [f32], vx: [f32]) { x[0] += vx[0] }
fn together(mut a: WriteRows[Particle], mut b: WriteRows[Particle]) {
    a.x[0] += 2.0
    b.x[0] += 3.0
}
fn velocity(rows: ReadRows[Particle]) -> view [f32] from rows { return rows.vx }
fn physics() -> ! AllocationError {
    var particles: Particles[Particle] = Table.new()
    particles.push(Particle { x: 0.0, vx: 2.0 })?
    particles.push(row: Particle { x: 1.0, vx: 4.0 })?
    {
    var rows = mut particles.span()
    advance(mut rows)
    let x = rows.x
    let vx = rows.vx
    assert(x[1] == 3.0 and vx[1] == 4.0)
    let v = rows.x[0]
    particles.push(Particle { x: 6.0, vx: 8.0 })?
    assert(v == 1.0)

    }
    var rows = mut particles.span()
    blend(mut rows.x, rows.vx)
    var (left, right) = mut particles.split_at(mid: 1)
    together(mut left, mut right)
    var x: view mut [f32] = mut right.x
    let vx = right.vx
    x[1] += vx[1]
    assert(left.x[0] == 5.0 and x[0] == 6.0 and x[1] == 14.0)
    let all = particles.span()
    let copy = all
    let (a, b) = all.split_at(1)
    assert(not copy.is_empty() and copy.len() == 3 and a.len() == 1 and b.len() == 2)
    assert(a.x[0] == 5.0 and b.x[0] == 6.0 and b.x[1] == 14.0)
    assert(velocity(b)[1] == 8.0)
    blend(mut particles.x, particles.vx)
    assert(particles.x[0] == 7.0)
}

struct Generic[T] { field: T }
fn count[T](t: Table[Generic[T]]) -> int { return t.len() }
struct Tagged[T] { value: int }
fn increment[T](mut rows: MutTableSpan[Tagged[T]]) {
    rows.value[0] += 1
}
fn generic_row() -> ! AllocationError {
    assert(count(Table.[Generic[Text]].new()) == 0)
    var t: Table[Tagged[f32]] = Table.new()
    t.push(Tagged.[f32] { value: 41 })?
    var rows = mut t.span()
    increment(mut rows)
    assert(t.value[0] == 42)
}

struct Marker { id: int }
impl Drop for Marker { fn drop(mut self) { assert(self.id > 0) } }
struct Row { a: Marker, b: Marker }
fn row(id: int) -> Row { return Row { a: Marker { id }, b: Marker { id: id * 10 } } }
fn removed() -> ! AllocationError {
    var table = Table.[Row].with_capacity(1)?
    table.push(row(1))?
    table.reserve(16)?
    assert(table.capacity() >= 17 and table.len() == 1)
    let before = table.capacity()
    let Err(.Refused) = table.reserve(int.max) else { assert(false); return }
    assert(table.capacity() == before and table.b[0].id == 10)
    table.push(row(2))?
    table.push(row(3))?
    let middle = table.swap_remove(index: 1)
    assert(middle.a.id == 2 and middle.b.id == 20)
    assert(table.len() == 2 and table.b[1].id == 30)
    let last = table.swap_remove(1)
    assert(last.a.id == 3 and last.b.id == 30)
    let only = table.swap_remove(0)
    assert(only.a.id == 1 and only.b.id == 10 and table.len() == 0)
    table.push(row(4))?
    assert(table.a[0].id == 4)
}

struct Empty {}
struct Zero { unit: Empty, n: int }
fn empty() -> ! AllocationError {
    var t = Table.[Empty].new()
    assert(t.is_empty() and t.len() == 0)
    assert(t.span().is_empty())
    assert((mut t.span()).is_empty())
    t.push(Empty {})?
    t.push(Empty {})?
    let e = t.swap_remove(0)
    let (none, one) = t.split_at(0)
    assert(none.len() == 0 and one.len() == 1)
    var z = Table.[Zero].with_capacity(3)?
    z.push(Zero { unit: Empty {}, n: 91 })?
    z.push(Zero { unit: Empty {}, n: 92 })?
    let (first, second) = z.split_at(1)
    assert(first.unit.len() == 1 and second.n[0] == 92)
    assert(z.swap_remove(0).n == 91 and z.n[0] == 92)
}
"#;

#[test]
fn native_table_cli_routes() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("main.vro"), format!(
        "{PHYSICS}\nfn main() {{ physics()?; generic_row()?; removed()?; empty()? }}\ntest \"table\" -> ! AllocationError {{ physics()?; generic_row()?; removed()?; empty()? }}\n"
    )).unwrap();
    success(vero(root, &["check", "main.vro"]));
    success(vero(
        root,
        &["inspect", "main.vro", "--decl", "advance", "--json"],
    ));
    success(vero(root, &["run", "main.vro"]));
    success(vero(root, &["build", "main.vro", "-o", "table-bin"]));
    success(Command::new(root.join("table-bin")).output().unwrap());
    success(vero(root, &["test", "main.vro"]));
}

#[test]
fn checker_rejects_invalid_table_rows_and_incompatible_loans() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let preamble =
        "struct Particle { x: f32, vx: f32 }\nfn use_columns(mut x: [f32], v: [f32]) {}\n";
    let table =
        "var particles = Table.[Particle].new()\nparticles.push(Particle { x: 1.0, vx: 2.0 })?\n";
    for (source, message) in [
        (format!("fn main() {{\n{table}var rows = mut particles.span()\nlet velocities = rows.vx\nparticles.push(Particle {{ x: 0.0, vx: 0.0 }})?\nassert(velocities[0] == 2.0)\n}}"), "conflicts with a live loan"),
        (format!("fn main() {{\n{table}var rows = mut particles.span()\nuse_columns(mut rows.x, rows.x)\n}}"), "conflicts with a live loan"),
        (format!("fn main() {{\n{table}var rows = mut particles.span()\nvar x: view mut [f32] = mut rows.x\nlet v = rows.x\nx[0] += v[0]\n}}"), "conflicts with a live loan"),
        (format!("fn main() {{\n{table}var rows = particles.span()\nrows.x[0] = 3.0\n}}"), "cannot mutate an immutable place"),
        ("struct Custom {}\nimpl Drop for Custom { fn drop(mut self) {} }\nstruct Holder { table: Table[Custom] }".into(), "cannot have custom Drop"),
        ("view struct View { x: view [int] }\nfn nope(t: TableSpan[View]) {}".into(), "cannot carry dependent views"),
        ("fn main() { let t = Table.[int].new() }".into(), "must be a nominal struct"),
        ("fn main() { let t = Table.[int].with_capacity(1) }".into(), "must be a nominal struct"),
        (format!("fn main() {{\n{table}let rows = particles.span()\nparticles.reserve(10)?\nassert(rows.len() == 1)\n}}"), "conflicts with a live loan"),
        ("fn nope[T](t: Table[T]) {}".into(), "must be a nominal struct"),
        ("struct Generic[T] { field: T }\nfn nope[T]() { let _ = Table.[Generic[T]].new() }".into(), "cannot store a dependent view"),
        ("fn bad() { let x = Table.[Particle].new().span().x; assert(x.len() == 0) }".into(), "temporary"),
    ] {
        fs::write(root.join("main.vro"), format!("{preamble}{source}\n")).unwrap();
        let output = vero(root, &["check", "main.vro"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && stderr.contains(message), "{source}\n{stderr}");
        if message == "conflicts with a live loan" {
            assert!(stderr.contains("conflicting loan acquired here"), "{stderr}");
        }
    }
}

#[test]
fn invalid_table_indices_trap() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("bounds.vro"),
        r#"
        struct Row {}
        test "negative removal" -> ! AllocationError {
            var t = Table.[Row].new()
            t.push(Row {})?
            let _ = t.swap_remove(-1)
        }
        test "end removal" {
            var t = Table.[Row].new()
            let _ = t.swap_remove(0)
        }
        test "negative split" {
            let t = Table.[Row].new()
            let _ = t.span().split_at(-1)
        }
        test "past end split" {
            var t = Table.[Row].new()
            var rows = mut t.span()
            let _ = rows.split_at(1)
        }
    "#,
    )
    .unwrap();
    let output = vero(root, &["test", "bounds.vro", "--message-format", "json"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut events = stdout
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
    for operation in ["removal", "removal", "split", "split"] {
        let event = events.next().unwrap();
        assert_eq!(event["status"], "trap", "{event}");
        assert!(
            event["error"]
                .as_str()
                .unwrap()
                .ends_with(&format!("trap: table {operation} index out of bounds")),
            "{event}"
        );
    }
    assert_eq!(events.next().unwrap()["trapped"], 4);
}

#[test]
fn column_visibility_is_checked_across_modules() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"particles\"\nroot = \".\"\nentry = \".\"\n",
    )
    .unwrap();
    fs::create_dir(root.join("rows")).unwrap();
    fs::write(
        root.join("rows/lib.vro"),
        "pub struct Particle { x: f32, pub vx: f32 }\n",
    )
    .unwrap();
    let source = "import .rows.Particle\nfn main() { let t = Table.[Particle].new(); assert(t.span().vx.len() == 0) }\n";
    fs::write(root.join("main.vro"), source).unwrap();
    success(vero(root, &["check", "--manifest", "vero.toml"]));
    fs::write(root.join("main.vro"), source.replace(".vx", ".x")).unwrap();
    let output = vero(root, &["check", "--manifest", "vero.toml"]);
    assert!(
        !output.status.success()
            && String::from_utf8_lossy(&output.stderr).contains("field x is private"),
        "{output:?}"
    );
}
