//! Check each declaration once; interfaces select suppliers independently of
//! source order. Publication grounds all callee promises after checking.
use super::{
    FunctionDefinition, Names, authority,
    body::{FunctionChecker, Prepared},
};
use crate::{
    ir::{CheckedProgram, Function},
    source::Result,
};

pub(super) fn check(
    program: &CheckedProgram,
    names: &Names<'_>,
    definitions: &[FunctionDefinition<'_>],
) -> Result<Vec<Function>> {
    let drafts = definitions
        .iter()
        .enumerate()
        .map(|(id, definition)| {
            let syntax = definition.syntax;
            let prepared = Prepared::resolve(program, names, definition.module, id, syntax)?;
            let mut checker = FunctionChecker::new(program, id, prepared);
            let body = checker.block(&syntax.body, Some(&program.signatures[id].result))?;
            checker.finish(body, syntax.span)
        })
        .collect::<Result<Vec<_>>>()?;
    authority::publish(drafts)
}
