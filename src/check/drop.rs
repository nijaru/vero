//! Compiler-known Drop headers, checked like ordinary exclusive receiver calls.
use crate::{
    ast,
    ir::{
        CheckedProgram, Passing, Ty,
        origins::{Bounds, Origin, Owner},
    },
    source::{Diagnostic, Result, Span},
};

pub(super) fn bounds(
    program: &CheckedProgram,
    ty: &Ty,
    implementation: usize,
    parameters: usize,
    declared: &Bounds,
    span: Span,
) -> Result<Bounds> {
    let (owner, arguments, nominal) = match ty {
        Ty::Record(id, arguments) => (Owner::Record(*id), arguments, &program.records[*id].bounds),
        Ty::Enum(id, arguments) => (Owner::Enum(*id), arguments, &program.enums[*id].bounds),
        _ => unreachable!("checked nominal implementation"),
    };
    let indices = arguments
        .iter()
        .filter_map(|origin| match origin {
            Origin::Parameter {
                owner: Owner::Implementation(id),
                index,
            } if *id == implementation => Some(*index),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    if arguments.len() != parameters || indices.len() != parameters {
        return Err(Diagnostic::new(
            span,
            "T001",
            "Drop must cover every nominal instantiation",
        ));
    }
    let substitute = |origin| match origin {
        Origin::Parameter {
            owner: scope,
            index,
        } if scope == owner => arguments[index],
        other => other,
    };
    let mut required = Bounds::default();
    for (longer, shorter) in nominal.iter() {
        required.require(substitute(longer), substitute(shorter));
    }
    if declared
        .iter()
        .any(|(longer, shorter)| !required.outlives(longer, shorter))
    {
        return Err(Diagnostic::new(
            span,
            "T001",
            "Drop cannot add bounds to its nominal type",
        ));
    }
    if program.contains_borrow(ty) && !shared_fields(program, ty) {
        return Err(Diagnostic::new(
            span,
            "T010",
            "borrowed Drop requires record-field dependencies and transitively shared descriptors; conditional or exclusive borrowed cleanup is not supported yet",
        ));
    }
    Ok(required)
}

// The existing cleanup header machinery can read shared dependencies without
// proving active payloads, element counts, or exclusive referent authority.
// References may expose further descriptors: checking just their outer access
// would admit a hidden exclusive dependency into the implicit call.
fn shared_fields(program: &CheckedProgram, ty: &Ty) -> bool {
    if !matches!(ty, Ty::Record(..)) {
        return false;
    }
    let mut pending = vec![];
    for (path, leaf) in program.borrow_components(ty) {
        if path
            .iter()
            .any(|part| !matches!(part, crate::ir::borrowing::Component::Field(_)))
        {
            return false;
        }
        pending.push(leaf);
    }
    let mut visited = std::collections::BTreeSet::new();
    while let Some(leaf) = pending.pop() {
        if leaf.borrow().expect("borrowed dependency").1 != crate::ir::loans::Access::Shared {
            return false;
        }
        if let Ty::Reference { referent, .. } = leaf {
            if let Some(owner) = super::methods::owner(&referent)
                && !visited.insert(owner)
            {
                continue;
            }
            pending.extend(
                program
                    .borrow_components(&referent)
                    .into_iter()
                    .map(|(_, leaf)| leaf),
            );
        }
    }
    true
}

pub(super) fn signature(
    program: &CheckedProgram,
    function: usize,
    syntax: &ast::Function,
) -> Result<()> {
    let signature = &program.signatures[function];
    let target = program
        .implementation_target(function)
        .expect("Drop implementation");
    if signature.params.len() != 1
        || signature.params[0].name != "self"
        || signature.params[0].passing != Passing::Exclusive
        || signature.params[0].ty != target
        || signature.result != Ty::Unit
        || !syntax.origins.is_empty()
        || !syntax.bounds.is_empty()
    {
        return Err(Diagnostic::new(
            syntax.span,
            "T001",
            "Drop requires drop(mut self: Type) -> Unit without additional origins or bounds",
        ));
    }
    Ok(())
}
