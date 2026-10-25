//! Declaration-compatible whole-family suppliers. Physical types never identify
//! formal type parameters or select one private body's source occurrence.
#[cfg(test)]
mod tests;

use super::authority::proof::{Fact, Proof};
use crate::ir::{
    CheckedProgram, Passing, Ty,
    borrowing::{Borrowing, Component, Exposure, Family},
    incoming::Incoming,
    origins::Owner,
    parameters::TypeParameter,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

struct Declaration {
    copyable: bool,
    sources: BTreeSet<Incoming>,
}

// Lives only through body checking, after headers and nominal properties freeze.
// Build each queried declaration once, not once per family leaf. Laziness avoids
// expanding unrelated descriptor schemas just because a function is generic.
pub(super) struct Suppliers<'a> {
    pub program: &'a CheckedProgram,
    functions: Vec<OnceLock<BTreeMap<TypeParameter, Declaration>>>,
}

impl<'a> Suppliers<'a> {
    pub fn new(program: &'a CheckedProgram) -> Self {
        Self {
            program,
            functions: (0..program.signatures.len())
                .map(|_| OnceLock::new())
                .collect(),
        }
    }

    fn declaration(&self, function: usize, parameter: TypeParameter) -> Option<&Declaration> {
        let declarations = self.functions[function].get_or_init(|| {
            let signature = &self.program.signatures[function];
            let mut declarations = signature
                .parameters
                .types
                .iter()
                .enumerate()
                .map(|(index, _)| {
                    let parameter = TypeParameter {
                        owner: Owner::Function(function),
                        index,
                    };
                    (
                        parameter,
                        Declaration {
                            copyable: self.program.copyable(&Ty::Parameter(parameter)),
                            sources: BTreeSet::new(),
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>();
            for (id, parameter) in signature.params.iter().enumerate() {
                for input in self.program.input_schema(id, Passing::Take, &parameter.ty) {
                    if let Ty::Parameter(parameter) = input.ty {
                        let declaration = declarations
                            .get_mut(&parameter)
                            .expect("declared function type parameter");
                        if input.passing != Passing::Shared || declaration.copyable {
                            declaration.sources.insert(input.source);
                        }
                    }
                }
            }
            declarations
        });
        declarations.get(&parameter)
    }

    pub fn get(&self, function: usize, parameter: TypeParameter) -> &BTreeSet<Incoming> {
        &self
            .declaration(function, parameter)
            .expect("declared whole-family parameter")
            .sources
    }

    // In the current whole-value closure, a mandatory sole T result preserves
    // the sole affine input: it cannot be projected or destroyed and rebuilt.
    // Copy excludes custom Drop and exercisable Ex contents. This is a public
    // declaration property, not purity or a promise for List[T] -> List[T].
    // New operations/bounds on opaque T must revisit this closure.
    pub fn preserves_input(&self, function: usize) -> bool {
        let signature = &self.program.signatures[function];
        let [input] = signature.params.as_slice() else {
            return false;
        };
        let Ty::Parameter(parameter) = signature.result else {
            return false;
        };
        input.ty == signature.result
            && self
                .declaration(function, parameter)
                .is_some_and(|declaration| {
                    declaration.sources.len() == 1
                        && declaration
                            .sources
                            .first()
                            .is_some_and(|source| source.parameter == 0 && source.route.is_empty())
                })
    }

    pub fn graph_ownership(
        &self,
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
            self.ownership(function, expected, family)
        })
    }

    // Whole-value transport preserves the opaque graph's capabilities. This
    // proves provenance and exposure, not permission to project T or ignore real
    // storage loans. Invocation envelopes and destruction storage check apart.
    pub fn ownership(&self, function: usize, expected: TypeParameter, family: &Family) -> Proof {
        if family.parameter != expected || family.alternatives.is_empty() {
            return Proof::no();
        }
        let Some(declaration) = self.declaration(function, expected) else {
            return Proof::no();
        };
        if (family.exposure != Exposure::Full && !declaration.copyable)
            || family
                .alternatives
                .iter()
                .any(|alternative| !declaration.sources.contains(&alternative.source))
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
}
