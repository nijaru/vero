use crate::support;
use crate::support::trap;
use std::{fs, process::Command};
use support::{Directory, expect};

#[test]
fn native_traps_keep_the_operation_site_across_operands_and_imported_calls() {
    let directory = Directory::new();
    let math = directory.write(
        "math.vro",
        "pub fn add(left:i64,right:i64)->i64{\n    left+right\n}\n",
    );
    let text = r#"import std.process
import "math.vro" as math
fn number(mark:i64,value:i64)->i64{let _=print_i64(mark);value}
fn main()->Result[i64,IoError]{
    let mode=process.args().get(0).ok_or(IoError.Argument)?.len()
    if mode==1{let _=math.add(number(1,9223372036854775807),number(2,1))}
    else{let _=number(1,9223372036854775807)+number(2,1)}
    Ok(0)
}
"#;
    let binary = directory.build(text, "site");
    let source = binary.with_extension("vro");
    let message = "integer arithmetic overflow or zero divisor";
    let expected = [
        trap::message(&math, "left+right", message),
        trap::message(
            &source,
            "number(1,9223372036854775807)+number(2,1)",
            message,
        ),
    ];
    // Locations are static checked-source metadata, not runtime file lookups.
    fs::remove_file(math).unwrap();
    fs::remove_file(source).unwrap();
    for (argument, stderr) in ["A", "AA"].into_iter().zip(expected) {
        expect(
            &Command::new(&binary).arg(argument).output().unwrap(),
            70,
            b"1\n2\n",
            stderr.as_bytes(),
        );
    }
}
