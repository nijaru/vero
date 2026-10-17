//! Compiler-known Drop headers own an exclusive descriptor to dying storage.
use crate::{
    ast,
    ir::{
        CheckedProgram, Ty,
        loans::Access,
        origins::{Bounds, Origin, Owner},
    },
    source::{Diagnostic, Result, Span},
};

pub(super) fn bounds(
    program: &CheckedProgram,
    ty: &Ty,
    implementation: usize,
    parameters: usize,
    origin_parameters: usize,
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
        .filter_map(|argument| match argument {
            crate::ir::parameters::Argument::Origin(Origin::Parameter {
                owner: Owner::Implementation(id),
                index,
            }) if *id == implementation => Some(*index),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    if arguments.len() != parameters || indices.len() != origin_parameters {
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
        } if scope == owner => {
            let crate::ir::parameters::Argument::Origin(origin) = arguments[index] else {
                unreachable!("origin-only Drop target");
            };
            origin
        }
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
    if program.contains_borrow(ty) && !supported_dependencies(program, ty) {
        return Err(Diagnostic::new(
            span,
            "T010",
            "exclusive borrowed Drop through collection element paths is not supported yet",
        ));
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
    Ok(())
}
