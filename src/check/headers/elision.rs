//! Freeze omitted result origins from the expanded interface, before proving
//! output obligations. A returned reference borrows storage; a carried origin
//! does not silently select an unrelated input reference. Each future nested
//! callable signature must establish its own invocation/elision scope.
use super::super::{parameters::Scope, types::embedded_origins};
use crate::{
    ir::{
        Param, Ty,
        origins::{Bounds, Origin},
        parameters::{Argument, TypeRequirement},
    },
    source::{Diagnostic, Result},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Role {
    Reference,
    Carried,
}

pub(in crate::check) fn resolve(
    result: Ty,
    params: &[Param],
    input_bounds: &Bounds,
    scope: &mut Scope,
) -> Result<Ty> {
    if scope.output_origins.is_empty() {
        return Ok(result);
    }
    let mut incoming = BTreeSet::new();
    let mut outer = BTreeSet::new();
    let mut nonstatic_inputs = 0;
    let mut static_source = false;
    for param in params {
        let mut nonstatic_source = false;
        for origin in embedded_origins(&param.ty) {
            // These are frozen declared/input-WF assumptions, not obligations
            // introduced while expanding the output. Static equivalence affects
            // selection, not the declared identities of the input binders.
            if input_bounds.outlives(origin, Origin::Static) {
                static_source = true;
            } else {
                incoming.insert(origin);
                nonstatic_source = true;
            }
        }
        nonstatic_inputs += usize::from(nonstatic_source);
        if let Ty::Reference { origin, .. } = &param.ty
            && !input_bounds.outlives(*origin, Origin::Static)
        {
            outer.insert(*origin);
        }
    }

    // Alias expansion preserves shared variables: if one omitted argument is
    // both a reference origin and a carried argument, both defaults must agree.
    // Carried results may select an outer borrow only when it is the sole
    // input contributing nonstatic origins. That is stricter than reference elision.
    let mut roles = BTreeMap::new();
    let mut pending = std::iter::once(&result)
        .chain(&scope.type_arguments)
        .collect::<Vec<_>>();
    while let Some(ty) = pending.pop() {
        match ty {
            Ty::Reference { origin, .. } => {
                roles.entry(*origin).or_insert(Role::Reference);
            }
            Ty::ByteView(origin) | Ty::TextView(origin) => {
                roles.insert(*origin, Role::Carried);
            }
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                for argument in arguments {
                    if let Argument::Origin(origin) = argument {
                        roles.insert(*origin, Role::Carried);
                    }
                }
            }
            _ => {}
        }
        pending.extend(ty.terms());
    }

    let mut choices = BTreeMap::new();
    for (&origin, &span) in &scope.output_origins {
        let reference = matches!(roles.get(&origin), Some(Role::Reference));
        let candidates = if outer.len() == 1 && (reference || nonstatic_inputs == 1) {
            &outer
        } else {
            &incoming
        };
        if incoming.is_empty() && static_source {
            choices.insert(origin, Origin::Static);
            continue;
        }
        if candidates.len() != 1 {
            return Err(Diagnostic::new(
                span,
                "B003",
                if reference {
                    "cannot infer reference output origin; name its relationship to the inputs"
                } else {
                    "cannot infer borrowed-value output origin; name its relationship to the inputs"
                },
            ));
        }
        choices.insert(origin, *candidates.first().expect("one input origin"));
    }
    let replace = |origin| choices.get(&origin).copied().unwrap_or(origin);
    let mut requirements = Bounds::default();
    for (longer, shorter) in scope.requirements.iter() {
        requirements.require(replace(longer), replace(shorter));
    }
    scope.requirements = requirements;
    for required in &mut scope.type_requirements {
        *required = match required {
            TypeRequirement::Copy(ty) => TypeRequirement::Copy(ty.substitute(&replace)),
            TypeRequirement::Sized(ty) => TypeRequirement::Sized(ty.substitute(&replace)),
            TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                ty: ty.substitute(&replace),
                origin: replace(*origin),
            },
        };
    }
    for argument in &mut scope.type_arguments {
        *argument = argument.substitute(&replace);
    }
    for pending in &mut scope.pointer_wf {
        pending.substitute(&replace, &|ty| ty.substitute(&replace));
    }
    scope.alias_arguments = scope.alias_arguments.iter().copied().map(replace).collect();
    scope.output_origins.clear();
    Ok(result.substitute(&replace))
}
