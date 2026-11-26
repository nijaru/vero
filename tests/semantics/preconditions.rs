use crate::{
    rejected_at,
    support::{Directory, expect, trap},
};
use std::process::Command;
use vero::check_source;

#[test]
fn native_assert_is_eager_shadowable_and_an_ordinary_function_value() {
    let directory = Directory::new();
    let source = directory.write(
        "main.vro",
        r#"
import std.core as core
fn condition(count:mut int)->bool {deref count=deref count+1;true}
fn cancelled(flag:bool)->int {assert({if flag{return 7};false});99}
fn main()->i64 {
    var count=0
    assert(condition(mut count))
    let check:fnptr(bool)->void=assert
    check(condition(mut count))
    core.assert(count==2)
    let _=print_int(count)
    let _=print_int(cancelled(true))
    {let assert:fnptr(bool)->void=core.assert;assert(true)}
    0
}
"#,
    );
    assert_eq!(vero::compile(&source).unwrap().source_count(), 5);
    let binary = directory.build_file(&source, "assert-call");
    expect(&Command::new(binary).output().unwrap(), 0, b"2\n7\n", b"");
    check_source("import std.core as core;fn assert(n:int)->int{n};fn main()->i64{core.assert(assert(7)==7);let assert:fnptr(bool)->void=core.assert;assert(true);0}").unwrap();
    rejected_at(
        "fn main()->i64{assert(1);0}",
        "T001",
        "expected",
        "assert(1)",
    );
}

#[test]
fn native_failed_assert_has_a_defined_trap_without_unwinding() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token {}
impl Drop for Token {fn drop(self:mut Token)->void {let _=print_int(91)}}
fn main()->i64 {
    let token=Token{}
    assert({let _=print_int(1);false})
    let _=print_int(2)
    0
}
"#,
        "assert-trap",
    );
    let stderr = trap::source_message(
        "<std/core.vro>",
        include_str!("../../std/core.vro"),
        "_trap()\n    }",
        "precondition failed",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        70,
        b"1\n",
        stderr.as_bytes(),
    );
}

#[test]
fn private_standard_trap_is_not_a_user_name_or_filename_privilege() {
    rejected_at(
        "fn main()->i64{_trap();0}",
        "N002",
        "unknown declaration",
        "_trap()",
    );
    rejected_at(
        "import std.core as core;fn main()->i64{core._trap();0}",
        "N002",
        "unknown declaration",
        "core._trap()",
    );
    let directory = Directory::new();
    directory.write("std/core.vro", "pub fn bad()->void{_trap()}");
    let main = directory.write(
        "main.vro",
        "import \"std/core.vro\" as core;fn main()->i64{core.bad();0}",
    );
    let error = vero::compile(&main)
        .err()
        .expect("a file named core.vro is not trusted");
    assert!(
        error.contains("N002") && error.contains("unknown declaration _trap"),
        "{error}"
    );
    check_source("fn _trap()->int{7};fn main()->i64{assert(_trap()==7);0}").unwrap();
}
