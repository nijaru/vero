use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const TOKEN: &str = "struct Token[origin a]{counter:mut[a] int};impl[origin a] Drop for Token[origin a]{fn drop(self:mut Token[origin a])->void{deref self.counter=deref self.counter+1}};";

#[test]
fn redundant_move_preserves_an_exclusively_borrowing_temporary_owner() {
    for acquisition in ["", "move ", "move move "] {
        let expression = format!("{acquisition}(Token{{counter:mut counter}},)");
        let source = format!(
            "{TOKEN}fn main()->Result[i64,IoError]{{var counter:int=0;{expression};print_int(counter)?;Ok(0)}}"
        );
        let program =
            check_source(&source).unwrap_or_else(|error| panic!("{acquisition}: {error:?}"));
        assert_eq!(
            program
                .warnings()
                .iter()
                .map(|warning| (warning.code, &source[warning.span.start..warning.span.end],))
                .collect::<Vec<_>>(),
            [("W001", expression.as_str())],
        );
    }
}

#[test]
fn native_wrappers_transfers_and_public_resource_outcomes_destroy_each_owner_once() {
    let source = include_str!("../fixtures/tuples/identity.vro");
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
