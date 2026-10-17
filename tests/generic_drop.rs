mod support;

use std::process::Command;
use support::{Directory, expect};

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
