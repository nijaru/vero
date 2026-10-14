//! Declaration-compatible whole-family suppliers. Physical types never identify
//! formal type parameters or select one private body's source occurrence.
use crate::ir::{CheckedProgram, Passing, Ty, incoming::Incoming, parameters::TypeRequirement};
use std::collections::BTreeSet;

pub(super) fn suppliers(program: &CheckedProgram, function: usize, ty: &Ty) -> BTreeSet<Incoming> {
    let signature = &program.signatures[function];
    let copy = signature
        .type_requirements
        .contains(&TypeRequirement::Copy(ty.clone()));
    signature
        .params
        .iter()
        .enumerate()
        .flat_map(|(parameter, declaration)| {
            program.input_schema(parameter, Passing::Take, &declaration.ty)
        })
        .filter_map(|input| {
            (input.ty == *ty && (input.passing != Passing::Shared || copy)).then_some(input.source)
        })
        .collect()
}
