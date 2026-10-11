//! Elaborate each declaration once, then check callees before their callers.
//! Routing proposals come from checked templates; authority publication remains
//! the sole gate for their guarantees. Cycles never assume an unproved route.
use super::{
    FunctionDefinition, Names, authority,
    body::{FunctionChecker, Prepared},
};
use crate::{
    ir::{CheckedProgram, Function},
    source::Result,
};
use std::collections::BTreeMap;

pub(super) fn check(
    program: &CheckedProgram,
    names: &Names<'_>,
    definitions: &[FunctionDefinition<'_>],
) -> Result<Vec<Function>> {
    let mut prepared = definitions
        .iter()
        .enumerate()
        .map(|(id, definition)| {
            Prepared::resolve(program, names, definition.module, id, definition.syntax).map(Some)
        })
        .collect::<Result<Vec<_>>>()?;
    let dependencies = prepared
        .iter()
        .map(|body| {
            body.as_ref()
                .expect("prepared declaration")
                .dependencies()
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let order = dependency_order(&dependencies);
    let mut routes = BTreeMap::new();
    let mut drafts = std::iter::repeat_with(|| None)
        .take(definitions.len())
        .collect::<Vec<_>>();
    for id in order {
        let syntax = definitions[id].syntax;
        let mut checker = FunctionChecker::new(
            program,
            &routes,
            id,
            prepared[id].take().expect("declaration checked once"),
        );
        let body = checker.block(&syntax.body, Some(&program.signatures[id].result))?;
        let draft = checker.finish(body, syntax.span)?;
        routes.insert(id, draft.family_routes());
        drafts[id] = Some(draft);
    }
    authority::publish(
        drafts
            .into_iter()
            .map(|draft| draft.expect("every declaration independently checked"))
            .collect(),
    )
}

fn dependency_order(dependencies: &[Vec<usize>]) -> Vec<usize> {
    let mut visited = vec![false; dependencies.len()];
    let mut order = Vec::with_capacity(dependencies.len());
    // Iterative postorder keeps declaration-chain depth off the host stack.
    // Mark on entry: an SCC edge cannot certify a route for its own cycle.
    for root in 0..dependencies.len() {
        let mut pending = vec![(root, false)];
        while let Some((id, exiting)) = pending.pop() {
            if exiting {
                order.push(id);
            } else if !visited[id] {
                visited[id] = true;
                pending.push((id, true));
                pending.extend(dependencies[id].iter().rev().map(|callee| (*callee, false)));
            }
        }
    }
    order
}
