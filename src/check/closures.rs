//! Discover empty environments during lexical resolution. Each literal gets a
//! checked function template in its defining file, but no source declaration.
use super::{FunctionDefinition, Names, Scope, flow::Flow, headers};
use crate::{
    ir::{CheckedProgram, origins::Owner, parameters::Parameters},
    source::{Diagnostic, Result},
};
use std::collections::VecDeque;

pub(super) fn resolve<'a>(
    program: &mut CheckedProgram,
    names: &Names<'_>,
    definitions: &mut Vec<FunctionDefinition<'a>>,
) -> Result<Vec<Flow>> {
    let mut pending = VecDeque::new();
    let named = definitions.len();
    let mut flows = Vec::with_capacity(named);
    while flows.len() < definitions.len() {
        let owner = flows.len();
        let definition = &definitions[owner];
        let module = definition.module;
        let (mut flow, sites) = if owner < named {
            Flow::with_closures(definition.syntax)?
        } else {
            pending.pop_front().expect("resolved literal scope")
        };
        let enclosing = &program.signatures[owner];
        let closed = enclosing.implementation.is_none()
            && enclosing.parameters.types.is_empty()
            && enclosing.parameters.origins.is_empty();
        for site in sites {
            let syntax = site.syntax;
            if !closed {
                return Err(Diagnostic::new(
                    syntax.span,
                    "T010",
                    "fn[] currently requires a non-generic free function with no origin parameters",
                ));
            }
            if syntax.result.is_none() || syntax.params.iter().any(|p| p.default.is_some()) {
                return Err(Diagnostic::new(
                    syntax.span,
                    "T010",
                    "fn[] currently requires a written result type and no parameter defaults",
                ));
            }
            let id = definitions.len();
            let (scope, parameters) =
                Scope::function(id, &Parameters::default(), &syntax.parameters)?;
            headers::check_header(
                program,
                names,
                module,
                &syntax.header,
                None,
                Owner::Function(id),
                scope,
                parameters,
            )?;
            definitions.push(FunctionDefinition {
                module,
                syntax,
                implementation: None,
            });
            flow.closures.insert(syntax.span, id);
            pending.push_back((site.flow, site.sites));
        }
        flows.push(flow);
    }
    Ok(flows)
}
