//! Admission for the current closed, borrow-free indirect-call boundary.
//! Callable contracts are type dependencies, not stored runtime borrowing.
use crate::{
    ir::{CheckedProgram, Ty, origins::Origin, parameters::Argument},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

pub(super) fn validate(
    program: &CheckedProgram,
    root: &Ty,
    span: Span,
    complete: bool,
) -> Result<()> {
    if !contains_pointer(program, root) {
        return Ok(());
    }
    let mut pending = vec![(root.clone(), false)];
    let mut seen = BTreeSet::new();
    while let Some((ty, interface)) = pending.pop() {
        if !seen.insert((ty.clone(), interface)) {
            continue;
        }
        if interface
            && (ty.has_parameters()
                || complete && ty.has_variables()
                || !ty.has_variables() && program.contains_borrow(&ty))
        {
            return Err(unsupported(span));
        }
        match &ty {
            Ty::FunctionPointer(contract) => {
                pending.extend(contract.params.iter().cloned().map(|ty| (ty, true)));
                pending.push((contract.result.clone(), true));
            }
            Ty::Record(id, arguments) | Ty::Enum(id, arguments) => {
                if interface && arguments.iter().any(|argument| matches!(argument, Argument::Origin(origin) if *origin != Origin::Static)) {
                    return Err(unsupported(span));
                }
                pending.extend(ty.terms().cloned().map(|ty| (ty, interface)));
                if matches!(ty, Ty::Record(..))
                    && program.records[*id]
                        .fields
                        .iter()
                        .any(|field| contains_pointer(program, &field.ty))
                {
                    pending.extend(
                        (0..program.records[*id].fields.len())
                            .map(|field| (program.field_type(&ty, field), interface)),
                    );
                } else if matches!(ty, Ty::Enum(..))
                    && program.enums[*id].variants.iter().any(|(_, payload)| {
                        payload
                            .as_ref()
                            .is_some_and(|ty| contains_pointer(program, ty))
                    })
                {
                    pending.extend(
                        (0..program.enums[*id].variants.len())
                            .filter_map(|variant| program.variant_type(&ty, variant))
                            .map(|ty| (ty, interface)),
                    );
                }
            }
            _ => pending.extend(ty.terms().cloned().map(|ty| (ty, interface))),
        }
        if seen.len() > super::aliases::MAX_EXPANDED_NODES {
            return Err(super::aliases::size_limit(span));
        }
    }
    Ok(())
}

// Discover contracts through declaration syntax, without expanding recursive
// generic applications that contain no callable contract of their own.
fn contains_pointer(program: &CheckedProgram, root: &Ty) -> bool {
    let mut pending = vec![root];
    let mut nominal = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        if matches!(ty, Ty::FunctionPointer(..)) {
            return true;
        }
        pending.extend(ty.terms());
        match ty {
            Ty::Record(id, _) if nominal.insert((true, *id)) => {
                pending.extend(program.records[*id].fields.iter().map(|field| &field.ty))
            }
            Ty::Enum(id, _) if nominal.insert((false, *id)) => pending.extend(
                program.enums[*id]
                    .variants
                    .iter()
                    .filter_map(|(_, payload)| payload.as_ref()),
            ),
            _ => {}
        }
    }
    false
}

fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T010",
        "function-pointer invocation currently requires closed, borrow-free parameter and result contracts; reference-bearing and generic producer contracts are not supported yet",
    )
}
