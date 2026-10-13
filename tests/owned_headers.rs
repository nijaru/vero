mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn parameter_ownership_is_independent_of_binding_writability() {
    let declarations = r#"
struct Token{n:I64}
fn consume(value:Token)->I64{value.n}
fn identity[T](value:T)->T{value}
fn inspect[T](value:&T)->Unit{}
fn relay(value:&mut I64)->&mut I64{value}
fn local(var value:I64)->I64{value=value+1;value}
fn redirect['a](var value:&'a mut I64,next:&'a mut I64)->&'a mut I64{
    *value=10;value=next;*value=20;value
}
"#;
    for body in [
        "let token=Token{n:7};consume(token)",
        "let n=7;identity(n)+n+local(n)",
        "let token=Token{n:7};inspect(&token);consume(token)",
        "var n=7;let parent=&mut n;let child=relay(&mut *parent);*child=8;*parent",
        "var n=7;let parent=&mut n;let moved=relay(parent);*moved",
        "var n=1;var m=2;let result=redirect(&mut n,&mut m);*result=30;n+m",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (source, code) in [
        (
            "fn main()->I64{let t=Token{n:7};consume(t)+consume(t)}",
            "B001",
        ),
        (
            "fn main()->I64{var n=7;let p=&mut n;let q=relay(p);*p}",
            "B001",
        ),
        (
            "fn bad(value:I64)->Unit{value=1}\nfn main()->I64{0}",
            "B004",
        ),
        (
            "fn bad['a](value:&'a mut I64,next:&'a mut I64)->Unit{value=next}\nfn main()->I64{0}",
            "B004",
        ),
        ("fn bad[T](value:T)->Unit{}\nfn main()->I64{0}", "T010"),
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
        "&'static mut Token['a]",
        "&'a mut Token['a]",
        "&Token['a]",
        "Token['a]",
    ] {
        let source = format!(
            "struct Token['a]{{n:I64}}\nimpl['a] Drop for Token['a]{{fn drop(self:{receiver})->Unit{{}}}}\nfn main()->I64{{0}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("non-universal Drop receiver");
        assert_eq!(error.code, "T001", "{receiver}: {error:?}");
        assert!(error.message.contains("Drop requires"), "{error:?}");
    }
    vero::check_source("struct Token['a,'b]{n:I64}\nimpl['x,'y] Drop for Token['y,'x]{fn drop(self:&mut Token['y,'x])->Unit{}}\nfn main()->I64{let token=Token['static,'static]{n:7};0}").unwrap();
}

#[test]
fn native_owned_parameters_drop_once_and_reference_parameters_own_only_descriptors() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Guard{n:I64}
impl Drop for Guard{fn drop(self:&mut Guard)->Unit{let _=print_i64(self.n);self.n=99}}
fn consume(value:Guard)->Unit{let _=print_i64(value.n+1)}
fn modify(value:&mut Guard)->Unit{value.n=value.n+10}
fn local(var value:I64)->I64{value=value+1;value}
fn redirect['a](var value:&'a mut I64,next:&'a mut I64)->&'a mut I64{
    *value=10;value=next;*value=20;value
}
fn main()->I64{
    let owner=Guard{n:1};consume(owner);
    {var guard=Guard{n:3};modify(&mut guard);let _=print_i64(4)};
    let immutable=Guard{n:7};
    var n=1;var m=2;let descriptor=redirect(&mut n,&mut m);*descriptor=30;
    let _=print_i64(n);let _=print_i64(m);
    let copy=5;let _=print_i64(local(copy));let _=print_i64(copy);
    0
}
"#,
        "owned-headers",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n4\n13\n10\n30\n6\n5\n7\n",
        b"",
    );
}
