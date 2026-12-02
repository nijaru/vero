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
    program: &mut CheckedProgram,
    names: &Names<'_>,
    definitions: &[FunctionDefinition<'_>],
    mut flows: Vec<Flow>,
) -> Result<(Vec<Function>, Vec<Diagnostic>)> {
    // Close lexical environment shapes before loan checking. Only enclosing
    // declarations need early preparation; consume their facts in the
    // ordinary checking pass rather than re-elaborating their source.
    let mut enclosing = std::collections::BTreeMap::new();
    for (id, (definition, flow)) in definitions.iter().zip(&mut flows).enumerate() {
        if !flow.environments.is_empty() {
            let prepared = Prepared::with_flow(
                program,
                names,
                definition.module,
                id,
                definition.syntax,
                std::mem::take(flow),
            )?;
            prepared.close_environments(program);
            enclosing.insert(id, prepared);
        }
    }
    let suppliers = super::families::Suppliers::new(program);
    let mut warnings = Vec::new();
    let drafts = definitions
        .iter()
        .zip(flows)
        .enumerate()
        .map(|(id, (definition, flow))| {
            let syntax = definition.syntax;
            let prepared = match enclosing.remove(&id) {
                Some(prepared) => prepared,
                None => Prepared::with_flow(program, names, definition.module, id, syntax, flow)?,
            };
            let mut checker = FunctionChecker::new(&suppliers, &mut warnings, id, prepared);
            let body = if let Some(&relay) = program.traits.bound_relays.get(&id)
                && relay.kind == crate::ir::traits::RelayKind::Consume
            {
                checker.check_consuming_relay(&syntax.body, relay)?
            } else {
                checker.block(&syntax.body, Some(&program.signatures[id].result))?
            };
            checker.finish(body, syntax.span)
        })
        .collect::<Result<Vec<_>>>()?;
    let continuing_families = program
        .signatures
        .iter()
        .map(|signature| super::families::continuing_population(program, signature))
        .collect::<Vec<_>>();
    Ok((authority::publish(drafts, &continuing_families)?, warnings))
}
