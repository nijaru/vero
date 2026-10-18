mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn generic_drop_instantiates_for_type_and_origin_parameters() {
    let directory = Directory::new();
    let source = r#"
struct Marker[T] { value: I64, marker: T }
impl[T] Drop for Marker[T] {
    fn drop(self: &mut Marker[T]) -> Unit { let _=print_i64(self.value) }
}
struct ViewGuard['a, T] { view: &'a T, n: I64 }
impl['a, T] Drop for ViewGuard['a, T] {
    fn drop(self: &mut ViewGuard['a, T]) -> Unit { let _=print_i64(self.n) }
}
struct Inner[T] { value: T }
impl[T] Drop for Inner[T] {
    fn drop(self: &mut Inner[T]) -> Unit { let _=print_i64(1) }
}
struct Outer[T] { inner: Inner[T] }
impl[T] Drop for Outer[T] {
    fn drop(self: &mut Outer[T]) -> Unit { let _=print_i64(2) }
}
fn main() -> I64 {
    { let marker = Marker { value: 9, marker: 0 } }
    let n = 7
    { let guard = ViewGuard { view: &n, n: 5 } }
    { let outer = Outer { inner: Inner { value: 7 } } }
    0
}
"#;
    let binary = directory.build(source, "generic-drop");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n5\n2\n1\n",
        b"",
    );
}

#[test]
fn hook_binders_follow_the_checked_target_not_nominal_slot_order() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Pair['a, A, 'b, B] { first: &'a A, second: &'b B, n: I64 }
impl[U, 'x, T, 'y] Drop for Pair['y, T, 'x, U] {
    fn drop(self: &mut Pair['y, T, 'x, U]) -> Unit { let _=print_i64(self.n) }
}
fn main() -> I64 {
    let a: I8 = 1
    let b: I64 = 2
    let p: Pair['_, I8, '_, I64] = Pair { first: &a, second: &b, n: 42 }
    0
}
"#,
        "permuted-drop",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"42\n", b"");
}

#[test]
fn unused_layouts_and_hooks_do_not_select_generic_cleanup() {
    let directory = Directory::new();
    for (name, body) in [
        ("unused-layout", ""),
        ("unused-growing-hook", "let x: G[List[T]] = G { n: 0 }"),
    ] {
        let source = format!(
            "struct G[T] {{ n: I64 }}\n\
             impl[T] Drop for G[T] {{ fn drop(self: &mut G[T]) -> Unit {{ {body} }} }}\n\
             fn unused() -> Unit {{ let g: G[I64] = G {{ n: 0 }} }}\n\
             struct Unused {{ g: G[I64] }}\n\
             struct UnusedHook {{}}\n\
             impl Drop for UnusedHook {{ fn drop(self: &mut UnusedHook) -> Unit {{ let g: G[I64] = G {{ n: 0 }} }} }}\n\
             fn phantom[T]() -> I64 {{ 0 }}\n\
             fn main() -> I64 {{ phantom[G[I64]]() }}"
        );
        let binary = directory.build(&source, name);
        expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    }
}

#[test]
fn selected_cleanup_growth_diagnoses_without_rejecting_symbolic_source() {
    let directory = Directory::new();
    for (name, extra, body) in [
        ("direct", "", "let x: G[List[T]] = G { n: 0 }"),
        (
            "mutual",
            "struct H[T] { n: I64 }\nimpl[T] Drop for H[T] { fn drop(self: &mut H[T]) -> Unit { let g: G[T] = G { n: 0 } } }",
            "let h: H[List[T]] = H { n: 0 }",
        ),
        (
            "through-call",
            "fn make[T]() -> Unit { let g: G[T] = G { n: 0 } }",
            "make[List[T]]()",
        ),
    ] {
        let source = format!(
            "struct G[T] {{ n: I64 }}\n\
             impl[T] Drop for G[T] {{ fn drop(self: &mut G[T]) -> Unit {{ {body} }} }}\n\
             {extra}\nfn main() -> I64 {{ let g: G[I64] = G {{ n: 0 }}; 0 }}"
        );
        check_source(&source).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let path = directory.write(&format!("{name}.vro"), source);
        let output = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("build")
            .arg(path)
            .arg("-o")
            .arg(directory.as_ref().join(name))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("unbounded native instance expansion"),
            "{stderr}"
        );
        assert!(!stderr.contains("resource budget"), "{stderr}");
    }
}

