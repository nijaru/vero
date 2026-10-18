//! Compiler-known Drop headers own an exclusive descriptor to dying storage.
use crate::{
    ast,
    ir::{
        CheckedProgram, Ty,
        loans::Access,
        origins::{Bounds, Origin, Owner},
        parameters::{Argument, Parameters, Substitution, TypeRequirement},
    },
    source::{Diagnostic, Result, Span},
};

pub(super) fn bounds(
    program: &CheckedProgram,
    ty: &Ty,
    implementation: usize,
    parameters: &Parameters,
    declared: &Bounds,
    scope: &super::parameters::Scope,
    span: Span,
) -> Result<Bounds> {
    let arguments = match ty {
        Ty::Record(_, arguments) | Ty::Enum(_, arguments) => arguments,
        _ => unreachable!("checked nominal implementation"),
    };
    let expected = parameters
        .rigid_arguments(Owner::Implementation(implementation))
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    // Equality of the kind-tagged sets plus arity proves a bijection, not just
    // origin coverage: concrete, nested, repeated and unused binders all reject.
    if arguments.len() != parameters.order.len()
        || arguments
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            != expected
    {
        return Err(Diagnostic::new(
            span,
            "T001",
            "Drop must cover every nominal instantiation",
        ));
    }
    let mut declared = declared.clone();
    for (longer, shorter) in scope.requirements.iter() {
        declared.require(longer, shorter);
    }
    let required = requirements(
        program,
        ty,
        &declared,
        &scope.type_requirements,
        &scope.type_arguments,
        None,
        span,
    )?;
    if program.contains_borrow(ty) && !supported_dependencies(program, ty) {
        return Err(Diagnostic::new(
            span,
            "T010",
            "exclusive borrowed Drop through collection element paths is not supported yet",
        ));
    }
    Ok(required)
}

// Prove against the nominal declaration's namespace, never the Drop signature's
// inferred assumptions. This also checks erased alias requirements. The target's
// bijection makes the inverse renaming total for every implementation binder.
// Return the nominal origin closure in the target namespace for header checking;
// alias obligations are proved against it, never added to it.
fn requirements(
    program: &CheckedProgram,
    target: &Ty,
    bounds: &Bounds,
    typed: &[TypeRequirement],
    retained: &[Ty],
    receiver: Option<Origin>,
    span: Span,
) -> Result<Bounds> {
    let (owner, arguments) = match target {
        Ty::Record(id, arguments) => (Owner::Record(*id), arguments),
        Ty::Enum(id, arguments) => (Owner::Enum(*id), arguments),
        _ => unreachable!("nominal Drop target"),
    };
    let rigid = program.parameters(owner).rigid_arguments(owner);
    let origin = |origin| {
        arguments
            .iter()
            .zip(&rigid)
            .find_map(|(actual, nominal)| match (actual, nominal) {
                (Argument::Origin(actual), Argument::Origin(nominal)) if *actual == origin => {
                    Some(*nominal)
                }
                _ => None,
            })
            .unwrap_or(origin)
    };
    let ty = |ty: &Ty| {
        ty.substitute_parameters(&origin, &|parameter| {
            arguments
                .iter()
                .zip(&rigid)
                .find_map(|(actual, nominal)| match (actual, nominal) {
                    (Argument::Type(Ty::Parameter(actual)), Argument::Type(nominal))
                        if *actual == parameter =>
                    {
                        Some(nominal.clone())
                    }
                    _ => None,
                })
                .unwrap_or(Ty::Parameter(parameter))
        })
    };
    let nominal = ty(target);
    let mut allowed_bounds = Bounds::default();
    super::well_formed::requirements(program, &nominal, &mut allowed_bounds);
    let mut allowed_types = program.type_requirements(&nominal);
    if let Some(receiver) = receiver {
        // Whole typed access requires Self to remain valid for the hook's fresh
        // borrow. This is intrinsic to &mut Self, not an extra nominal bound.
        allowed_types.push(TypeRequirement::Outlives {
            ty: nominal.clone(),
            origin: receiver,
        });
        super::well_formed::requirements(
            program,
            &Ty::Reference {
                origin: receiver,
                access: Access::Exclusive,
                referent: Box::new(nominal),
            },
            &mut allowed_bounds,
        );
    }
    let allowed_types = super::parameters::expand_requirements(program, &allowed_types);
    // Expansion can expose reference-origin edges as well as unknown T facts.
    for required in &allowed_types {
        if let TypeRequirement::Outlives { ty, origin } = required {
            for nested in super::types::embedded_origins(ty) {
                allowed_bounds.require(nested, *origin);
            }
        }
    }
    let mut bounds = bounds.clone();
    for ty in retained {
        super::well_formed::requirements(program, ty, &mut bounds);
    }
    if bounds
        .iter()
        .any(|(longer, shorter)| !allowed_bounds.outlives(origin(longer), origin(shorter)))
    {
        return Err(Diagnostic::new(
            span,
            "T001",
            "Drop cannot add bounds to its nominal type",
        ));
    }
    // Alias templates can be expanded before nominal requirement closure.
    // Revisit retained erased terms' checked declarations, not source bodies.
    let mut typed = typed.to_vec();
    for ty in retained {
        typed.extend(program.type_requirements(ty));
    }
    let typed = typed
        .iter()
        .map(|required| match required {
            TypeRequirement::Copy(value) => TypeRequirement::Copy(ty(value)),
            TypeRequirement::Outlives {
                ty: value,
                origin: shorter,
            } => TypeRequirement::Outlives {
                ty: ty(value),
                origin: origin(*shorter),
            },
        })
        .collect::<Vec<_>>();
    let mut typed = super::parameters::expand_requirements(program, &typed);
    // Copy expansion proves aggregates through their stored children. Check the
    // enclosing Copy promise here, then prove every expanded leaf independently;
    // nominal parameter_copyable alone does not expand structural Copy bounds.
    typed.retain(|required| match required {
        TypeRequirement::Copy(_) if allowed_types.contains(required) => false,
        TypeRequirement::Copy(ty)
            if matches!(ty, Ty::Record(..) | Ty::Enum(..) | Ty::Result(..)) =>
        {
            super::parameters::known_copy(program, ty) == Some(false)
        }
        _ => true,
    });
    super::parameters::prove_requirements(program, &typed, &allowed_types, &allowed_bounds, span)?;
    // Substitution addresses separate type/origin indices, not mixed written slots.
    let substitution = Substitution::new(owner, program.parameters(owner), arguments);
    let mut required = Bounds::default();
    for (longer, shorter) in allowed_bounds.iter() {
        required.require(substitution.origin(longer), substitution.origin(shorter));
    }
    Ok(required)
}

