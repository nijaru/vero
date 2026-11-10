use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const TOKEN: &str = "struct Token['a]{counter:&'a mut int};impl['a] Drop for Token['a]{fn drop(self:&mut Token['a])->Unit{*self.counter=*self.counter+1}};";

#[test]
fn redundant_move_preserves_an_exclusively_borrowing_temporary_owner() {
    for acquisition in ["", "move ", "move move "] {
        let source = format!(
            "{TOKEN}fn main()->Result[I64,IoError]{{var counter:int=0;{acquisition}(Token{{counter:&mut counter}},);print_int(counter)?;Ok(0)}}"
        );
        let program =
            check_source(&source).unwrap_or_else(|error| panic!("{acquisition}: {error:?}"));
        assert!(
            program
                .warnings()
                .iter()
                .any(|warning| warning.code == "W001")
        );
    }
}

#[test]
fn native_wrappers_transfers_and_public_resource_outcomes_destroy_each_owner_once() {
    let source = include_str!("../fixtures/tuples/identity.vro");
    check_source(source).unwrap();
    let directory = Directory::new();
    let binary = directory.build(source, "temporary-identity");
    let expected = (1..=17)
        .chain(1..=17)
        .map(|n| format!("{n}\n"))
        .collect::<String>();
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
}
