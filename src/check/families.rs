//! Declaration-compatible whole-family suppliers. Physical types never identify
//! formal type parameters or select one private body's source occurrence.
use super::authority::proof::{Fact, Proof};
use crate::ir::{
    CheckedProgram, Passing, Ty,
    borrowing::{Borrowing, Component, Exposure, Family},
    incoming::Incoming,
    parameters::TypeParameter,
};
use std::collections::BTreeSet;

pub(super) fn suppliers(program: &CheckedProgram, function: usize, ty: &Ty) -> BTreeSet<Incoming> {
    let signature = &program.signatures[function];
    let copy = program.copyable(ty);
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

pub(super) fn graph_ownership(
    program: &CheckedProgram,
    function: usize,
    expected: TypeParameter,
    graph: &Borrowing,
    path: &[Component],
) -> Proof {
    if let Some(calls) = graph.vacancy(path) {
        return calls.iter().fold(Proof::yes(), |proof, call| {
            proof.and(&Proof::fact(Fact::Family(call.clone())))
        });
    }
    graph.family(path).map_or_else(Proof::no, |family| {
        ownership(program, function, expected, family)
    })
}

// Whole-value transport preserves the opaque graph's capabilities. This proves
// its provenance and exposure, not permission to project T or ignore real storage
// loans. Concrete invocation envelopes and destruction storage are checked apart.
pub(super) fn ownership(
    program: &CheckedProgram,
    function: usize,
    expected: TypeParameter,
    family: &Family,
) -> Proof {
    let ty = Ty::Parameter(expected);
    if family.parameter != expected
        || family.alternatives.is_empty()
        || (family.exposure != Exposure::Full && !program.copyable(&ty))
    {
        return Proof::no();
    }
    let suppliers = suppliers(program, function, &ty);
    if family
        .alternatives
        .iter()
        .any(|alternative| !suppliers.contains(&alternative.source))
    {
        return Proof::no();
    }
    family
        .alternatives
        .iter()
        .fold(Proof::yes(), |proof, alternative| {
            alternative.calls.iter().fold(proof, |proof, call| {
                proof.and(&Proof::fact(Fact::Family(call.clone())))
            })
        })
}