// Shared dependency summaries may conservatively cover possible payloads and
// all collection elements. They grant no independent exclusive authority.
// Finite owned variants use the ordinary presence-qualified call protocol.
// Element multiplicity is still unsupported for exclusive cleanup. Header
// checking proves DATA and unsuspended authority for every active descriptor.
fn supported_dependencies(program: &CheckedProgram, ty: &Ty) -> bool {
    let mut pending = vec![];
    let mut element = false;
    for (path, leaf) in program.borrow_components(ty) {
        element |= path.contains(&crate::ir::borrowing::Component::Element);
        pending.push(leaf);
    }
    let mut visited = std::collections::BTreeSet::new();
    let mut exclusive = false;
    while let Some(leaf) = pending.pop() {
        exclusive |=
            leaf.borrow().expect("borrowed dependency").1 == crate::ir::loans::Access::Exclusive;
        if let Ty::Reference { referent, .. } = leaf {
            if let Some(owner) = super::methods::owner(&referent)
                && !visited.insert(owner)
            {
                continue;
            }
            for (path, leaf) in program.borrow_components(&referent) {
                element |= path.contains(&crate::ir::borrowing::Component::Element);
                pending.push(leaf);
            }
        }
    }
    !(exclusive && element)
}

pub(super) fn signature(
    program: &CheckedProgram,
    function: usize,
    syntax: &ast::Function,
    retained: &[Ty],
) -> Result<()> {
    let signature = &program.signatures[function];
    let target = program
        .implementation_target(function)
        .expect("Drop implementation");
    let inherited = program.implementations[signature.implementation.expect("Drop implementation")]
        .parameters
        .origins
        .len();
    if signature.parameters.origins.len() != inherited + 1
        || signature.params.len() != 1
        || signature.params[0].name != "self"
        || !matches!(
            &signature.params[0].ty,
            Ty::Reference {
                origin: Origin::Parameter { owner: Owner::Function(id), index },
                access: Access::Exclusive,
                referent,
            } if *id == function && *index == inherited && **referent == target
        )
        || signature.result != Ty::Unit
        || !syntax.parameters.is_empty()
        || !syntax.bounds.is_empty()
    {
        return Err(Diagnostic::new(
            syntax.span,
            "T001",
            "Drop requires drop(self: &mut Type) -> Unit without additional origins or bounds",
        ));
    }
    let Ty::Reference { origin, .. } = signature.params[0].ty else {
        unreachable!("checked Drop receiver");
    };
    requirements(
        program,
        &target,
        &signature.bounds,
        &signature.type_requirements,
        retained,
        Some(origin),
        syntax.span,
    )
    .map(|_| ())
}
