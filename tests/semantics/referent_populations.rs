use crate::support;
use std::process::Command;
use support::{Directory, expect};

// A packet owns its payload descriptor and borrows independently stored metadata.
// The metadata may itself retain a payload after an ordinary helper call.
const PACKETS: &str = r#"
pub enum Slot[origin d]{Empty,Full(mut[d] Bytes)}
pub struct Cell[origin d]{pub slot:Slot[origin d]}
pub struct Packet[origin p,origin d]{pub cell:mut[p] Cell[origin d],pub data:mut[d] Bytes}
pub fn forward[origin p,origin d](items:List[Packet[origin p,origin d]])->List[Packet[origin p,origin d]]{items}
pub fn identity[T](value:T)->T{value}
pub fn relay[origin p,origin d](items:List[Packet[origin p,origin d]])->List[Packet[origin p,origin d]]{identity(forward(items))}
"#;

#[test]
fn native_returned_populations_preserve_typed_pointees_through_helpers_and_loops() {
    let directory = Directory::new();
    directory.write("packets.vro", PACKETS);
    let binary = directory.build(
        include_str!("../fixtures/referent_populations/native_returned_populations_preserve_typed_pointees_through_helpers_and_loops.vro"),
        "returned-pointees",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nA\nB\nAC\nBD\n",
        b"",
    );
}

#[test]
fn returned_pointee_readiness_preserves_readonly_paths_and_outside_loans() {
    let setup = r#"
var a=Bytes.new();a.push(65).unwrap();var b=Bytes.new();b.push(66).unwrap()
var left=Cell{slot:Slot.Empty};var right=Cell{slot:Slot.Empty}
var items:List[Packet]=List[_].new()
items.try_push(Packet{cell:mut left,data:mut a}).unwrap()
items.try_push(Packet{cell:mut right,data:mut b}).unwrap()
var out=identity(relay(items))
"#;
    for (tail, code, conflicting_use) in [
        (
            "let shared=ref out;shared[0].data.push(9).unwrap();Ok(0)",
            "B004",
            "shared[0].data.push",
        ),
        (
            "let held=out[0].data.view();let _=out;print_view(held)?;Ok(0)",
            "B002",
            "out",
        ),
        (
            "a.push(67).unwrap();print_view(out[0].data.view())?;Ok(0)",
            "B002",
            "a.push",
        ),
        (
            "let held=out[0].data.view();var n=0;while n<2{out=relay(out);n=n+1};print_view(held)?;Ok(0)",
            "B002",
            "out",
        ),
    ] {
        let source = format!("{PACKETS}\nfn main()->Result[i64,IoError]{{{setup}{tail}}}");
        let error = vero::check_source(&source)
            .err()
            .expect("conflicting use admitted");
        assert_eq!(error.code, code, "{tail}: {error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{tail}: {error:?}"
        );
        assert!(
            error.span.start >= source.len() - tail.len() - 1,
            "must reject the conflicting tail, not helper checking: {error:?}"
        );
    }
}
