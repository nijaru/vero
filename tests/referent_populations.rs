mod support;
use std::process::Command;
use support::{Directory, expect};

// A packet owns its payload descriptor and borrows independently stored metadata.
// The metadata may itself retain a payload after an ordinary helper call.
const PACKETS: &str = r#"
pub enum Slot['d]{Empty,Full(&'d mut Bytes)}
pub struct Cell['d]{pub slot:Slot['d]}
pub struct Packet['p,'d]{pub cell:&'p mut Cell['d],pub data:&'d mut Bytes}
pub fn forward['p,'d](items:List[Packet['p,'d]])->List[Packet['p,'d]]{items}
pub fn identity[T](value:T)->T{value}
pub fn relay['p,'d](items:List[Packet['p,'d]])->List[Packet['p,'d]]{identity(forward(items))}
"#;

#[test]
fn native_returned_populations_preserve_typed_pointees_through_helpers_and_loops() {
    let directory = Directory::new();
    directory.write("packets.vro", PACKETS);
    let binary = directory.build(
        r#"
import "packets.vro"
fn main()->Result[I64,IoError]{
 var a=bytes();a.push(65)
 var b=bytes();b.push(66)
 {
  var left=packets.Cell{slot:packets.Slot.Empty}
  var right=packets.Cell{slot:packets.Slot.Empty}
  {
   var items:List[packets.Packet]=list()
   items.push(packets.Packet{cell:&mut left,data:&mut a})
   items.push(packets.Packet{cell:&mut right,data:&mut b})
   var forwarded=packets.identity(packets.relay(items))
   var n=0
   while n<2{
    forwarded=packets.relay(forwarded)
    print_view(forwarded.at(0).data.view())?;print_view(b"\n")?
    n=n+1
   }
   print_view(forwarded.at(1).data.view())?;print_view(b"\n")?
  }
 }
 a.push(67);b.push(68)
 print_view(a.view())?;print_view(b"\n")?
 print_view(b.view())?;print_view(b"\n")?
 Ok(0)
}
"#,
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
var a=bytes();a.push(65);var b=bytes();b.push(66)
var left=Cell{slot:Slot.Empty};var right=Cell{slot:Slot.Empty}
var items:List[Packet]=list()
items.push(Packet{cell:&mut left,data:&mut a})
items.push(Packet{cell:&mut right,data:&mut b})
var out=identity(relay(items))
"#;
    for (tail, code, conflicting_use) in [
        (
            "out.at(0).data.push(9);Ok(0)",
            "B004",
            "out.at(0).data.push(9)",
        ),
        (
            "let held=out.at(0).data.view();let _=out;print_view(held)?;Ok(0)",
            "B002",
            "out",
        ),
        (
            "a.push(67);print_view(out.at(0).data.view())?;Ok(0)",
            "B002",
            "a.push(67)",
        ),
        (
            "let held=out.at(0).data.view();var n=0;while n<2{out=relay(out);n=n+1};print_view(held)?;Ok(0)",
            "B002",
            "out",
        ),
    ] {
        let source = format!("{PACKETS}\nfn main()->Result[I64,IoError]{{{setup}{tail}}}");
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