#[test]
fn nominal_substitution_budget_applies_before_expanding_fields_and_payloads() {
    let directory = Directory::new();
    let parameters = (0..64)
        .map(|id| format!("T{id}"))
        .collect::<Vec<_>>()
        .join(",");
    let arguments = vec!["T"; 64].join(",");
    // T10 is a balanced 2047-node source term, accepted by source checking.
    // Substituting it 64 times would allocate 131009 nodes in a single term.
    let mut declarations = format!("struct P[{parameters}] {{}}\ntype T0 = I64\n");
    for level in 1..=10 {
        declarations.push_str(&format!(
            "type T{level} = Result[T{}, T{}]\n",
            level - 1,
            level - 1
        ));
    }
    for (name, nominal) in [
        (
            "field-budget",
            format!("struct Box[T] {{ value: P[{arguments}] }}"),
        ),
        (
            "payload-budget",
            format!("enum Box[T] {{ Value(P[{arguments}]), Empty }}"),
        ),
    ] {
        let finite =
            format!("{declarations}{nominal}\nfn main()->I64{{let empty:List[Box[T4]]=list();0}}");
        let binary = directory.build(&finite, &format!("{name}-finite"));
        expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
        let source =
            format!("{declarations}{nominal}\nfn main()->I64{{let empty:List[Box[T10]]=list();0}}");
        check_source(&source).unwrap();
        let path = directory.write(&format!("{name}.vro"), source);
        let output = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("build")
            .arg(path)
            .arg("-o")
            .arg(directory.as_ref().join(name))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("implementation resource budget"),
            "{stderr}"
        );
        assert!(!stderr.contains("unbounded"), "{stderr}");
    }
}

#[test]
fn deep_nominal_layouts_build_in_either_declaration_order() {
    let directory = Directory::new();
    for reverse in [false, true] {
        let mut source = String::new();
        for index in 0..2048 {
            let id = if reverse { 2047 - index } else { index };
            let field = if id == 2047 {
                "I64".into()
            } else {
                format!("R{}", id + 1)
            };
            source.push_str(&format!("struct R{id} {{ x: {field} }}\n"));
        }
        source.push_str("fn main()->I64{let empty:List[R0]=list();0}");
        let binary = directory.build(
            &source,
            if reverse {
                "deep-reverse"
            } else {
                "deep-forward"
            },
        );
        expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    }
}

#[test]
fn finite_cleanup_permutations_resets_and_cycles_emit_and_run() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Permute[T, U] { n: I64 }
impl[T, U] Drop for Permute[T, U] {
    fn drop(self: &mut Permute[T, U]) -> Unit {
        let _=print_i64(self.n)
        if self.n > 0 { let next: Permute[U, T] = Permute { n: self.n - 1 } }
    }
}
struct Reset[T] { n: I64 }
impl[T] Drop for Reset[T] {
    fn drop(self: &mut Reset[T]) -> Unit {
        let _=print_i64(self.n)
        if self.n > 0 { let next: Reset[I64] = Reset { n: self.n - 1 } }
    }
}
struct A[T] { n: I64 }
struct B[T] { n: I64 }
impl[T] Drop for A[T] {
    fn drop(self: &mut A[T]) -> Unit {
        let _=print_i64(self.n)
        if self.n > 0 { let next: B[List[T]] = B { n: self.n - 1 } }
    }
}
impl[T] Drop for B[T] {
    fn drop(self: &mut B[T]) -> Unit {
        let _=print_i64(self.n)
        if self.n > 0 { let next: A[I64] = A { n: self.n - 1 } }
    }
}
fn main() -> I64 {
    { let p: Permute[I8, I64] = Permute { n: 2 } }
    { let r: Reset[I8] = Reset { n: 2 } }
    { let a: A[I8] = A { n: 3 } }
    0
}
"#,
        "finite-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n0\n2\n1\n0\n3\n2\n1\n0\n",
        b"",
    );
}
