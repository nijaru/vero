mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn generic_inherent_implementations_bind_type_and_origin_parameters() {
    let source = r#"
struct Box[T] { value: T }
impl[T] Box[T] {
    fn get(self: &Box[T]) -> &T { &self.value }
}
struct Holder['a, T] { value: &'a T }
impl['a, T] Holder['a, T] {
    fn get(self: &Holder['a, T]) -> &'a T { self.value }
}
fn main() -> I64 {
    let number = Box { value: 7 }
    let seven = 7
    let reference = Holder { value: &seven }
    *number.get() + *reference.get()
}
"#;
    check_source(source).unwrap();
    check_source(
        "struct Box[T]{value:T}\nimpl[T] Box[T]{fn choose[U](self:&Box[T],value:U)->U{value}}\nfn main()->I64{let b=Box{value:7};b.choose(9)}",
    )
    .unwrap();

    let directory = Directory::new();
    let binary = directory.build(source, "generic-impls");
    expect(&Command::new(binary).output().unwrap(), 14, b"", b"");
}

#[test]
fn generic_drop_and_inline_implementation_bounds_report_the_unimplemented_boundary() {
    let error = check_source(
        "struct Guard[T]{value:T}\nimpl[T] Drop for Guard[T]{fn drop(self:&mut Guard[T])->Unit{}}\nfn main()->I64{0}",
    )
    .err()
    .expect("generic Drop is not implemented");
    assert_eq!(error.code, "T010");
    assert!(error.message.contains("generic Drop"), "{}", error.message);

    let error = check_source(
        "struct Box[T]{value:T}\nimpl[T:Copy] Box[T]{fn get(self:&Box[T])->&T{&self.value}}\nfn main()->I64{0}",
    )
    .err()
    .expect("implementation bounds are not implemented");
    assert_eq!(error.code, "parse");
    assert!(error.message.contains("bounds"), "{}", error.message);
}
