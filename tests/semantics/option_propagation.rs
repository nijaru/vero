use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn absence_targets_only_the_standard_option() {
    for source in [
        "type Maybe[T] = Option[T]\nfn f(x:Maybe[i64])->Maybe[bool]{let n=x?;Some(n == 7)}",
        "fn f[T](x:Option[T])->Option[(T, bool)]{Some((x?, true))}",
        "fn f(x:Option[never])->Option[i64]{Some(x?)}",
        "fn f(x:Result[i64,never])->Option[i64]{Some(x?)}",
        "fn f()->Option[u8]{Some(Some(7)?)}",
        "fn empty[T]()->Option[List[T]]{Some(List[T].new())}\nfn f()->Option[List[u8]]{Some(empty()?)}",
        "fn f(x:Option[void])->Option[void]{x?;Some(())}",
    ] {
        check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    for (source, code, message) in [
        (
            "fn f(x:Option[i64])->Result[i64,IoError]{Ok(x?)}",
            "T001",
            "enclosing Option",
        ),
        ("fn f()->i64{Some(7i64)?}", "T001", "enclosing Option"),
        (
            "enum Option[T]{None, Some(T)}\nfn f(x:Option[i64])->Option[i64]{Option.Some(x?)}",
            "T001",
            "standard Option",
        ),
        (
            "fn f(x:ref Option[Bytes])->Option[Bytes]{Some((deref x)?)}",
            "B001",
            "borrowed",
        ),
        (
            "fn f[origin a](x:mut[a] i64)->Option[mut[a] i64]{let held=Some(x)?;deref x=3;Some(held)}",
            "B001",
            "moved",
        ),
        (
            "fn f()->Option[ByteView[origin static]]{let backing=Bytes.new();Some(Some(backing.view())?)}",
            "B003",
            "",
        ),
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
}

#[test]
fn native_option_propagation_transfers_payloads_and_cleans_only_crossed_regions() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/option_propagation.vro"),
        "option-propagation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"20\n30\n31\n40\n50\n120\n130\n110\n1\n20\n30\n31\n130\n120\n110\n0\n60\n160\n",
        b"",
    );
}
