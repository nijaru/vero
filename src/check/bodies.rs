//! Check each declaration once; interfaces select suppliers independently of
//! source order. Publication grounds all callee promises after checking.
use super::{
    FunctionDefinition, Names, authority,
    body::{FunctionChecker, Prepared},
    flow::Flow,
};
use crate::{
    ir::{CheckedProgram, Function},
    source::{Diagnostic, Result},
};

pub(super) fn check(
    program: &CheckedProgram,
    names: &Names<'_>,
    definitions: &[FunctionDefinition<'_>],
    flows: Vec<Flow>,
) -> Result<(Vec<Function>, Vec<Diagnostic>)> {
    let suppliers = super::families::Suppliers::new(program);
    let mut warnings = Vec::new();
    let drafts = definitions
        .iter()
        .zip(flows)
        .enumerate()
        .map(|(id, (definition, flow))| {
            let syntax = definition.syntax;
            let prepared =
                Prepared::with_flow(program, names, definition.module, id, syntax, flow)?;
            let mut checker = FunctionChecker::new(&suppliers, &mut warnings, id, prepared);
            let body = if let Some(&relay) = program.traits.bound_relays.get(&id) {
                checker.check_bound_relay(&syntax.body, relay)?
            } else {
                checker.block(&syntax.body, Some(&program.signatures[id].result))?
            };
            checker.finish(body, syntax.span)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((authority::publish(drafts)?, warnings))
}
