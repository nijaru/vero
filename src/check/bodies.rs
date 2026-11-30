//! Check each declaration once; interfaces select suppliers independently of
//! source order. Publication grounds all callee promises after checking.
use super::{
    FunctionDefinition, Names, authority,
    body::{FunctionChecker, Prepared},
};
use crate::{
    ir::{CheckedProgram, Function},
    source::{Diagnostic, Result},
};

pub(super) fn check(
    program: &CheckedProgram,
    names: &Names<'_>,
    definitions: &[FunctionDefinition<'_>],
) -> Result<(Vec<Function>, Vec<Diagnostic>)> {
    let suppliers = super::families::Suppliers::new(program);
    let mut warnings = Vec::new();
    let drafts = definitions
        .iter()
        .enumerate()
        .map(|(id, definition)| {
            let syntax = definition.syntax;
            let prepared = Prepared::resolve(program, names, definition.module, id, syntax)?;
            let mut checker = FunctionChecker::new(&suppliers, &mut warnings, id, prepared);
            let body = if let Some(&method) = program.traits.bound_relays.get(&id) {
                checker.check_bound_relay(&syntax.body, method)?
            } else {
                checker.block(&syntax.body, Some(&program.signatures[id].result))?
            };
            checker.finish(body, syntax.span)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((authority::publish(drafts)?, warnings))
}
