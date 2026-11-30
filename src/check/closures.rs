//! Discover empty environments during lexical resolution. Each literal gets a
//! checked function template in its defining file, but no source declaration.
use super::{FunctionDefinition, Names, Scope, flow::Flow, headers};
use crate::{
    ir::{CheckedProgram, origins::Owner},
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
        for site in sites {
            let syntax = site.syntax;
            let enclosing = &program.signatures[owner];
            if !enclosing.parameters.associated.is_empty() {
                return Err(Diagnostic::new(
                    syntax.span,
                    "T010",
                    "fn[] currently requires an enclosing signature without projected bound types",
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
            let implementation = enclosing.implementation_scope();
            let (mut scope, parameters) = Scope::closure(id, owner, enclosing)?;
            if let Some(implementation) = implementation {
                scope.implementation_types(program, implementation);
            }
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
            program.signatures[id].lexical_implementation = implementation;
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
