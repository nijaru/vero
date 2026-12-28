use std::process::{Command, Output};
use vero::util::TempDir;

fn invoke_at(dir: &TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap()
}

fn const_source(text: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    std::fs::write(dir.path().join("main.vro"), text).unwrap();
    dir
}

fn const_ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn const_generics_infer_from_arrays_and_expected_results_before_defaults() {
    let dir = const_source(
        r#"
const WIDTH = triangular(3)
pub const fn triangular(n: int) -> int {
    var accum = 0
    for i in 0..=n { accum += i }
    return accum
}
struct Cells[T, const N: int = WIDTH] { contents: Array[T, N] }
fn fill[const N: int = WIDTH]() -> Array[int, N] { return [7; N] }
fn length[T, const N: int](values: Array[T, N]) -> int { return N }
fn interior[const N: int](values: Array[int, const N + 2]) -> int { return N }
fn limit[const N: int = WIDTH](val: int = N + 1) -> int { return val }
fn relay[const N: int]() -> int { return limit.[N]() }
fn main() {
    let values: Array[int, 4] = fill()
    let other: Cells[int] = Cells { contents: fill() }
    assert(length(values) == 4)
    assert(length(other.contents) == 6)
    assert(length([0, 1, 2]) == 3)
    assert(interior(values) == 2)
    assert(limit() == 7)
    assert(relay.[8]() == 9)
    let runtime_input = length(values)
    assert(triangular(runtime_input) == 10)
}
"#,
    );
    const_ok(invoke_at(&dir, &["check", "main.vro"]));
    const_ok(invoke_at(&dir, &["run", "main.vro"]));
    let inspected = const_ok(invoke_at(&dir, &["inspect", "main.vro"]));
    assert!(inspected.contains("const fn triangular"), "{inspected}");
    assert!(inspected.contains("const N: int = 6"), "{inspected}");
    assert!(inspected.contains("Array[int, N]"), "{inspected}");
}

#[test]
fn const_short_circuit_and_forward_checked_recursion() {
    let dir = const_source(
        r#"
const SKIP = false and (1 / 0 == 0)
const TOTAL = factorial(5)
const fn factorial(n: int) -> int {
    if n == 0 { return 1 }
    return n * factorial(n - 1)
}
fn choose[const B: bool = SKIP]() -> bool { return B }
fn main() {
    assert(TOTAL == 120)
    assert(not choose())
    assert(choose.[true]())
}
"#,
    );
    const_ok(invoke_at(&dir, &["run", "main.vro"]));
}

#[test]
fn imported_const_fn_is_available_for_types_and_runtime_calls() {
    let dir = const_source(
        r#"
import .sizes.{square, Width}
fn main() {
    let values: Array[int, const square(2)] = [5; Width]
    assert(values.len() == square(2))
}
"#,
    );
    std::fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = \"app\"\nroot = \"src\"\nentry = \"src\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("src/sizes")).unwrap();
    std::fs::rename(dir.path().join("main.vro"), dir.path().join("src/main.vro")).unwrap();
    std::fs::write(
        dir.path().join("src/sizes/lib.vro"),
        r#"
pub const Width = square(2)
pub const fn square(n: int) -> int { return n * n }
"#,
    )
    .unwrap();
    const_ok(invoke_at(&dir, &["run", "--manifest", "vero.toml"]));
}

#[test]
fn const_rejects_type_confusion_effects_overflow_and_source_limits() {
    for (source, message) in [
        (
            "fn f[const N: f32]() {}\nfn main() {}",
            "const generic parameter requires",
        ),
        (
            "fn f[const N: int]() -> N { return N }\nfn main() {}",
            "is a value, not a type",
        ),
        (
            "fn f[const N: int]() {}\nfn main() { f.[true]() }",
            "expected int, found bool",
        ),
        (
            "fn runtime() -> int { return 2 }\nconst fn f() -> int { return runtime() }\nfn main() {}",
            "requires a const fn call",
        ),
        (
            "const fn f(n: i8) -> i8 { return n + 1 }\nconst X = f(127)\nfn main() {}",
            "out of range",
        ),
        (
            "fn f[const N: int]() -> Array[int, const N - 2] { return [0; N - 2] }\nfn main() { let _ = f.[1]() }",
            "array length must be a nonnegative integer",
        ),
        (
            "const fn f(n: int) -> int { return f(n + 1) }\nconst X = f(0)\nfn main() {}",
            "implementation_limit",
        ),
        (
            "const fn f() -> int { for {} }\nconst X = f()\nfn main() {}",
            "constant evaluation exceeds 100000 steps",
        ),
        (
            "const A = f(1)\nconst B = f(2)\nconst fn f(n: int) -> int { return B + n }\nfn main() {}",
            "cyclic constant dependency",
        ),
    ] {
        let dir = const_source(source);
        let out = invoke_at(&dir, &["check", "main.vro", "--message-format", "json"]);
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && diagnostic.contains(message),
            "{source}\n{diagnostic}"
        );
    }
}
