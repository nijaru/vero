//! Register literal templates and unnameable environments in lexical order.
//! The enclosing type pass closes capture layouts before bodies issue loans.
use super::{
    FunctionDefinition, Names, Scope,
    flow::{EnvironmentSite, Flow},
    headers,
};
use crate::{
    ast::CaptureMode,
    ir::{
        CheckedProgram, Param, Record, Ty,
        loans::Access,
        origins::{Origin, Owner},
        parameters::{Argument, Parameter, Parameters, TypeParameter},
    },
    source::{Diagnostic, Result},
};
use std::collections::VecDeque;

pub(super) fn capture_origin(
    program: &CheckedProgram,
    mode: CaptureMode,
    ty: &Ty,
) -> Option<Origin> {
    match (mode, ty) {
        (_, Ty::Never) => Some(Origin::Static),
        (CaptureMode::Snapshot, ty) => snapshot_origin(program, ty),
        (CaptureMode::State, ty) if ty.array_scalar() => Some(Origin::Static),
        (
            CaptureMode::Shared,
            Ty::Reference {
                origin,
                access: Access::Shared,
                referent,
            },
        ) if closed_capture_target(program, referent) => Some(*origin),
        (
            CaptureMode::Exclusive,
            Ty::Reference {
                origin,
                access: Access::Exclusive,
                referent,
            },
        ) if referent.array_scalar() => Some(*origin),
        _ => None,
    }
}

fn snapshot_origin(program: &CheckedProgram, ty: &Ty) -> Option<Origin> {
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

fn closed_capture_target(program: &CheckedProgram, ty: &Ty) -> bool {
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
            // Hidden signature projections transfer as fixed lexical arguments,
            // separate from equations introduced while checking the literal body.
            if syntax.result.is_none() || syntax.params.iter().any(|p| p.default.is_some()) {
                return Err(Diagnostic::new(
                    syntax.span,
                    "T010",
                    "closure literals currently require a written result type and no parameter defaults",
                ));
            }
            let id = definitions.len();
            let mut lexical_projections = enclosing.parameters.associated.clone();
            if let Some(parent) = program.traits.lexical_projections.get(&owner) {
                lexical_projections.extend(parent.iter().cloned());
            }
            if !lexical_projections.is_empty() {
                program
                    .traits
                    .lexical_projections
                    .insert(id, lexical_projections);
            }
            let implementation = enclosing.implementation_scope();
            let lexical_types = enclosing.parameters.types.len();
            let lexical_origins = enclosing.parameters.origins.len();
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
            if !captures.is_empty() {
                let record = program.records.len();
                let origins = lexical_origins + captures.len();
                let affine = captures
                    .iter()
                    .any(|capture| capture.mode == CaptureMode::Exclusive);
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
                        types: (0..lexical_types)
                            .map(|index| format!("$lexical{index}"))
                            .collect(),
                        origins: (0..origins)
                            .map(|index| format!("$capture{index}"))
                            .collect(),
                        order: (0..lexical_types)
                            .map(Parameter::Type)
                            .chain((0..origins).map(Parameter::Origin))
                            .collect(),
                        ..Default::default()
                    },
                    bounds: Default::default(),
                    type_requirements: vec![],
                    fields: vec![],
                    marker: false,
                    copy_marker: !affine,
                    destructor: None,
                    inhabited: true,
                    copyable: !affine,
                    needs_drop: false,
                    has_drop_hook: false,
                    contains_borrow: true,
                    must_use: false,
                });
                let signature = &mut program.signatures[id];
                let method_owner = Owner::Function(id);
                let index = signature.parameters.origins.len();
                let receiver = Origin::Parameter {
                    owner: method_owner,
                    index,
                };
                signature.parameters.origins.push(String::new());
                let mut arguments = lexical_arguments(id, lexical_types, lexical_origins);
                arguments.extend((0..captures.len()).map(|offset| {
                    let capture = Origin::Parameter {
                        owner: method_owner,
                        index: index + 1 + offset,
                    };
                    signature.parameters.origins.push(String::new());
                    // The stored field outlives a borrow of the environment,
                    // even when its full formation premise contains rigid types.
                    signature.bounds.require(capture, receiver);
                    Argument::Origin(capture)
                }));
                let environment = Ty::Record(record, arguments);
                // The synthetic receiver obeys ordinary reference formation,
                // including phantom lexical type/origin slots.
                let mut formation = Scope::body(id, &signature.parameters.origins);
                formation.require_type_outlives(&environment, receiver);
                for (longer, shorter) in formation.requirements.iter() {
                    signature.bounds.require(longer, shorter);
                }
                signature
                    .type_requirements
                    .extend(formation.type_requirements);
                signature.params.insert(
                    0,
                    Param {
                        name: "$environment".into(),
                        mutable: false,
                        ty: Ty::Reference {
                            origin: receiver,
                            access: if site.flow.capture_writes {
                                Access::Exclusive
                            } else {
                                Access::Shared
                            },
                            referent: Box::new(environment),
                        },
                        default: None,
                    },
                );
                names.register_environment_call(record, id, module);
                flow.environments.insert(
                    syntax.span,
                    EnvironmentSite {
                        record,
                        lexical: lexical_arguments(owner, lexical_types, lexical_origins),
                        origin_prefix: lexical_origins,
                        fields,
                    },
                );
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

// Fixed lexical arguments are part of the environment's checked identity.
// Invocation only opens the remaining written/implicit input origins.
fn lexical_arguments(function: usize, types: usize, origins: usize) -> Vec<Argument> {
    let owner = Owner::Function(function);
    (0..types)
        .map(|index| Argument::Type(Ty::Parameter(TypeParameter { owner, index })))
        .chain((0..origins).map(|index| Argument::Origin(Origin::Parameter { owner, index })))
        .collect()
}
