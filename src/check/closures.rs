//! Register literal templates and unnameable environments in lexical order.
//! The enclosing type pass closes capture layouts before bodies issue loans.
use super::{
    FunctionDefinition, Names, Scope,
    flow::{EnvironmentSite, Flow},
    headers,
};
use crate::{
    ir::{
        CheckedProgram, Param, Record, Ty,
        loans::Access,
        origins::{Origin, Owner},
        parameters::{Argument, Parameter, Parameters},
    },
    source::{Diagnostic, Result},
};
use std::collections::VecDeque;

pub(super) fn snapshot_origin(program: &CheckedProgram, ty: &Ty) -> Option<Origin> {
    match ty {
        Ty::ByteView(origin) | Ty::TextView(origin) => Some(*origin),
        Ty::Reference {
            origin,
            access: Access::Shared,
            referent,
        } if closed_capture_target(program, referent) => Some(*origin),
        ty if program.copyable(ty)
            && !program.needs_drop(ty)
            && !ty.has_parameters()
            && !super::callable::any_free_origin(ty, |origin| origin != Origin::Static) =>
        {
            Some(Origin::Static)
        }
        _ => None,
    }
}

pub(super) fn closed_capture_target(program: &CheckedProgram, ty: &Ty) -> bool {
    !program.contains_borrow(ty)
        && !ty.has_parameters()
        && !super::callable::any_free_origin(ty, |origin| origin != Origin::Static)
}

pub(super) fn resolve<'a>(
    program: &mut CheckedProgram,
    names: &mut Names<'_>,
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
            let syntax = &site.closure.function;
            let enclosing = &program.signatures[owner];
            let captures = &site.closure.captures;
            if !captures.is_empty()
                && (!enclosing.parameters.types.is_empty()
                    || enclosing
                        .parameters
                        .origins
                        .iter()
                        .any(|name| !name.is_empty()))
            {
                return Err(Diagnostic::new(
                    syntax.span,
                    "T010",
                    "capturing closures currently cannot fix enclosing type or origin binders",
                ));
            }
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
                    "closure literals currently require a written result type and no parameter defaults",
                ));
            }
            let id = definitions.len();
            let implementation = enclosing.implementation_scope();
            let (mut scope, parameters) = if captures.is_empty() {
                Scope::closure(id, owner, enclosing)?
            } else {
                // Do not turn creation-time origin binders into fresh
                // invocation arguments. This first route cannot mention
                // enclosing binders and needs no captured origin identity.
                Scope::function(id, &Default::default(), &[])?
            };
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
            if !captures.is_empty() {
                let record = program.records.len();
                let origins = captures.len();
                let fields = captures
                    .iter()
                    .rev()
                    .map(|capture| capture.initializer.span)
                    .collect();
                // A slot may carry a shared descriptor, even when acquired
                // by copying a value. An origin-free field fills its unused
                // argument with static; no runtime descriptor is fabricated.
                program.records.push(Record {
                    module,
                    name: format!("<closure {id}>"),
                    parameters: Parameters {
                        origins: (0..origins)
                            .map(|index| format!("$capture{index}"))
                            .collect(),
                        order: (0..origins).map(Parameter::Origin).collect(),
                        ..Default::default()
                    },
                    bounds: Default::default(),
                    type_requirements: vec![],
                    fields: vec![],
                    marker: false,
                    copy_marker: true,
                    destructor: None,
                    inhabited: true,
                    copyable: true,
                    needs_drop: false,
                    has_drop_hook: false,
                    contains_borrow: true,
                    must_use: false,
                });
                let signature = &mut program.signatures[id];
                let owner = Owner::Function(id);
                let index = signature.parameters.origins.len();
                let receiver = Origin::Parameter { owner, index };
                signature.parameters.origins.push(String::new());
                let arguments = (0..origins)
                    .map(|offset| {
                        let capture = Origin::Parameter {
                            owner,
                            index: index + 1 + offset,
                        };
                        signature.parameters.origins.push(String::new());
                        signature.bounds.require(capture, receiver);
                        Argument::Origin(capture)
                    })
                    .collect();
                signature.params.insert(
                    0,
                    Param {
                        name: "$environment".into(),
                        mutable: false,
                        ty: Ty::Reference {
                            origin: receiver,
                            access: Access::Shared,
                            referent: Box::new(Ty::Record(record, arguments)),
                        },
                        default: None,
                    },
                );
                names.register_environment_call(record, id, module);
                flow.environments
                    .insert(syntax.span, EnvironmentSite { record, fields });
            }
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
